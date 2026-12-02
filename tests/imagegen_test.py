"""Image generation tool: workspace output, references, and failure paths."""

from __future__ import annotations

import base64
import shutil
import unittest
from pathlib import Path
from unittest.mock import patch
from uuid import uuid4

from langchain_core.tools import BaseTool

from agents.image_client import ImageReference, generate_image_bytes
from config.store import ModelConfig
from tools.context import ToolContext
from tools.imagegen import build_image_generation_tools
from tools.registry import capability_for

_FIXTURE_PNG = (
    b"\x89PNG\r\n\x1a\n"
    b"\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00"
    b"\x1f\x15\xc4\x89\x00\x00\x00\nIDATx\x9cc\x00\x01\x00\x00\x05\x00\x01"
    b"\r\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82"
)


class _FakeResponse:
    status_code = 200
    text = ""

    def __init__(self, payload):
        self._payload = payload

    def json(self):
        return self._payload


class _FakeClient:
    def __init__(self, payload):
        self.payload = payload

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def post(self, *args, **kwargs):
        return _FakeResponse(self.payload)


def _b64_payload() -> dict:
    return {"data": [{"b64_json": base64.b64encode(_FIXTURE_PNG).decode("ascii")}]}


class _TempWorkspace:
    def __enter__(self):
        root = Path(__file__).resolve().parents[1] / ".tmp" / "tests"
        root.mkdir(parents=True, exist_ok=True)
        self.path = root / f"imagegen_{uuid4().hex[:12]}"
        self.path.mkdir()
        return self.path

    def __exit__(self, *args):
        shutil.rmtree(self.path, ignore_errors=True)


class GenerateImageTest(unittest.TestCase):
    def _tool(self, workspace: Path, generator) -> BaseTool:
        ctx = ToolContext(workspace=workspace, image_generator=generator)
        return build_image_generation_tools(ctx)[0]

    def test_generates_and_saves_image(self):
        image_cfg = ModelConfig(
            id="img", name="Image", provider="openai", model="gpt-image-1", kind="image",
            base_url="https://api.example.com/v1", api_key="sk",
        )
        with _TempWorkspace() as workspace:
            with patch(
                "agents.image_client.httpx.Client",
                return_value=_FakeClient(_b64_payload()),
            ):
                data, mime = generate_image_bytes(image_cfg, "a red fox")
            self.assertEqual(data, _FIXTURE_PNG)
            self.assertEqual(mime, "image/png")

            events: list[tuple[str, dict]] = []
            ctx = ToolContext(
                workspace=workspace,
                image_generator=lambda prompt, references, size: (_FIXTURE_PNG, "image/png"),
                emit=lambda kind, payload: events.append((kind, payload)),
            )
            tool = build_image_generation_tools(ctx)[0]
            result = tool.invoke({"prompt": "a red fox"})
            self.assertIn("Image generated:", result)
            self.assertTrue(result.split("Image generated: ")[1].startswith(".alembic/generated/"))
            saved = list((workspace / ".alembic" / "generated").iterdir())
            self.assertEqual(saved[0].read_bytes(), _FIXTURE_PNG)
            self.assertEqual(events[0][0], "image_started")
            self.assertEqual(events[0][1]["prompt"], "a red fox")
            self.assertEqual(events[1][0], "image")
            self.assertEqual(events[1][1]["path"], result.split(" ")[2])
            self.assertEqual(events[1][1]["id"], events[0][1]["id"])

    def test_reference_images_are_read_and_forwarded(self):
        with _TempWorkspace() as workspace:
            reference = workspace / "ref.png"
            reference.write_bytes(_FIXTURE_PNG)
            seen: dict = {}

            def generator(prompt, references, size):
                seen["references"] = references
                return _FIXTURE_PNG, "image/png"

            tool = self._tool(workspace, generator)
            result = tool.invoke({"prompt": "same character", "reference_images": ["ref.png"]})
            self.assertIn("references: 1", result)
            self.assertEqual(seen["references"][0].name, "ref.png")

    def test_missing_reference_and_missing_model_fail_closed(self):
        with _TempWorkspace() as workspace:
            tool = self._tool(workspace, lambda *args: (_FIXTURE_PNG, "image/png"))
            missing = tool.invoke({"prompt": "x", "reference_images": ["nope.png"]})
            self.assertTrue(missing.startswith("Error: [not_found]"))

            unavailable = build_image_generation_tools(
                ToolContext(workspace=workspace, image_generator=None)
            )[0]
            self.assertTrue(unavailable.invoke({"prompt": "x"}).startswith("Error: [image_unavailable]"))

    def test_capability_requires_approval_over_network(self):
        capability = capability_for("generate_image")
        self.assertTrue(capability["needs_approval"])
        self.assertEqual(capability["side_effect_scope"], "network")
        self.assertEqual(capability["risk_level"], "high")


if __name__ == "__main__":
    unittest.main()
