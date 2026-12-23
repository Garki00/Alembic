# agents/model_usage.py
"""Normalize streamed token usage for providers that repeat it per chunk.

Most providers report usage once, on the final streaming chunk. Some
OpenAI-compatible endpoints (SiliconFlow's Qwen models, for example) attach a
usage object to every chunk: prompt tokens are repeated unchanged while
completion tokens grow cumulatively. LangChain merges streamed chunks by adding
their usage metadata, so those repeated samples would be summed and a 9k-token
prompt would be reported as 250k. Keeping only the final sample in the stream
lets the merged message carry the provider's real totals.
"""

from __future__ import annotations

import logging
from typing import Any

logger = logging.getLogger(__name__)


def _message_of(chunk: Any) -> Any:
    """Return the assistant message carried by a generation chunk."""
    return getattr(chunk, "message", chunk)


def _usage_of(chunk: Any) -> Any:
    return getattr(_message_of(chunk), "usage_metadata", None)


def _without_usage(chunk: Any) -> Any:
    """Return the chunk without usage metadata, copying it when frozen."""
    message = _message_of(chunk)
    try:
        message.usage_metadata = None
        return chunk
    except Exception:
        try:
            return chunk.model_copy(update={"message": message.model_copy(update={"usage_metadata": None})})
        except Exception:
            return chunk


def _with_usage(chunk: Any, usage: Any) -> Any:
    """Return the chunk carrying exactly one usage sample."""
    message = _message_of(chunk)
    try:
        message.usage_metadata = usage
        return chunk
    except Exception:
        try:
            return chunk.model_copy(update={"message": message.model_copy(update={"usage_metadata": usage})})
        except Exception:
            return chunk


def stabilize_stream_usage(model: Any) -> Any:
    """Keep only the final usage sample from each streamed model call.

    The wrapper delays each chunk by one so the last sample can be attached to
    the final chunk instead of every chunk. Models without a sync ``_stream``
    are returned unchanged.
    """
    if model is None or getattr(model, "_alembic_usage_stabilized", False):
        return model
    original = getattr(model, "_stream", None)
    if original is None:
        return model

    def stabilized_stream(*args: Any, **kwargs: Any):
        pending: Any = None
        pending_usage: Any = None
        try:
            for chunk in original(*args, **kwargs):
                usage = _usage_of(chunk)
                if usage is not None:
                    pending_usage = usage
                    chunk = _without_usage(chunk)
                if pending is not None:
                    yield pending
                pending = chunk
            if pending is not None:
                if pending_usage is not None:
                    pending = _with_usage(pending, pending_usage)
                yield pending
        except Exception:
            # A failing stream must not lose the chunks already delivered.
            if pending is not None:
                yield pending
            raise

    try:
        model._stream = stabilized_stream
        model._alembic_usage_stabilized = True
    except Exception as exc:  # 少数模型实例禁止写属性；保持原始流
        logger.warning("无法为模型流安装用量归一化：%s", exc)
        return model
    return model
