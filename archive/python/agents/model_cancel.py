# agents/model_cancel.py
"""Stop an in-flight model stream without waiting for it to finish.

Closing the LangGraph stream is not enough: its background executor waits for
the running model node to return. Wrapping the model's own ``_stream`` checks
the turn's cancellation event between provider chunks and raises a
``BaseException`` (so the retry middleware does not retry it), which unwinds the
provider's ``with response`` block and closes the HTTP connection.
"""

from __future__ import annotations

import logging
from typing import Any

logger = logging.getLogger(__name__)


class ModelStreamCancelled(BaseException):
    """Raised inside a model stream when the owning turn was stopped.

    Deliberately a ``BaseException``: ``ModelRetryMiddleware`` retries every
    ``Exception`` by default, and a cancelled turn must not be retried.
    """


def wrap_model_stream_cancel(model: Any, cancel_event: Any) -> Any:
    """Install a per-chunk cancellation check on ``model._stream``.

    Returns the same model. Models without a sync ``_stream`` are left alone;
    the caller still checks the event between LangGraph events.
    """
    if model is None or cancel_event is None:
        return model
    if getattr(model, "_alembic_cancel_wrapped", False):
        return model
    original = getattr(model, "_stream", None)
    if original is None:
        return model

    def cancelable_stream(*args: Any, **kwargs: Any):
        iterator = original(*args, **kwargs)
        try:
            for chunk in iterator:
                if cancel_event.is_set():
                    raise ModelStreamCancelled()
                yield chunk
        finally:
            close = getattr(iterator, "close", None)
            if callable(close):
                try:
                    close()
                except Exception as exc:  # 清理失败不应覆盖真正的取消/流错误
                    logger.debug("关闭模型流失败：%s", exc)

    try:
        model._stream = cancelable_stream
    except Exception as exc:  # 少数模型实例禁止写属性；退回外层检查
        logger.warning("无法为模型流安装取消检查：%s", exc)
        return model
    try:
        object.__setattr__(model, "_alembic_cancel_wrapped", True)
    except Exception:  # 标记失败只影响幂等性，不影响已安装的包装
        pass
    return model
