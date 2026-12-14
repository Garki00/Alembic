"""Turn transitions and provider event decoding."""

import ctypes as ct
import json
import weakref

from agents import native_core


_new = native_core.bind("alembic_turn_new_v1", ct.c_void_p)
_free = native_core.bind("alembic_turn_free_v1", None, ct.c_void_p)
_event = native_core.bind("alembic_turn_event_v1", ct.c_int32, ct.c_void_p, ct.c_uint8,
                          ct.c_char_p, ct.c_size_t)


class TurnEvents:
    """Own deduplication and cancellation state for a single streamed attempt."""

    def __init__(self):
        self.results = 0
        self._stopped = False
        self._handle = None
        if native_core.available():
            self._handle = _new()
            if not self._handle:
                raise MemoryError("无法初始化会话事件")
            weakref.finalize(self, _free, self._handle)
        else:
            self._seen = set()

    def cancelled(self, stop):
        if self._handle:
            return bool(_event(self._handle, 4 if stop else 3, None, 0))
        self._stopped |= stop
        return self._stopped

    def accept(self, kind, key):
        if self._handle:
            data = key.encode("utf-8", "surrogatepass")
            code = {"tool": 0, "result": 1, "thought": 2}[kind]
            accepted = _event(self._handle, code, data, len(data)) == 1
        else:
            accepted = not self._stopped and (kind, key) not in self._seen
            if accepted:
                self._seen.add((kind, key))
        if accepted and kind == "result":
            self.results += 1
        return accepted


def attempt_action(cancelled, ordinary, retry, overflow, preserve):
    if native_core.available():
        return native_core.request("attempt", [cancelled, ordinary, retry, overflow, preserve])
    if cancelled:
        return "cancel"
    if ordinary and retry and overflow:
        return "retry"
    return "preserve" if ordinary and preserve else "raise"


def events(lines):
    """Read data lines, preserving opaque provider items for request replay."""
    for line in lines:
        if not line or not line.startswith("data:"):
            continue
        if native_core.available():
            event = native_core.request("event", line)
            if event != "raw":
                if isinstance(event, dict):
                    yield event
                continue
        raw = line[5:].strip()
        if not raw or raw == "[DONE]":
            continue
        try:
            event = json.loads(raw)
        except ValueError:
            continue
        if isinstance(event, dict):
            yield event
