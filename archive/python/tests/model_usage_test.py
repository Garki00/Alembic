# tests/model_usage_test.py
"""Streamed usage normalization for providers that repeat usage on every chunk."""

from __future__ import annotations

import unittest

from langchain_core.messages import AIMessageChunk
from langchain_core.outputs import ChatGenerationChunk

from agents.model_usage import stabilize_stream_usage


def chunk(output_tokens: int) -> ChatGenerationChunk:
    """One streamed chunk whose usage repeats the prompt and grows the output."""
    return ChatGenerationChunk(
        message=AIMessageChunk(
            content="x",
            usage_metadata={
                "input_tokens": 100,
                "output_tokens": output_tokens,
                "total_tokens": 100 + output_tokens,
            },
        )
    )


class FakeStreamingModel:
    """Minimal model with the sync ``_stream`` LangChain calls."""

    def _stream(self, *args, **kwargs):
        for index in range(3):
            yield chunk(index)

    def invoke(self, *args, **kwargs):
        return "plain"


class StabilizeStreamUsageTest(unittest.TestCase):
    def test_only_the_final_sample_reaches_the_merged_message(self):
        model = stabilize_stream_usage(FakeStreamingModel())
        chunks = list(model._stream([]))

        self.assertEqual(len(chunks), 3)
        self.assertIsNone(chunks[0].message.usage_metadata)
        self.assertIsNone(chunks[1].message.usage_metadata)
        self.assertEqual(chunks[2].message.usage_metadata["input_tokens"], 100)
        self.assertEqual(chunks[2].message.usage_metadata["output_tokens"], 2)

        merged = chunks[0].message + chunks[1].message + chunks[2].message
        self.assertEqual(merged.usage_metadata["input_tokens"], 100)
        self.assertEqual(merged.usage_metadata["output_tokens"], 2)

    def test_non_streaming_models_and_wrapped_models_are_untouched(self):
        plain = object()
        self.assertIs(stabilize_stream_usage(plain), plain)

        model = stabilize_stream_usage(FakeStreamingModel())
        again = stabilize_stream_usage(model)
        self.assertIs(again, model)

    def test_usage_is_preserved_when_only_an_early_chunk_reports_it(self):
        class EarlyUsageModel:
            def _stream(self, *args, **kwargs):
                first = chunk(1)
                yield first
                for _ in range(2):
                    yield ChatGenerationChunk(message=AIMessageChunk(content="x"))

        model = stabilize_stream_usage(EarlyUsageModel())
        chunks = list(model._stream([]))
        self.assertEqual(len(chunks), 3)
        self.assertIsNotNone(chunks[-1].message.usage_metadata)
        self.assertEqual(chunks[-1].message.usage_metadata["input_tokens"], 100)


if __name__ == "__main__":
    unittest.main()
