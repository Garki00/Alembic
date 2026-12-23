"""Image generation client for the configured image model.

Only the OpenAI-compatible image endpoints are used: ``POST /v1/images/generations``
for text-to-image and ``POST /v1/images/edits`` when reference images are given.
The caller decides where the bytes are written; this module returns
``(bytes, mime_type)`` so the tool can enforce the workspace boundary.
"""

from __future__ import annotations

import base64
import binascii
from dataclasses import dataclass
from typing import TYPE_CHECKING, Any, Sequence

import httpx

if TYPE_CHECKING:  # Avoid config.store -> tools.registry -> imagegen import cycles.
    from config.store import ModelConfig

__all__ = ["ImageReference", "generate_image_bytes", "image_generator_for"]

_DEFAULT_SIZE = "1024x1024"
_MAX_DOWNLOAD_BYTES = 40_000_000


@dataclass(frozen=True)
class ImageReference:
    """One reference image sent to the edit endpoint."""

    name: str
    data: bytes
    mime: str


def _api_root(base_url: str) -> str:
    base = (base_url or "").strip().rstrip("/")
    if not base:
        raise RuntimeError("The image provider has no Base URL.")
    if base.endswith("/v1"):
        base = base[: -len("/v1")]
    return base


def _detect_mime(data: bytes, fallback: str = "image/png") -> str:
    if data.startswith(b"\x89PNG\r\n\x1a\n"):
        return "image/png"
    if data.startswith(b"\xff\xd8\xff"):
        return "image/jpeg"
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return "image/webp"
    if data.startswith(b"GIF87a") or data.startswith(b"GIF89a"):
        return "image/gif"
    return fallback


def _decode_payload(data: dict[str, Any]) -> tuple[bytes, str]:
    items = data.get("data")
    if not isinstance(items, list) or not items:
        raise RuntimeError("The image provider returned no image.")
    item = items[0] if isinstance(items[0], dict) else {}
    encoded = item.get("b64_json")
    if isinstance(encoded, str) and encoded:
        try:
            raw = base64.b64decode(encoded, validate=False)
        except (ValueError, binascii.Error) as exc:
            raise RuntimeError(f"The image provider returned invalid base64 data: {exc}") from exc
        return raw, _detect_mime(raw)
    url = item.get("url")
    if isinstance(url, str) and url.startswith(("http://", "https://")):
        with httpx.Client(timeout=120) as client:
            response = client.get(url)
        if response.status_code >= 400:
            raise RuntimeError(f"Failed to download the generated image ({response.status_code}).")
        raw = response.content
        if len(raw) > _MAX_DOWNLOAD_BYTES:
            raise RuntimeError("The generated image exceeds the download limit.")
        mime = response.headers.get("content-type", "").split(";")[0].strip()
        return raw, _detect_mime(raw, mime or "image/png")
    raise RuntimeError("The image provider returned neither b64_json nor an image URL.")


def _error(response: httpx.Response) -> RuntimeError:
    try:
        body = response.json()
    except ValueError:
        body = {}
    detail = body.get("error") if isinstance(body, dict) else None
    message = ""
    if isinstance(detail, dict):
        message = str(detail.get("message") or "")
    if not message:
        message = response.text[:400]
    return RuntimeError(f"Image API error ({response.status_code}): {message}")


def _request_generation(
    url: str,
    headers: dict[str, str],
    payload: dict[str, Any],
    files: Sequence[tuple[str, tuple[str, bytes, str]]] | None,
    timeout: float,
) -> dict[str, Any]:
    with httpx.Client(timeout=timeout) as client:
        if files is not None:
            response = client.post(url, headers=headers, data=payload, files=files)
            if response.status_code == 400 and "response_format" in response.text:
                payload = {key: value for key, value in payload.items() if key != "response_format"}
                response = client.post(url, headers=headers, data=payload, files=files)
        else:
            response = client.post(url, headers=headers, json=payload)
            if response.status_code == 400 and "response_format" in response.text:
                payload = {key: value for key, value in payload.items() if key != "response_format"}
                response = client.post(url, headers=headers, json=payload)
    if response.status_code >= 400:
        raise _error(response)
    try:
        data = response.json()
    except ValueError as exc:
        raise RuntimeError("The image provider returned a non-JSON response.") from exc
    return data if isinstance(data, dict) else {}


def generate_image_bytes(
    cfg: ModelConfig,
    prompt: str,
    *,
    references: Sequence[ImageReference] = (),
    size: str = "",
) -> tuple[bytes, str]:
    """Generate or edit one image and return its bytes and MIME type.

    Args:
        cfg: Image model configuration (provider credentials included).
        prompt: Text instruction describing the image or the requested change.
        references: Reference images; when present the edit endpoint is used.
        size: Provider-specific size such as ``1024x1024``; empty uses the default.

    Returns:
        ``(image_bytes, mime_type)``.

    Raises:
        RuntimeError: The provider is misconfigured or the request failed.
    """
    if (cfg.provider or "").strip().lower() == "anthropic" or cfg.api_mode == "anthropic":
        raise RuntimeError("Image generation needs an OpenAI-compatible provider.")
    if not cfg.base_url:
        raise RuntimeError("The image provider has no Base URL.")
    if not cfg.api_key:
        raise RuntimeError("The image provider has no API Key.")

    root = _api_root(cfg.base_url)
    headers = {"Authorization": f"Bearer {cfg.api_key}"}
    resolved_size = (size or "").strip() or _DEFAULT_SIZE
    timeout = 180.0

    if references:
        data = {
            "model": cfg.model,
            "prompt": prompt,
            "n": "1",
            "size": resolved_size,
            "response_format": "b64_json",
        }
        files = [
            ("image[]", (item.name or "reference.png", item.data, item.mime or "image/png"))
            for item in references
        ]
        payload = _request_generation(f"{root}/v1/images/edits", headers, data, files, timeout)
    else:
        body = {
            "model": cfg.model,
            "prompt": prompt,
            "n": 1,
            "size": resolved_size,
            "response_format": "b64_json",
        }
        payload = _request_generation(f"{root}/v1/images/generations", headers, body, None, timeout)
    return _decode_payload(payload)


def image_generator_for(cfg: ModelConfig | None):
    """Build the ``generate_image`` callback consumed by the tool context.

    Returns ``None`` when no image model is configured; the tool then reports
    ``image_unavailable`` instead of failing during tool assembly.
    """
    if cfg is None:
        return None

    def generate(
        prompt: str,
        references: Sequence[ImageReference] = (),
        size: str = "",
    ) -> tuple[bytes, str]:
        return generate_image_bytes(cfg, prompt, references=references, size=size)

    return generate
