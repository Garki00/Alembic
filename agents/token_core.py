"""Native context calculations and their Python reference implementations."""

import ctypes

from agents.native_core import bind


class _Budget(ctypes.Structure):
    _fields_ = [("trigger", ctypes.c_uint64), ("retain", ctypes.c_uint64)]


_MAX = 2**64 - 1
_MORE = ctypes.c_size_t(-1).value


_native = bind("alembic_estimate_v1", ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t)
_budget = bind("alembic_budget_v1", _Budget, *([ctypes.c_uint64] * 5), ctypes.c_double)
_anchor = bind("alembic_anchor_v1", ctypes.c_uint64, *([ctypes.c_uint64] * 3))
_over_limit = bind("alembic_over_limit_v1", ctypes.c_bool, *([ctypes.c_uint64] * 4))
_boundary = bind("alembic_boundary_v1", ctypes.c_size_t, ctypes.c_char_p,
                  ctypes.c_size_t, ctypes.c_size_t, ctypes.c_bool, ctypes.c_bool)


def over_limit(tokens: int, limit: int, count: int, cap: int | None) -> bool:
    cap = cap or 0
    if _native is not None and 0 <= limit <= _MAX and 0 <= cap <= _MAX and 0 <= tokens <= _MAX:
        return _over_limit(tokens, limit, count, cap)
    return tokens > limit or bool(cap and count > cap)


def anchored_tokens(prompt: int, current: int, sampled: int) -> int:
    if _native is not None and prompt + current <= _MAX and sampled <= _MAX:
        return _anchor(prompt, current, sampled)
    return max(0, prompt + current - sampled)


def window_budget(total, reserve, room, ceiling, retain, ratio) -> tuple[int, int]:
    reserve, room, ceiling = max(0, reserve), max(0, room), max(1, ceiling)
    keep = None if retain is None else max(1, int(retain))
    if _native is not None and max(total, reserve, room, ceiling, keep or 0) < _MAX:
        result = _budget(total, reserve, room, ceiling, _MAX if keep is None else keep, ratio)
        return result.trigger, result.retain
    usable = total - min(reserve, total // 2)
    available = usable - room if room < usable else usable
    trigger = min(ceiling, available)
    return trigger, max(1, min(keep if keep is not None else int(usable * ratio), trigger - 1))


def native_boundary(messages, start, floor, prefer_human, tag):
    """Expand the suffix only when a tool chain extends past its left edge."""
    if _native is None or not 0 <= floor < start < len(messages):
        return None
    width = 8
    while True:
        left = max(floor, start - width)
        end = len(messages) if prefer_human else start + 1
        tags = bytes(tag(messages[i]) for i in range(left, end))
        index = _boundary(tags, len(tags), start - left, left == floor, prefer_human)
        if index < len(tags):
            return left + index
        if index != _MORE or left == floor:
            raise ValueError("Rust 核心返回了无效的压缩边界")
        width *= 2


def python_estimate(text: str) -> int:
    """Reference implementation for Python-only builds."""
    full = sum("\u4e00" <= c <= "\u9fff" or "\u3040" <= c <= "\u30ff" for c in text)
    return full + (len(text) - full) // 4


def approx_tokens(text: str) -> int:
    if _native is None:
        return python_estimate(text)
    try:
        data = text.encode("utf-8")
    except UnicodeEncodeError:
        # Python 字符串可含孤立代理码点，Rust 的 UTF-8 字符串无法表示。
        return python_estimate(text)
    result = _native(data, len(data))
    if result > len(text):
        raise ValueError("Rust 核心返回了无效的估算值")
    return result
