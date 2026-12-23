"""Responses API adapter: request shaping, response parsing, and streaming."""

from __future__ import annotations

import json
import unittest
from unittest.mock import patch

from langchain_core.messages import AIMessage, HumanMessage, SystemMessage, ToolMessage

from agents.responses_messages import ChatResponses


def _model(**kwargs) -> ChatResponses:
    return ChatResponses(
        model="gpt-5",
        api_key="sk-test",
        base_url="https://api.example.com/v1",
        max_tokens=1024,
        **kwargs,
    )


class ResponsesPayloadTest(unittest.TestCase):
    def test_system_prompt_becomes_instructions_and_images_use_input_image(self):
        model = _model(reasoning_effort="high")
        payload = model._payload(
            [
                SystemMessage(content="You are helpful."),
                HumanMessage(
                    content=[
                        {"type": "text", "text": "What is this?"},
                        {
                            "type": "image_url",
                            "image_url": {"url": "data:image/png;base64,AAAA"},
                        },
                    ]
                ),
            ],
            tools=[
                {
                    "type": "function",
                    "function": {
                        "name": "look",
                        "description": "Look",
                        "parameters": {"type": "object", "properties": {}},
                    },
                }
            ],
        )
        self.assertEqual(payload["instructions"], "You are helpful.")
        self.assertEqual(payload["input"][0]["role"], "user")
        self.assertEqual(payload["input"][0]["content"][1]["type"], "input_image")
        self.assertEqual(
            payload["input"][0]["content"][1]["image_url"],
            "data:image/png;base64,AAAA",
        )
        self.assertEqual(payload["tools"][0]["type"], "function")
        self.assertEqual(payload["reasoning"], {"effort": "high", "summary": "auto"})
        self.assertIn("reasoning.encrypted_content", payload["include"])
        self.assertFalse(payload["store"])

    def test_tool_round_trip_uses_function_call_items(self):
        model = _model()
        assistant = AIMessage(
            content="Checking.",
            tool_calls=[{"name": "look", "args": {"x": 1}, "id": "call-1", "type": "tool_call"}],
        )
        payload = model._payload(
            [
                HumanMessage(content="Find it"),
                assistant,
                ToolMessage(content="done", tool_call_id="call-1", name="look"),
            ]
        )
        self.assertEqual(payload["input"][0]["role"], "user")
        self.assertEqual(payload["input"][1]["type"], "message")
        self.assertEqual(payload["input"][2]["type"], "function_call")
        self.assertEqual(payload["input"][2]["call_id"], "call-1")
        self.assertEqual(json.loads(payload["input"][2]["arguments"]), {"x": 1})
        self.assertEqual(payload["input"][3]["type"], "function_call_output")
        self.assertEqual(payload["input"][3]["output"], "done")


class ResponsesResultTest(unittest.TestCase):
    def test_parses_text_tool_call_and_cache_usage(self):
        model = _model()
        result = model._result(
            {
                "id": "resp-1",
                "status": "completed",
                "output": [
                    {
                        "type": "message",
                        "role": "assistant",
                        "content": [{"type": "output_text", "text": "Hello"}],
                    },
                    {
                        "type": "function_call",
                        "call_id": "call-2",
                        "name": "look",
                        "arguments": '{"q": "x"}',
                    },
                ],
                "usage": {
                    "input_tokens": 100,
                    "output_tokens": 10,
                    "total_tokens": 110,
                    "input_tokens_details": {"cached_tokens": 40},
                },
            }
        )
        message = result.generations[0].message
        self.assertEqual(message.content, "Hello")
        self.assertEqual(message.tool_calls[0]["id"], "call-2")
        self.assertEqual(message.tool_calls[0]["args"], {"q": "x"})
        self.assertEqual(message.usage_metadata["input_token_details"]["cache_read"], 40)
        self.assertEqual(message.usage_metadata["total_tokens"], 110)


class _FakeStreamResponse:
    def __init__(self, lines):
        self.status_code = 200
        self._lines = lines
        self.text = ""

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def iter_lines(self):
        yield from self._lines

    def read(self):
        return b""


class _FakeClient:
    def __init__(self, stream_lines=None, payload=None):
        self._stream_lines = stream_lines or []
        self._payload = payload or {}

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False

    def stream(self, *args, **kwargs):
        return _FakeStreamResponse(self._stream_lines)

    def post(self, *args, **kwargs):
        class Response:
            status_code = 200
            text = ""

            @staticmethod
            def json():
                return self._payload

        return Response()


class ResponsesStreamTest(unittest.TestCase):
    def test_stream_collects_text_tool_call_and_usage(self):
        events = [
            {"type": "response.output_text.delta", "delta": "Hi"},
            {
                "type": "response.output_item.added",
                "output_index": 1,
                "item": {"type": "function_call", "call_id": "call-3", "name": "look"},
            },
            {
                "type": "response.function_call_arguments.delta",
                "output_index": 1,
                "delta": '{"q":',
            },
            {
                "type": "response.function_call_arguments.done",
                "output_index": 1,
                "arguments": '{"q": 1}',
            },
            {
                "type": "response.completed",
                "response": {
                    "usage": {
                        "input_tokens": 5,
                        "output_tokens": 2,
                        "input_tokens_details": {"cached_tokens": 1},
                    }
                },
            },
        ]
        lines = [f"data: {json.dumps(event)}" for event in events]
        client = _FakeClient(stream_lines=lines)
        with patch("agents.responses_messages.httpx.Client", return_value=client):
            chunks = list(_model()._stream([HumanMessage(content="hi")]))
        text = "".join(str(chunk.message.content or "") for chunk in chunks)
        self.assertEqual(text, "Hi")
        tool_chunks = [
            tool
            for chunk in chunks
            for tool in (chunk.message.tool_call_chunks or [])
        ]
        self.assertEqual(tool_chunks[0]["name"], "look")
        self.assertEqual(tool_chunks[0]["args"], '{"q":')
        usage = [chunk.message.usage_metadata for chunk in chunks if chunk.message.usage_metadata]
        self.assertEqual(usage[-1]["input_token_details"]["cache_read"], 1)


if __name__ == "__main__":
    unittest.main()
