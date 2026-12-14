"""Shared loader for the optional Rust core."""

import ctypes
import json
import sys
from pathlib import Path


def _load_native():
    if getattr(sys, "frozen", False):
        return None
    name = {"win32": "alembic_core.dll", "darwin": "libalembic_core.dylib"}.get(
        sys.platform, "libalembic_core.so"
    )
    path = Path(__file__).resolve().parents[1] / "rust" / "target" / "release" / name
    if not path.is_file():
        return None
    return ctypes.CDLL(str(path))


_lib = _load_native()


def bind(name, result, *args):
    if _lib is None:
        return None
    fn = getattr(_lib, name)
    fn.argtypes = args
    fn.restype = result
    return fn


_call = bind("alembic_json_v1", ctypes.c_void_p, ctypes.c_char_p, ctypes.c_size_t)
_release = bind("alembic_json_free_v1", None, ctypes.c_void_p)


def available() -> bool:
    return _lib is not None


def request(operation: str, payload):
    """Transfer one owned JSON result and release it even on decode errors."""
    data = json.dumps([operation, payload], ensure_ascii=False, allow_nan=False).encode()
    pointer = _call(data, len(data))
    if not pointer:
        raise ValueError(f"Rust 核心拒绝了请求 {operation}")
    try:
        return json.loads(ctypes.string_at(pointer))
    finally:
        _release(pointer)
