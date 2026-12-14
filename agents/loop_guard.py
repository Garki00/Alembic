# agents/loop_guard.py
"""Loop hygiene middleware: repeat reminders and cooperative per-tool timeouts.

The loop itself has no call budget: the model decides when to stop, and the user
can cancel at any time. Two advisory guards keep a stuck loop visible and bounded:

- :class:`RepeatToolReminderMiddleware` notices the same tool call with identical
  arguments repeating and injects one reminder at each configured count. It never
  blocks or rewrites the call.
- :class:`ToolTimeoutMiddleware` enforces the time budget a tool declares in its
  :class:`~tools.spec.ToolSpec`. The deadline is cooperative: it sets a call-scoped
  event that tools can poll through
  :func:`tools.context.current_tool_call_cancel`, and the timeout result replaces
  the call result only after the tool settles.
"""

from __future__ import annotations

import asyncio
import ctypes
import json
import threading
import weakref
from typing import Any, Mapping

from langchain.agents.middleware import AgentMiddleware
from langchain_core.messages import HumanMessage, ToolMessage

from agents import native_core
from tools.context import (
    bind_tool_call_cancel,
    reset_tool_call_cancel,
)
from tools.errors import tool_error

#: Characters of canonical arguments quoted in a detailed repeat reminder.
ARGUMENTS_PREVIEW_CHARS = 500

GENTLE_REMINDER = (
    "You are repeating the exact same tool call with identical arguments. "
    "Read the previous result before calling again: if the task is not complete, "
    "change the approach or the arguments instead of repeating the call."
)


def detailed_reminder(tool_name: str, count: int, arguments: str) -> str:
    """Build the later-threshold reminder naming the tool, count, and arguments."""
    return (
        "Repeated tool call detected:\n"
        f"- tool: {tool_name}\n"
        f"- consecutive_calls: {count}\n"
        f"- arguments: {arguments}\n"
        "The repeated calls are not making progress. Do not call this tool with "
        "these exact arguments again; inspect the latest result and choose a "
        "different action, different arguments, or finish the task."
    )


def _canonical(arguments: Any) -> str:
    """Stable text for one call's arguments so key order does not hide a repeat."""
    try:
        return json.dumps(arguments, sort_keys=True, ensure_ascii=False, default=str)
    except (TypeError, ValueError):
        return repr(arguments)


def _preview(canonical: str, cap: int) -> str:
    if len(canonical) <= cap:
        return canonical
    return f"{canonical[:cap]}… (+{len(canonical) - cap} more chars)"


class RepeatToolReminderMiddleware(AgentMiddleware):
    """Inject an advisory reminder when one call repeats with identical arguments."""

    def __init__(self, thresholds: tuple[int, ...] = (3, 5, 8)) -> None:
        super().__init__()
        values = sorted({int(value) for value in thresholds if int(value) >= 2})
        self.thresholds = tuple(values) or (3, 5, 8)
        self._lock = threading.Lock()
        self._key: str | None = None
        self._count = 0
        self._pending: list[str] = []

    def before_agent(self, state, runtime):
        """A new run starts a new chain: repetition across runs is not a loop."""
        with self._lock:
            self._key = None
            self._count = 0
            self._pending.clear()
        return None

    def _observe(self, name: str, arguments: Any) -> None:
        key = json.dumps([name, _canonical(arguments)], ensure_ascii=False)
        with self._lock:
            if key == self._key:
                self._count += 1
            else:
                self._key = key
                self._count = 1
            if self._count not in self.thresholds:
                return
            text = (
                GENTLE_REMINDER
                if self._count == self.thresholds[0]
                else detailed_reminder(
                    name, self._count, _preview(_canonical(arguments), ARGUMENTS_PREVIEW_CHARS)
                )
            )
            self._pending.append(text)

    def _take_reminders(self) -> list[str]:
        with self._lock:
            pending, self._pending = self._pending, []
        return pending

    def before_model(self, state, runtime):
        """Hand the model any reminders earned since its previous turn."""
        reminders = self._take_reminders()
        if not reminders:
            return None
        # 内部提示保留在模型上下文里，但不作为用户可见的一轮显示（同后台续跑）。
        return {
            "messages": [
                HumanMessage(
                    content="\n\n".join(reminders),
                    additional_kwargs={"alembic_internal": True},
                )
            ]
        }

    async def abefore_model(self, state, runtime):
        return self.before_model(state, runtime)

    def wrap_tool_call(self, request, handler):
        call = request.tool_call or {}
        self._observe(str(call.get("name") or ""), call.get("args"))
        return handler(request)

    async def awrap_tool_call(self, request, handler):
        call = request.tool_call or {}
        self._observe(str(call.get("name") or ""), call.get("args"))
        return await handler(request)


_new_gate = native_core.bind("alembic_gate_new_v1", ctypes.c_void_p, ctypes.c_size_t)
_take = native_core.bind("alembic_gate_acquire_v1", ctypes.c_int32, ctypes.c_void_p, ctypes.c_bool)
_return_slot = native_core.bind("alembic_gate_release_v1", ctypes.c_bool, ctypes.c_void_p)
_free_gate = native_core.bind("alembic_gate_free_v1", None, ctypes.c_void_p)


class _NativeGate:
    """Hold one Rust gate for the middleware's lifetime, including waiting threads."""

    def __init__(self, limit):
        self._handle = _new_gate(limit)
        if not self._handle:
            raise RuntimeError("工具并行闸门初始化失败")
        weakref.finalize(self, _free_gate, self._handle).atexit = False

    def acquire(self, blocking=True):
        result = _take(self._handle, blocking)
        if result < 0:
            raise RuntimeError("工具并行闸门不可用")
        return bool(result)

    def release(self):
        if not _return_slot(self._handle):
            raise RuntimeError("工具并行闸门释放失败")

    def __enter__(self):
        return self.acquire()

    def __exit__(self, *_):
        self.release()


class ParallelToolGateMiddleware(AgentMiddleware):
    """Bound how many tool calls of one step execute at the same time."""

    def __init__(self, limit: int) -> None:
        super().__init__()
        self.limit = max(1, int(limit))
        self._gate = (_NativeGate(self.limit) if native_core.available()
                      else threading.BoundedSemaphore(self.limit))

    def wrap_tool_call(self, request, handler):
        with self._gate:
            return handler(request)

    async def awrap_tool_call(self, request, handler):
        # 取消协程不会中断工作线程中的 acquire。等待者取消后必须归还迟到的名额。
        waiting = asyncio.get_running_loop().run_in_executor(None, self._gate.acquire)
        try:
            await asyncio.shield(waiting)
        except asyncio.CancelledError:
            def release_late(future):
                if not future.cancelled() and future.exception() is None and future.result():
                    self._gate.release()
            waiting.add_done_callback(release_late)
            raise
        try:
            return await handler(request)
        finally:
            self._gate.release()


class ToolTimeoutMiddleware(AgentMiddleware):
    """Enforce each tool's declared cooperative time budget.

    The handler always runs to completion: the deadline only notifies the tool
    through a call-scoped event. A tool that ignores the event still blocks the
    call, because cancelling arbitrary library code is not possible; callers that
    need a hard stop must implement it inside the tool.
    """

    def __init__(self, timeouts: Mapping[str, float]) -> None:
        super().__init__()
        self.timeouts = {
            str(name): float(seconds)
            for name, seconds in timeouts.items()
            if seconds and float(seconds) > 0
        }

    def _timeout_message(self, call: Mapping[str, Any], seconds: float) -> ToolMessage:
        name = str(call.get("name") or "")
        return ToolMessage(
            content=tool_error(
                "tool_timeout",
                f"{name} did not settle within {seconds:g}s; its result is not available.",
                hint="Retry with narrower input, or continue with another capability.",
            ),
            tool_call_id=call.get("id"),
            name=name,
            status="error",
        )

    def _arm(self, request):
        name = str((request.tool_call or {}).get("name") or "")
        seconds = self.timeouts.get(name)
        if seconds is None:
            return None
        event = threading.Event()
        timer = threading.Timer(seconds, event.set)
        timer.daemon = True
        timer.start()
        return seconds, event, timer

    def wrap_tool_call(self, request, handler):
        armed = self._arm(request)
        if armed is None:
            return handler(request)
        seconds, event, timer = armed
        token = bind_tool_call_cancel(event)
        try:
            result = handler(request)
        finally:
            timer.cancel()
            reset_tool_call_cancel(token)
        if event.is_set():
            return self._timeout_message(request.tool_call or {}, seconds)
        return result

    async def awrap_tool_call(self, request, handler):
        armed = self._arm(request)
        if armed is None:
            return await handler(request)
        seconds, event, timer = armed
        token = bind_tool_call_cancel(event)
        try:
            result = await handler(request)
        finally:
            timer.cancel()
            reset_tool_call_cancel(token)
        if event.is_set():
            return self._timeout_message(request.tool_call or {}, seconds)
        return result
