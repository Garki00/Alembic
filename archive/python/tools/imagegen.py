"""Image generation tool: ``generate_image``.

The tool turns a text instruction plus optional reference images into a new
image using the image model configured in the provider settings. Reference
images are read from the workspace and sent to the provider's edit endpoint, so
"redraw this character sheet" style requests work without leaving the chat.
"""

from __future__ import annotations

import re
from datetime import datetime, timezone
from pathlib import Path
from typing import Sequence
from uuid import uuid4

from langchain.tools import tool

from agents.image_client import ImageReference
from tools.context import ToolContext
from tools.errors import tool_error
from tools.images import _IMAGE_SUFFIXES, _MAX_IMAGE_BYTES, _human_size
from tools.paths import WorkspacePathError, display_path, resolve_in_workspace
from tools.spec import RISK_WRITE, SIDE_EFFECT_NETWORK, ToolSpec

_MAX_REFERENCES = 4
_MAX_PROMPT_CHARS = 4000
_GENERATED_DIR = ".alembic/generated"


def _slug(text: str) -> str:
    cleaned = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return cleaned[:40] or "image"


def _extension(mime: str) -> str:
    return {
        "image/png": ".png",
        "image/jpeg": ".jpg",
        "image/webp": ".webp",
        "image/gif": ".gif",
    }.get(mime, ".png")


def _read_references(ctx: ToolContext, paths: Sequence[str]) -> tuple[list[ImageReference], str]:
    """Read reference images inside the workspace; returns (references, error)."""
    references: list[ImageReference] = []
    for raw in list(paths)[:_MAX_REFERENCES]:
        try:
            target = resolve_in_workspace(ctx.workspace, raw)
        except WorkspacePathError as exc:
            return [], f"Error: [{exc.code}] {exc.message}"
        if not target.is_file():
            return [], f"Error: [not_found] Reference image does not exist: {raw}."
        mime = _IMAGE_SUFFIXES.get(target.suffix.lower())
        if mime is None:
            return [], f"Error: [unsupported_image] {raw} is not a supported image format."
        try:
            size = target.stat().st_size
            if size > _MAX_IMAGE_BYTES:
                return [], (
                    f"Error: [image_too_large] {raw} is {_human_size(size)}, "
                    f"exceeding the {_human_size(_MAX_IMAGE_BYTES)} limit."
                )
            data = target.read_bytes()
        except OSError as exc:
            return [], f"Error: [read_failed] Failed to read {raw}: {exc}."
        references.append(ImageReference(name=target.name, data=data, mime=mime))
    return references, ""


def build_image_generation_tools(ctx: ToolContext) -> list:
    """Build ``generate_image``; it reports ``image_unavailable`` without an image model."""

    @tool
    def generate_image(
        prompt: str,
        reference_images: list[str] | None = None,
        size: str = "",
    ) -> str:
        """Generate a new image or edit existing images from a text instruction.

        Use it when the user asks for a picture, a poster, an illustration, or a
        redraw based on reference images. Pass workspace paths as references when
        the new image should keep a subject, character, or composition from
        existing images; leave them empty for text-to-image.

        Args:
            prompt: What to draw or how to change the references. Be concrete about
                subject, style, composition, and text to render.
            reference_images: Workspace paths of up to four reference images.
            size: Optional provider size such as ``1024x1024``; empty uses the default.

        Returns:
            The saved image path and its metadata, or an ``Error:`` description
            when no image model is configured or the provider call fails.
        """
        text = (prompt or "").strip()
        if not text:
            return tool_error("empty_prompt", "An image prompt is required.")
        if len(text) > _MAX_PROMPT_CHARS:
            return tool_error(
                "prompt_too_long",
                f"The prompt exceeds {_MAX_PROMPT_CHARS} characters.",
                hint="Shorten the instruction and put stable details into a reference image.",
            )
        if ctx.image_generator is None:
            return tool_error(
                "image_unavailable",
                "No image model is configured.",
                hint="Add a model with kind 'image' under a provider in the settings.",
            )
        if ctx.workspace is None:
            return tool_error("no_workspace", "Image generation needs a workspace to save results.")
        raw_references = [str(item) for item in (reference_images or []) if str(item).strip()]
        if len(raw_references) > _MAX_REFERENCES:
            return tool_error(
                "too_many_references",
                f"At most {_MAX_REFERENCES} reference images are supported.",
            )
        references, error = _read_references(ctx, raw_references)
        if error:
            return error

        image_id = f"img-{uuid4().hex[:12]}"
        ctx.emit_event(
            "image_started",
            {"id": image_id, "prompt": text, "size": (size or "").strip()},
        )
        try:
            data, mime = ctx.image_generator(text, references, (size or "").strip())
        except Exception as exc:  # Provider/network errors become a model-readable failure
            ctx.emit_event("image_failed", {"id": image_id, "error": str(exc)})
            return tool_error(
                "image_generation_failed",
                f"Image generation failed: {exc}",
                hint="Check the image model, Base URL, and API key; retry with a simpler prompt if the provider rejected it.",
            )

        folder = ctx.workspace / _GENERATED_DIR
        try:
            folder.mkdir(parents=True, exist_ok=True)
            stamp = datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S")
            unique = uuid4().hex[:6]
            target = folder / f"{stamp}-{unique}-{_slug(text)}{_extension(mime)}"
            target.write_bytes(data)
        except OSError as exc:
            ctx.emit_event("image_failed", {"id": image_id, "error": str(exc)})
            return tool_error("write_failed", f"Failed to save the generated image: {exc}.")

        relative = display_path(ctx.workspace, target)
        ctx.emit_event(
            "image",
            {
                "id": image_id,
                "path": relative,
                "prompt": text,
                "references": list(raw_references),
            },
        )
        return (
            f"Image generated: {relative} "
            f"({mime}, {_human_size(len(data))}, references: {len(references)})"
        )

    return [generate_image]


TOOL_ENTRIES: tuple[ToolSpec, ...] = (
    ToolSpec(
        name="generate_image",
        label="图片生成",
        description="生成图片，或按参考图重绘",
        risk=RISK_WRITE,
        tool_names=("generate_image",),
        builder=lambda _config, ctx: build_image_generation_tools(ctx),
        capability={
            "side_effect_scope": SIDE_EFFECT_NETWORK,
            "risk_level": "high",
            "needs_approval": True,
            "permission_name": "image",
        },
        search_hint="image picture draw generate illustration 生图 画图 图片 重绘 参考图",
    ),
)
