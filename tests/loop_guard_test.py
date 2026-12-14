# tests/loop_guard_test.py
"""Loop guard tests: repeat reminders, cooperative tool timeouts, and wait_agent."""

import asyncio
import json
import threading
import time
import unittest

from langchain_core.messages import ToolMessage
from langgraph.prebuilt.tool_node import ToolCallRequest

from agents.loop_guard import (
    GENTLE_REMINDER,
    ParallelToolGateMiddleware,
    RepeatToolReminderMiddleware,
    ToolTimeoutMiddleware,
)
from tools.context import ToolContext, current_tool_call_cancel
from tools.wait_agent import build_wait_agent_tools


def request(name: str, args: dict | None = None, call_id: str = "call-1") -> ToolCallRequest:
    return ToolCallRequest(
        tool_call={"name": name, "args": args or {}, "id": call_id},
        tool=None,
        state={},
        runtime=None,
    )


def result(call_id: str = "call-1", text: str = "ok") -> ToolMessage:
    return ToolMessage(content=text, tool_call_id=call_id, name="echo")


class RepeatReminderTest(unittest.TestCase):
    def test_reminds_at_each_threshold_only(self):
        guard = RepeatToolReminderMiddleware((2, 3))
        guard.before_agent({}, None)
        for _ in range(3):
            guard.wrap_tool_call(request("echo", {"text": "a"}), lambda _request: result())
        messages = guard.before_model({}, None)["messages"]
        self.assertEqual(len(messages), 1)
        self.assertIn(GENTLE_REMINDER, messages[0].content)
        self.assertIn("consecutive_calls: 3", messages[0].content)
        self.assertIsNone(guard.before_model({}, None))

    def test_different_arguments_restart_the_chain(self):
        guard = RepeatToolReminderMiddleware((2,))
        calls = [{"text": "a"}, {"text": "b"}, {"text": "a"}]
        for args in calls:
            guard.wrap_tool_call(request("echo", args), lambda _request: result())
        self.assertIsNone(guard.before_model({}, None))

    def test_new_run_restarts_the_chain(self):
        guard = RepeatToolReminderMiddleware((2,))
        for _ in range(2):
            guard.wrap_tool_call(request("echo"), lambda _request: result())
        guard.before_agent({}, None)
        guard.wrap_tool_call(request("echo"), lambda _request: result())
        self.assertIsNone(guard.before_model({}, None))

    def test_never_blocks_or_rewrites_the_call(self):
        guard = RepeatToolReminderMiddleware((2,))
        for _ in range(4):
            self.assertEqual(
                guard.wrap_tool_call(request("echo"), lambda _request: result()).content,
                "ok",
            )


class AsyncGateTest(unittest.IsolatedAsyncioTestCase):
    async def test_cancelled_waiter_does_not_lose_the_slot(self):
        middleware = ParallelToolGateMiddleware(1)
        entered = asyncio.Event()
        release = asyncio.Event()

        async def hold(_):
            entered.set()
            await release.wait()

        first = asyncio.create_task(middleware.awrap_tool_call(request("a"), hold))
        await asyncio.wait_for(entered.wait(), 2)
        waiting = asyncio.create_task(middleware.awrap_tool_call(request("b"), hold))
        await asyncio.sleep(0.03)
        waiting.cancel()
        with self.assertRaises(asyncio.CancelledError):
            await waiting
        release.set()
        await first
        await asyncio.sleep(0.03)
        self.assertTrue(middleware._gate.acquire(blocking=False))
        middleware._gate.release()


class ParallelGateTest(unittest.TestCase):
    def overlap_for(self, limit: int) -> bool:
        guard = ParallelToolGateMiddleware(limit)
        first_entered = threading.Event()
        second_entered = threading.Event()
        release = threading.Event()

        def first(_request):
            first_entered.set()
            release.wait(1)
            return result()

        def second(_request):
            second_entered.set()
            return result()

        one = threading.Thread(target=lambda: guard.wrap_tool_call(request("x"), first))
        two = threading.Thread(target=lambda: guard.wrap_tool_call(request("x"), second))
        one.start()
        self.assertTrue(first_entered.wait(1))
        two.start()
        overlapped = second_entered.wait(0.05)
        release.set()
        one.join(2)
        two.join(2)
        return overlapped

    def test_bounds_concurrent_calls(self):
        self.assertFalse(self.overlap_for(1))
        self.assertTrue(self.overlap_for(2))


class ToolTimeoutTest(unittest.TestCase):
    def test_tool_without_a_budget_is_untouched(self):
        guard = ToolTimeoutMiddleware({"slow": 0.05})
        guarded = guard.wrap_tool_call(
            request("fast"),
            lambda _request: (time.sleep(0.1), result(text="done"))[1],
        )
        self.assertEqual(guarded.content, "done")

    def test_expired_budget_replaces_a_settled_result(self):
        guard = ToolTimeoutMiddleware({"slow": 0.05})
        guarded = guard.wrap_tool_call(
            request("slow"),
            lambda _request: (time.sleep(0.1), result(text="late"))[1],
        )
        self.assertEqual(guarded.status, "error")
        self.assertTrue(str(guarded.content).startswith("Error: [tool_timeout]"))
        self.assertIsNone(current_tool_call_cancel())

    def test_in_budget_result_passes_through(self):
        guard = ToolTimeoutMiddleware({"quick": 1.0})
        guarded = guard.wrap_tool_call(request("quick"), lambda _request: result(text="done"))
        self.assertEqual(guarded.content, "done")

    def test_cooperative_tool_sees_the_cancel_event(self):
        guard = ToolTimeoutMiddleware({"cooperative": 0.05})
        seen: list[bool] = []

        def handler(_request):
            deadline = time.monotonic() + 2
            while time.monotonic() < deadline:
                event = current_tool_call_cancel()
                if event is not None and event.is_set():
                    seen.append(True)
                    return result(text="stopped early")
                time.sleep(0.005)
            return result(text="never cancelled")

        guarded = guard.wrap_tool_call(request("cooperative"), handler)
        self.assertEqual(seen, [True])
        self.assertTrue(str(guarded.content).startswith("Error: [tool_timeout]"))


class FakeService:
    def __init__(self, arrived: bool) -> None:
        self.arrived = arrived
        self.calls: list[float] = []

    def wait_for_input(self, timeout: float) -> bool:
        self.calls.append(timeout)
        return self.arrived


class WaitAgentToolTest(unittest.TestCase):
    def tool(self, service):
        ctx = ToolContext(subagents=service)
        return next(t for t in build_wait_agent_tools(ctx) if t.name == "wait_agent")

    def test_reports_pending_input(self):
        service = FakeService(arrived=True)
        self.assertEqual(
            json.loads(self.tool(service).invoke({"timeout_ms": 10_000})),
            {"timedOut": False},
        )
        self.assertEqual(service.calls, [10.0])

    def test_reports_timeout(self):
        service = FakeService(arrived=False)
        self.assertEqual(
            json.loads(self.tool(service).invoke({"timeout_ms": 20_000})),
            {"timedOut": True},
        )

    def test_default_and_bounds(self):
        service = FakeService(arrived=True)
        tool = self.tool(service)
        tool.invoke({})
        self.assertEqual(service.calls[-1], 30.0)
        for value in (9_999, 3_600_001):
            text = tool.invoke({"timeout_ms": value})
            self.assertTrue(text.startswith("Error: [wait_invalid_timeout]"), text)

    def test_without_an_inbox(self):
        text = self.tool(None).invoke({})
        self.assertTrue(text.startswith("Error: [wait_unavailable]"), text)


class InboxWaitTest(unittest.TestCase):
    def test_manager_waits_only_while_input_is_absent(self):
        from agents.subagents.manager import SubagentManager

        manager = SubagentManager()
        manager._notifications["s1"] = [("agent-1", "done")]
        self.assertTrue(manager.wait_for_input("s1", 0.01))
        self.assertFalse(manager.wait_for_input("s2", 0.01))
        # 等待不消费通知：后续轮次仍能取到。
        self.assertTrue(manager.has_pending_input("s1"))


if __name__ == "__main__":
    unittest.main()
