"""Normalize provider failures for retries and user-facing error messages."""

from __future__ import annotations

import httpx
from langchain_core.exceptions import (
    ContextOverflowError,
    ModelAuthenticationError,
    ModelPermissionDeniedError,
    ModelRateLimitError,
    ModelTimeoutError,
)
from openai import APITimeoutError

from agents.compaction import is_context_overflow_error

_HTTP_ERRORS: dict[int, type[Exception]] = {
    401: ModelAuthenticationError,
    403: ModelPermissionDeniedError,
    408: ModelTimeoutError,
    429: ModelRateLimitError,
    504: ModelTimeoutError,
}


def provider_response_error(response: httpx.Response, protocol: str) -> Exception:
    """Preserve the provider's HTTP failure type for retry decisions."""
    try:
        body = response.json()
    except ValueError:
        body = {}
    detail = body.get("error") if isinstance(body, dict) else None
    message = str(detail.get("message") or "") if isinstance(detail, dict) else ""
    message = message or response.text[:400]
    error_type = _HTTP_ERRORS.get(response.status_code, RuntimeError)
    return error_type(f"{protocol} API error ({response.status_code}): {message}")


def model_failure_message(error: Exception) -> str:
    """Return a localized model error without exposing the provider response."""
    seen: set[int] = set()
    current: BaseException | None = error
    while current is not None and id(current) not in seen:
        seen.add(id(current))
        status = getattr(current, "status_code", None)
        if status is None and isinstance(current, httpx.HTTPStatusError):
            status = current.response.status_code
        if isinstance(current, ModelAuthenticationError) or status == 401:
            return "API 密钥无效或已失效。请在「设置 → 供应商」更新当前供应商的密钥。"
        if isinstance(current, ModelPermissionDeniedError) or status == 403:
            return "当前 API 密钥无权调用此模型。请检查供应商账户的模型权限。"
        if isinstance(current, ModelRateLimitError) or status == 429:
            return "供应商暂时限制了请求，请稍后恢复或切换模型。"
        if status in (408, 504) or isinstance(
            current, (TimeoutError, httpx.TimeoutException, ModelTimeoutError, APITimeoutError)
        ):
            return "模型响应超时。"
        if isinstance(current, ContextOverflowError) or is_context_overflow_error(current):
            return "当前模型的上下文空间不足。"
        current = current.__cause__ or current.__context__
    return "模型连接中断或响应出错。"
