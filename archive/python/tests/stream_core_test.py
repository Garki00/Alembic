"""Offline replay through the production streaming adapters."""

import json
import unittest
from unittest.mock import MagicMock, patch

from langchain_core.messages import HumanMessage

from agents import stream_core
from agents.anthropic_messages import ChatAnthropicMessages
from agents.responses_messages import ChatResponses


def replay(adapter, events):
    model = adapter(model="test", api_key="offline", base_url="https://example.invalid")
    response = MagicMock(status_code=200)
    response.iter_lines.return_value = ["event: ping", "data: invalid"] + [
        "data: " + json.dumps(event) for event in events
    ]
    with patch("httpx.Client") as client:
        client.return_value.__enter__.return_value.stream.return_value.__enter__.return_value = response
        yield from model._stream([HumanMessage(content="hi")])


class StreamCoreTest(unittest.TestCase):
    def test_interleaved_responses_and_duplicate_done(self):
        events = [
            dict(type="response.function_call_arguments.delta", output_index=3, delta="ignored"),
            dict(type="response.output_item.added", output_index=3,
                 item=dict(type="function_call", call_id="a", name="lookup")),
            dict(type="response.output_item.added", output_index=5, item=dict(type="function_call")),
            dict(type="response.function_call_arguments.delta", output_index=3, delta='{"q":'),
            dict(type="response.output_text.delta", delta="hi"),
            dict(type="response.output_item.done", output_index=5,
                 item=dict(type="function_call", call_id="b", name="second", arguments="{}")),
            dict(type="response.function_call_arguments.delta", output_index=3, delta='"你好🙂"}'),
            dict(type="response.function_call_arguments.done", output_index=3),
            dict(type="response.output_item.done", output_index=3,
                 item=dict(type="function_call", arguments="{}")),
            dict(type="response.function_call_arguments.done", output_index=5),
        ]
        chunks = [c.message for c in replay(ChatResponses, events)]
        self.assertEqual(chunks[0].content, "hi")
        self.assertEqual([(t["index"], t["id"], t["name"], t["args"])
                          for c in chunks for t in c.tool_call_chunks],
                         [(5, "b", "second", "{}"), (3, "a", "lookup", '{"q":"你好🙂"}')])

    def test_anthropic_stop_and_partial_eof(self):
        start = dict(type="content_block_start", content_block=dict(type="tool_use", id="a", name="f"))
        stop = dict(type="content_block_stop")
        def delta(value):
            return dict(type="content_block_delta", delta=dict(type="input_json_delta", partial_json=value))
        events = [delta("ignored"), start, delta("{"), delta("}"), stop, stop,
                  start, delta("{}"), stop, start, delta("{")]
        calls = [t for c in replay(ChatAnthropicMessages, events) for t in c.message.tool_call_chunks]
        self.assertEqual([(t["index"], t["args"]) for t in calls], [(0, "{}"), (1, "{}")])

    @unittest.skipIf(stream_core._new is None, "Rust library unavailable")
    def test_close_releases_stream(self):
        with patch.object(stream_core, "_free", wraps=stream_core._free) as free:
            stream = replay(ChatResponses, [
                dict(type="response.output_item.added", item=dict(type="function_call")),
                dict(type="response.output_text.delta", delta="ok"),
            ])
            next(stream)
            stream.close()
            free.assert_called_once()

    @unittest.skipIf(stream_core._new is None, "Rust library unavailable")
    def test_error_releases_stream(self):
        with patch.object(stream_core, "_free", wraps=stream_core._free) as free:
            with self.assertRaisesRegex(RuntimeError, "interrupted"):
                list(replay(ChatResponses, [
                    dict(type="response.output_item.added", item=dict(type="function_call")),
                    dict(type="error", error=dict(message="interrupted")),
                ]))
            free.assert_called_once()

    def test_isolated_streams_and_embedded_zero(self):
        with stream_core.tool_stream() as a, stream_core.tool_stream() as b:
            a.begin(0, "α", "f")
            b.begin(0, "β", "g")
            for _ in range(128):
                a.append(0, "😀\0\ud800")
                b.append(0, "汉")
            self.assertEqual(b.finish(0)["args"], "汉" * 128)
            self.assertEqual(a.finish(0)["args"], "😀\0\ud800" * 128)

    @unittest.skipIf(stream_core._new is None, "Rust library unavailable")
    def test_native_matches_reference(self):
        import random

        rng = random.Random(37)
        with stream_core.tool_stream() as native:
            self.assertIsInstance(native, stream_core._NativeCalls)
            reference = stream_core._PythonCalls()
            for _ in range(3000):
                index = rng.randrange(256)
                op = rng.choice(["begin", "append", "append", "finish"])
                args = {"begin": (index, str(index), "tool"),
                        "append": (index, rng.choice(["", "中文", "{", "🙂"])),
                        "finish": (index, "id", "f", "{}")}[op]
                self.assertEqual(getattr(native, op)(*args), getattr(reference, op)(*args))
