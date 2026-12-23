"""Per-response tool call assembly shared by the streaming adapters."""

import ctypes as ct
from contextlib import contextmanager

from agents.native_core import bind


class _Bytes(ct.Structure):
    _fields_ = [("data", ct.c_void_p), ("length", ct.c_size_t)]

    @classmethod
    def encode(cls, value):
        data = value.encode("utf-8", "surrogatepass")
        return cls(ct.cast(ct.c_char_p(data), ct.c_void_p), len(data))

    def decode(self):
        return ct.string_at(self.data, self.length).decode("utf-8", "surrogatepass")


class _Fields(ct.Structure):
    _fields_ = [("id", _Bytes), ("name", _Bytes), ("args", _Bytes)]


_new = bind("alembic_stream_new_v1", ct.c_void_p)
_free = bind("alembic_stream_free_v1", None, ct.c_void_p)
_event = bind("alembic_stream_event_v1", ct.c_int32, ct.c_void_p, ct.c_uint8,
               ct.c_int64, ct.POINTER(_Fields))


class _NativeCalls:
    def __init__(self):
        self.handle = _new()
        if not self.handle:
            raise MemoryError("无法初始化工具调用流")

    def _apply(self, op, index, call_id="", name="", args=""):
        if not -(2**63) <= index < 2**63:
            raise ValueError("工具调用索引超出范围")
        fields = _Fields(*map(_Bytes.encode, (call_id, name, args)))
        status = _event(self.handle, op, index, ct.byref(fields))
        if status == 0:
            return None
        if status != 1:
            raise ValueError("工具调用流事件无效")
        # Rust 输出只借用到下一次调用，必须在生成器让出控制权之前复制。
        return dict(index=index, id=fields.id.decode(), name=fields.name.decode(),
                    args=fields.args.decode())

    def begin(self, index, call_id, name):
        self._apply(0, index, call_id, name)

    def append(self, index, args):
        self._apply(1, index, args=args)

    def finish(self, index, call_id="", name="", args=""):
        return self._apply(2, index, call_id, name, args)

    def close(self):
        handle, self.handle = self.handle, None
        _free(handle)


class _PythonCalls:
    def __init__(self):
        self.pending = {}
        self.emitted = set()

    def begin(self, index, call_id, name):
        if index not in self.emitted:
            self.pending[index] = (call_id, name, [])

    def append(self, index, args):
        if index in self.pending:
            self.pending[index][2].append(args)

    def finish(self, index, call_id="", name="", args=""):
        if index not in self.pending:
            return None
        self.emitted.add(index)
        initial_id, initial_name, parts = self.pending.pop(index)
        return dict(index=index, id=initial_id or call_id, name=initial_name or name,
                    args="".join(parts) or args)


@contextmanager
def tool_stream():
    """Keep one isolated call assembly state per upstream response."""
    if _new is None:
        yield _PythonCalls()
        return
    calls = _NativeCalls()
    try:
        yield calls
    finally:
        calls.close()
