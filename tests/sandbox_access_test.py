# tests/sandbox_access_test.py
"""Dynamic read-only sandbox grant tool."""

from __future__ import annotations

import shutil
import tempfile
import unittest
from pathlib import Path

from tools.context import ToolContext
from tools.sandbox_access import build_sandbox_access_tools


class FakeSandbox:
    def __init__(self) -> None:
        self.grants: list[tuple[Path, str]] = []

    def grant_read(self, path: Path, *, session_id: str = "default") -> Path:
        self.grants.append((path, session_id))
        return path


class SandboxAccessToolTest(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Path(tempfile.mkdtemp(prefix="sandbox-access-"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        self.workspace = self.root / "workspace"
        self.outside = self.root / "outside"
        self.workspace.mkdir()
        self.outside.mkdir()
        self.sandbox = FakeSandbox()
        self.tool = build_sandbox_access_tools(
            ToolContext(workspace=self.workspace, sandbox=self.sandbox)
        )[0]

    def test_grants_an_existing_directory_outside_the_workspace(self) -> None:
        result = self.tool.invoke({"path": str(self.outside), "reason": "assets"})
        self.assertIn("Read access granted", result)
        self.assertEqual(self.sandbox.grants, [(self.outside.resolve(), "default")])
        self.assertIn("Writes remain workspace-only", result)

    def test_workspace_path_needs_no_grant(self) -> None:
        result = self.tool.invoke({"path": str(self.workspace)})
        self.assertIn("Already inside the workspace", result)
        self.assertEqual(self.sandbox.grants, [])

    def test_missing_directory_is_rejected(self) -> None:
        result = self.tool.invoke({"path": str(self.root / "missing")})
        self.assertTrue(result.startswith("Error: [not_a_directory]"))
        self.assertEqual(self.sandbox.grants, [])

    def test_whole_drive_is_rejected(self) -> None:
        result = self.tool.invoke({"path": str(Path(self.root.anchor))})
        self.assertTrue(result.startswith("Error: [path_not_allowed]"))
        self.assertEqual(self.sandbox.grants, [])


if __name__ == "__main__":
    unittest.main()
