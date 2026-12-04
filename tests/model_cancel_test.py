# tests/model_cancel_test.py
"""Unit tests for the per-chunk model stream cancellation wrapper."""

import threading
import unittest

from agents.model_cancel import ModelStreamCancelled, wrap_model_stream_cancel


class _SlowStream:
    def __init__(self, cancel: threading.Event) -> None:
        self.cancel = cancel
        self.closed = False

    def _stream(self):
        try:
            for index in range(3):
                if index == 1:
                    self.cancel.set()
                yield f"chunk-{index}"
        finally:
            self.closed = True


class ModelStreamCancelTest(unittest.TestCase):
    def test_stops_before_next_chunk_and_closes_provider_stream(self):
        cancel = threading.Event()
        model = _SlowStream(cancel)
        self.assertIs(wrap_model_stream_cancel(model, cancel), model)

        chunks = []
        with self.assertRaises(ModelStreamCancelled):
            for chunk in model._stream():
                chunks.append(chunk)

        # chunk-1 产生后取消已置位：包装器在把它交给上层前停止。
        self.assertEqual(chunks, ["chunk-0"])
        self.assertTrue(model.closed)

    def test_without_event_leaves_model_untouched(self):
        model = _SlowStream(threading.Event())
        original = model._stream
        self.assertIs(wrap_model_stream_cancel(model, None), model)
        self.assertEqual(model._stream, original)
        self.assertFalse(getattr(model, "_alembic_cancel_wrapped", False))


if __name__ == "__main__":
    unittest.main()
