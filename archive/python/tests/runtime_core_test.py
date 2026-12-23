"""Offline differential tests for model events and tool policies."""

import itertools
import random
import unittest
from unittest.mock import patch

from langchain_core.messages import AIMessage

from agents import native_core as core
from agents.context import reasoning_text
from agents.permission_service import evaluate
from agents.usage import usage_from_message
from tools.catalog import ToolContract, resolve_exposure, search_contracts
from tools.registry import TOOL_SPECS


class RuntimeTest(unittest.TestCase):
    def test_numbered_view_and_git_status(self):
        from tools.execution_core import numbered, git_status
        self.assertEqual(numbered("a\n\n中", 9), [" 9| a", "10| ", "11| 中"])
        self.assertEqual(git_status(["## branch", " M a", "", "?? b"]), ("branch", [" M a", "?? b"]))

    def test_output_processing(self):
        from tools.errors import truncate
        from tools.patch import _find_block
        from tools.todo import render_todos
        from tools.execution_core import log_tail

        self.assertEqual(_find_block(["A", "B", "A"], ["A"], 1), 0)
        self.assertEqual(_find_block(["A"] * 90 + ["B"], ["B"], 0), 90)
        self.assertEqual(_find_block(["A"] * 90 + ["B", "B"], ["B"], 0), None)
        self.assertEqual(log_tail(["1", "2", "3"], 2), "…[3 log lines total; showing the last 2]…\n2\n3")
        self.assertEqual(render_todos([dict(content="x", status="completed")]), "Todo list: 1/1 completed\n[x] 1. x")
        self.assertEqual(truncate("🙂abc汉字", 3, keep_tail=True),
                         "🙂a\n…[truncated: 6 characters total, 3 omitted]…\n字")

    def test_turn_isolation_and_cancellation(self):
        from agents.turn_core import TurnEvents

        first, second = TurnEvents(), TurnEvents()
        self.assertTrue(first.accept("tool", "a"))
        self.assertFalse(first.accept("tool", "a"))
        self.assertTrue(first.accept("result", "a"))
        self.assertTrue(second.accept("tool", "a"))
        self.assertTrue(first.cancelled(True))
        self.assertTrue(first.cancelled(False))
        self.assertFalse(first.accept("tool", "b"))
        self.assertFalse(second.cancelled(False))
        self.assertTrue(second.accept("tool", "b"))

    def test_registration_plan(self):
        from tools.execution_core import registration

        rows = [("z", True, True), ("b", False, False), ("a", False, True)]
        self.assertEqual(registration(rows, {"a", "b", "z"}), (["a"], ["z"]))
        self.assertEqual(registration(rows, set()), ([], []))
        with patch.object(core, "available", return_value=True), patch.object(core, "request", return_value=[["b"], []]):
            self.assertEqual(registration(rows, {"a"}), ([], []))

    def test_invalid_runtime_must_not_grant_access(self):
        from tools.execution_core import extension_status, read_state, terminal_gate
        from tools.env import build_child_env
        from tools.sandbox_access import _denied_root
        from pathlib import Path

        with patch.object(core, "available", return_value=True), patch.object(core, "request", side_effect=ValueError):
            self.assertEqual(extension_status(False, True, True, True), "disabled")
            self.assertEqual(read_state((1, True), 1), "stale_read")
            self.assertNotEqual(terminal_gate("cmd", object(), object()), "run")
            self.assertTrue(_denied_root(Path.cwd()))
            with self.assertRaises(ValueError):
                build_child_env(inherit={"PATH": "abc"})

    def test_unsupported_terminal_and_incomplete_policy(self):
        from tools.execution_core import terminal_gate
        for name in ("powershell", "cmd", "gitbash", "wsl", "unknown"):
            self.assertNotEqual(terminal_gate(name, object(), None), "run")
            self.assertNotEqual(terminal_gate(name, None, object()), "run")

    def test_attempt_priority(self):
        from agents.turn_core import attempt_action
        self.assertEqual(attempt_action(True, True, True, True, False), "cancel")
        self.assertEqual(attempt_action(False, True, True, True, False), "retry")
        self.assertEqual(attempt_action(False, True, False, True, True), "preserve")
        self.assertEqual(attempt_action(False, True, False, False, False), "raise")

    def test_edit(self):
        from tools.execution_core import replacement
        for text, old, new, many, expected in [
            ("aaaa", "aa", "字", True, (2, "字字")),
            ("aaaa", "aa", "字", False, (2, None)),
            ("abc", "x", "y", True, (0, None)),
            ("🙂\0", "🙂", "", False, (1, "\0")),
        ]:
            self.assertEqual(replacement(text, old, new, many), expected)

    def test_unavailable_policy_denies(self):
        with patch.object(core, "available", return_value=True), patch.object(core, "request", side_effect=ValueError):
            self.assertEqual(evaluate("write_file", {}, mode="yolo").behavior, "deny")

    def test_inconsistent_policy_denies(self):
        with patch.object(core, "available", return_value=True), patch.object(core, "request", return_value="mode.yolo"):
            self.assertEqual(evaluate("write_file", {}, mode="plan").behavior, "deny")


@unittest.skipUnless(core.available(), "Rust library unavailable")
class NativeParityTest(unittest.TestCase):
    def compare(self, fn, *args, **kwargs):
        with patch.object(core, "available", return_value=False):
            expected = fn(*args, **kwargs)
        self.assertEqual(fn(*args, **kwargs), expected)

    def test_tool_surface(self):
        for spec in TOOL_SPECS.values():
            for tool, mode in itertools.product(spec.tool_names, ("plan", "edit", "build", "yolo")):
                self.compare(evaluate, tool, {}, mode=mode)
        contracts = [ToolContract(name, name, name, "search 目录", {}, {}, defer, False, ("lookup",), "")
                     for name, defer in [("findFiles", True), ("find_path", True), ("resident", False)]]
        for enabled in (True, False):
            self.compare(resolve_exposure, contracts, search_enabled=enabled, turn_disallowed=["find_path"])
        for query in ("find", "+find path", "lookup", "目录", "search files", "select:lookup"):
            self.compare(search_contracts, query, contracts)

    def test_reasoning_and_usage(self):
        rng = random.Random(98)
        for _ in range(200):
            usage = dict(input_tokens=rng.randrange(30), output_tokens=rng.randrange(10),
                         total_tokens=rng.choice([None, 20, 30]), cache_read_tokens=rng.randrange(15),
                         output_token_details={"reasoning": rng.randrange(20)})
            msg = AIMessage(content="", response_metadata={"token_usage": usage},
                            additional_kwargs={"reasoning": [{"type": "thinking", "text": " 想法 "},
                                                             {"summary": [" 想法 ", " a "]}]})
            self.compare(usage_from_message, msg)
            self.compare(reasoning_text, msg)

    def test_malformed_native_request(self):
        with self.assertRaises(ValueError):
            core.request("permission", {})
