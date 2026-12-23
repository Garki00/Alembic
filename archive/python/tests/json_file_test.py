# tests/json_file_test.py
"""``_JsonFile`` picks up changes made by another process.

During the Rust gateway migration two processes read and write the same config
files. If Python kept serving its first in-memory snapshot it would never see
what the other process wrote, so "saved the setting but it does not apply".
These tests pin down three things: an external rewrite is visible on the next
load, load returns independent copies, and a failed write keeps the in-memory
state instead of letting stale disk content win.
"""

import json
import shutil
import unittest
from pathlib import Path
from unittest.mock import patch
from uuid import uuid4

from config.store import _JsonFile


def make_dir() -> Path:
    root = Path(__file__).resolve().parents[1] / ".tmp" / "tests"
    root.mkdir(parents=True, exist_ok=True)
    path = root / f"jsonfile_{uuid4().hex[:12]}"
    path.mkdir()
    return path


class JsonFileReloadTest(unittest.TestCase):
    def setUp(self) -> None:
        self.dir = make_dir()
        self.addCleanup(shutil.rmtree, self.dir, ignore_errors=True)
        self.path = self.dir / "settings.json"

    def write(self, payload: object) -> None:
        self.path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")

    def test_external_rewrite_is_visible_on_next_load(self) -> None:
        self.write({"value": 1})
        store = _JsonFile(self.path)
        self.assertEqual(store.load({})["value"], 1)

        # 另一个进程（迁移期是 Rust）改写文件
        self.write({"value": 2})
        self.assertEqual(store.load({})["value"], 2)

    def test_external_rewrite_after_missing_file_is_visible(self) -> None:
        store = _JsonFile(self.path)
        self.assertEqual(store.load({"default": True}), {"default": True})

        self.write({"value": 7})
        self.assertEqual(store.load({"default": True})["value"], 7)

    def test_external_delete_is_visible(self) -> None:
        self.write({"value": 1})
        store = _JsonFile(self.path)
        self.assertEqual(store.load({})["value"], 1)

        self.path.unlink()
        self.assertEqual(store.load({"fallback": True}), {"fallback": True})

    def test_external_rewrite_with_same_length_is_visible(self) -> None:
        """A rewrite of identical length must still be noticed."""
        self.write({"value": 11})
        store = _JsonFile(self.path)
        self.assertEqual(store.load({})["value"], 11)

        self.write({"value": 22})
        self.assertEqual(store.load({})["value"], 22)

    def test_load_returns_independent_copies(self) -> None:
        self.write({"items": [1]})
        store = _JsonFile(self.path)
        first = store.load({})
        first["items"].append(2)

        self.assertEqual(store.load({}), {"items": [1]})

    def test_save_then_load_serves_from_cache(self) -> None:
        """Our own write becomes the newest state without re-reading the file."""
        store = _JsonFile(self.path)
        store.save({"value": 3})
        with patch.object(Path, "read_text", side_effect=AssertionError("must not re-read")):
            self.assertEqual(store.load({})["value"], 3)

    def test_invalid_json_falls_back_to_default_then_recovers(self) -> None:
        store = _JsonFile(self.path)
        self.path.write_text("{ not json", encoding="utf-8")
        self.assertEqual(store.load({"fallback": True}), {"fallback": True})

        self.write({"value": 5})
        self.assertEqual(store.load({"fallback": True})["value"], 5)

    def test_read_error_keeps_last_good_cache(self) -> None:
        """A transient read failure must not reset the store to defaults."""
        self.write({"value": 1})
        store = _JsonFile(self.path)
        self.assertEqual(store.load({})["value"], 1)

        # 另一个进程正在替换文件时读取可能失败（共享冲突）
        self.write({"value": 2})
        with patch.object(Path, "read_text", side_effect=OSError("sharing violation")):
            self.assertEqual(store.load({"fallback": True})["value"], 1)

        # 失败不推进戳记，下一次还能读到新内容
        self.assertEqual(store.load({})["value"], 2)

    def test_corrupt_external_write_keeps_last_good_cache(self) -> None:
        """A corrupt file written by someone else must not wipe the good state."""
        self.write({"value": 1})
        store = _JsonFile(self.path)
        self.assertEqual(store.load({})["value"], 1)

        self.path.write_text("{ not json", encoding="utf-8")
        self.assertEqual(store.load({"fallback": True})["value"], 1)

        self.write({"value": 3})
        self.assertEqual(store.load({})["value"], 3)

    def test_write_failure_keeps_in_memory_state(self) -> None:
        """On a read-only directory the in-memory state must survive the next load."""
        store = _JsonFile(self.path)
        with patch("config.store.os.replace", side_effect=OSError("read-only")):
            store.save({"value": 9})

        self.assertEqual(store.load({})["value"], 9)


if __name__ == "__main__":
    unittest.main()
