"""Multimodal history: image parts attach to the latest user turn only."""

from __future__ import annotations

import unittest

from langchain_core.messages import AIMessage, HumanMessage

from agents.context import with_image_blocks


class ImageBlocksTest(unittest.TestCase):
    def test_blocks_attach_to_last_user_turn_without_mutating_history(self):
        history = [
            HumanMessage(content="first"),
            AIMessage(content="ok"),
            HumanMessage(content="second", additional_kwargs={"alembic_time": 1}),
        ]
        blocks = [{"type": "image_url", "image_url": {"url": "data:image/png;base64,AA"}}]
        model_history = with_image_blocks(history, blocks)

        self.assertEqual(history[2].content, "second")
        content = model_history[2].content
        self.assertIsInstance(content, list)
        self.assertEqual(content[0], {"type": "text", "text": "second"})
        self.assertEqual(content[1], blocks[0])
        self.assertEqual(model_history[2].additional_kwargs["alembic_time"], 1)

    def test_internal_turns_are_skipped(self):
        history = [
            HumanMessage(content="user"),
            HumanMessage(content="internal", additional_kwargs={"alembic_internal": True}),
        ]
        blocks = [{"type": "image_url", "image_url": {"url": "data:image/png;base64,AA"}}]
        model_history = with_image_blocks(history, blocks)
        self.assertEqual(model_history[0].content[0]["text"], "user")
        self.assertEqual(model_history[1].content, "internal")

    def test_no_blocks_returns_copy(self):
        history = [HumanMessage(content="user")]
        self.assertEqual(with_image_blocks(history, []), history)


if __name__ == "__main__":
    unittest.main()
