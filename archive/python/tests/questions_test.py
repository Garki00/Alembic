# tests/questions_test.py
"""Tests for the question tool, its timed mode, and the web relay."""

import threading
import time
import unittest
from unittest.mock import patch

from config.settings import settings
from tools.context import SessionRef, ToolContext
from tools.questions import (
    QUESTION_PENDING,
    Question,
    QuestionCancelled,
    build_question_tools,
)
from web.questions import QuestionBroker, QuestionRegistry


def make_question(question_id: str = "q-1", timeout: float | None = None) -> Question:
    return Question(
        id=question_id,
        question="选哪个？",
        options=("A", "B"),
        allow_free_text=True,
        session_id="s1",
        timeout=timeout,
    )


class QuestionToolTest(unittest.TestCase):
    def tool(self, asker, *, mode: str = "blocking"):
        ctx = ToolContext(asker=asker, session=SessionRef("s1"))
        with patch.object(settings, "question_mode", mode):
            return next(t for t in build_question_tools(ctx) if t.name == "ask_user_question")

    def test_returns_answer(self):
        seen: list[Question] = []

        def asker(question: Question) -> str:
            seen.append(question)
            return "A"

        text = self.tool(asker).invoke({"question": "选哪个？", "options": ["A", "B"]})
        self.assertEqual(text, "User answer: A")
        self.assertEqual(seen[0].options, ("A", "B"))
        self.assertEqual(seen[0].session_id, "s1")
        self.assertIsNone(seen[0].timeout)

    def test_no_channel(self):
        text = self.tool(None).invoke({"question": "选哪个？"})
        self.assertTrue(text.startswith("Error: [no_ask_channel]"), text)

    def test_cancelled(self):
        def asker(_question):
            raise QuestionCancelled("stop")

        text = self.tool(asker).invoke({"question": "选哪个？"})
        self.assertTrue(text.startswith("Error: [question_cancelled]"), text)

    def test_timeout_is_none(self):
        text = self.tool(lambda _question: None).invoke({"question": "选哪个？"})
        self.assertTrue(text.startswith("Error: [question_timeout]"), text)

    def test_pending_keeps_question_answerable(self):
        text = self.tool(lambda _question: QUESTION_PENDING).invoke({
            "question": "选哪个？",
        })
        self.assertTrue(text.startswith("No answer arrived before the timeout"), text)
        self.assertIn("can still answer", text)

    def test_empty_question(self):
        text = self.tool(lambda _question: "x").invoke({"question": "  "})
        self.assertTrue(text.startswith("Error: [empty_question]"), text)

    def test_options_only_requires_options(self):
        text = self.tool(lambda _question: "x").invoke({
            "question": "选哪个？", "options": [], "allow_free_text": False,
        })
        self.assertTrue(text.startswith("Error: [no_options]"), text)

    def test_too_many_options_is_rejected_instead_of_truncated(self):
        seen: list[Question] = []
        text = self.tool(lambda q: (seen.append(q), "A")[1]).invoke({
            "question": "选哪个？",
            "options": [f"选项{i}" for i in range(7)],
        })
        self.assertTrue(text.startswith("Error: [too_many_options]"), text)
        self.assertEqual(seen, [])

    # ---- timed mode ----

    def test_timed_tool_exposes_timeout_and_passes_it_to_the_channel(self):
        seen: list[Question] = []
        tool = self.tool(lambda q: (seen.append(q), "A")[1], mode="timed")
        self.assertIn("timeout", tool.args)
        text = tool.invoke({"question": "选哪个？", "timeout": 5})
        self.assertEqual(text, "User answer: A")
        self.assertEqual(seen[0].timeout, 5.0)

    def test_timed_tool_uses_configured_default(self):
        seen: list[Question] = []
        with patch.object(settings, "question_timeout", 90):
            tool = self.tool(lambda q: (seen.append(q), "A")[1], mode="timed")
            tool.invoke({"question": "选哪个？"})
        self.assertEqual(seen[0].timeout, 90.0)

    def test_timed_tool_accepts_no_deadline(self):
        seen: list[Question] = []
        tool = self.tool(lambda q: (seen.append(q), "A")[1], mode="timed")
        tool.invoke({"question": "选哪个？", "timeout": -1})
        self.assertIsNone(seen[0].timeout)

    def test_timed_tool_rejects_invalid_timeout(self):
        tool = self.tool(lambda _question: "A", mode="timed")
        for value in (0, -2):
            text = tool.invoke({"question": "选哪个？", "timeout": value})
            self.assertTrue(text.startswith("Error: [bad_question_timeout]"), text)

    def test_timed_tool_reports_pending(self):
        tool = self.tool(lambda _question: QUESTION_PENDING, mode="timed")
        text = tool.invoke({"question": "选哪个？"})
        self.assertTrue(text.startswith("No answer arrived before the timeout"), text)


class QuestionBrokerTest(unittest.TestCase):
    def setUp(self):
        self.registry = QuestionRegistry()
        self.events: list[tuple[str, dict]] = []

    def broker(self) -> QuestionBroker:
        return QuestionBroker(
            registry=self.registry,
            emit=lambda kind, data: self.events.append((kind, data)),
        )

    def about_to_ask(
        self, broker: QuestionBroker, question: Question | None = None
    ) -> tuple[threading.Thread, list[object]]:
        answers: list[object] = []
        asked = question or make_question()
        thread = threading.Thread(target=lambda: answers.append(broker.ask(asked)))
        thread.start()
        deadline = time.monotonic() + 2
        while not len(self.registry) and time.monotonic() < deadline:
            time.sleep(0.01)
        return thread, answers

    def test_blocks_until_resolved(self):
        broker = self.broker()
        thread, answers = self.about_to_ask(broker)
        self.assertEqual(self.events[0][0], "question")
        self.assertEqual(self.events[0][1]["options"], ["A", "B"])
        self.assertFalse(self.events[0][1]["timed"])

        self.assertEqual(self.registry.resolve("q-1", "B"), "answered")
        thread.join(2)
        self.assertEqual(answers, ["B"])

    def test_timed_wait_returns_pending_and_keeps_the_question(self):
        broker = self.broker()
        self.assertIs(broker.ask(make_question(timeout=0.05)), QUESTION_PENDING)
        self.assertEqual([kind for kind, _ in self.events], ["question", "question_timeout"])
        self.assertTrue(self.events[1][1]["late"])
        self.assertEqual(len(self.registry), 1)

        # 超时后的回答仍然被接受，并标记为 late。
        self.assertEqual(self.registry.resolve("q-1", "B"), "late")

    def test_close_does_not_cancel_a_timed_out_question(self):
        broker = self.broker()
        broker.ask(make_question(timeout=0.05))
        broker.close()
        self.assertEqual(self.registry.resolve("q-1", "B"), "late")

    def test_close_cancels_pending(self):
        broker = self.broker()
        thread, answers = self.about_to_ask(broker)
        broker.close()
        thread.join(2)
        self.assertEqual(answers, [None])
        self.assertIsNone(broker.ask(make_question("q-2")))

    def test_resolve_unknown_returns_missing(self):
        self.assertEqual(self.registry.resolve("missing", "x"), "missing")


if __name__ == "__main__":
    unittest.main()
