import unittest
from unittest.mock import patch

from langchain_core.messages import AIMessage, HumanMessage, ToolMessage

from agents import compaction, context, token_core


class TokenCoreTest(unittest.TestCase):
    def test_trigger_and_long_tool_chain(self):
        for tokens, count, cap, expected in [
            (10, 3, 3, False), (11, 3, 3, True), (10, 4, 3, True),
            (10, 4, None, False), (10, 4, 0, False), (2**80, 1, 0, True),
        ]:
            self.assertEqual(token_core.over_limit(tokens, 10, count, cap), expected)
        history = [HumanMessage(content="q"), AIMessage(content="call")]
        history.extend(ToolMessage(content="ok", tool_call_id=str(i)) for i in range(40))
        self.assertEqual(compaction.select_shadow_start_by_budget(history, 1), 1)
        self.assertEqual(compaction.select_shadow_start(history, 1, min_start=1), 1)

    def test_budget_edges(self):
        self.assertEqual(context.context_budget(256, 999, trigger_ratio=.9, headroom=128, retain=999), (128, 127))
        self.assertEqual(context.context_budget(256, 0, trigger_ratio=.001, retain=999), (1, 1))
        for prompt in (1, 2**63, 2**80):
            for sampled in (0, 15, 2**80):
                anchor = dict(prompt_tokens=prompt, surface_tokens=sampled)
                self.assertEqual(context.context_tokens([], anchor), (max(0, prompt - sampled), "provider"))

    @unittest.skipIf(token_core._native is None, "Rust library unavailable")
    def test_decision_parity(self):
        import random

        self.assertIsNotNone(token_core._budget)
        rng = random.Random(120)
        choices = [HumanMessage(content="abc"), AIMessage(content="汉字"),
                   ToolMessage(content="abcd" * 10, tool_call_id="t")]
        for _ in range(300):
            history = rng.choices(choices, k=rng.randrange(32))
            opts = dict(min_start=rng.randrange(len(history) + 1), prefer_human=rng.choice([True, False]))
            limit = rng.randrange(-1, 120)
            window, reserve, room = (rng.randrange(-50, 3000) for _ in range(3))
            ratio = rng.choice([.001, .5, .9, 1.2])
            keep = rng.choice([None, -1, 5, 10000])
            anchor = dict(prompt_tokens=rng.randrange(1, 100), surface_tokens=rng.randrange(200))

            def decisions():
                return (
                    context.context_budget(window, reserve, headroom=room, trigger_ratio=ratio, retain=keep),
                    context.context_tokens(history, anchor),
                    compaction.select_shadow_start(history, limit, **opts),
                    compaction.select_shadow_start_by_budget(history, limit, **opts),
                )

            with patch.object(token_core, "_native", None):
                expected = decisions()
            self.assertEqual(decisions(), expected)

    def test_character_boundaries(self):
        for text, expected in [
            ("", 0), ("abc", 0), ("abcd", 1), ("中あア", 3),
            ("\u3040\u30ff\u4e00\u9fff", 4),
            ("\u303f\u3100\u4dff\ua000", 1),
            ("😀\0ab中", 2), ("\ud800abc", 1),
        ]:
            with self.subTest(text=text):
                self.assertEqual(context._approx_tokens(text), expected)
                self.assertEqual(token_core.python_estimate(text), expected)

    def test_message_framing_uses_core(self):
        with patch.object(token_core, "_native", return_value=2) as native:
            self.assertEqual(context.estimate_tokens([HumanMessage(content="中abc")]), 6)
            native.assert_called_once_with("中abc".encode(), 6)

    @unittest.skipIf(token_core._native is None, "Rust library unavailable")
    def test_native_parity(self):
        import random

        rng = random.Random(42)
        for size in range(512):
            text = "".join(rng.choices("🙂汉\0a字あ!한é 123", k=size))
            self.assertEqual(context._approx_tokens(text), token_core.python_estimate(text))

    def test_python_only(self):
        with patch.object(token_core, "_native", None):
            self.assertEqual(context._approx_tokens("中文abcd"), 3)
