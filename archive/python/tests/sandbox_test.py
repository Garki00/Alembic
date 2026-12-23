# tests/sandbox_test.py
"""Offline tests for the Windows workspace-write sandbox identities."""

from __future__ import annotations

import os
import unittest
from pathlib import Path

from tools.sandbox.base import SandboxPolicy, SandboxStatus
from tools.sandbox.windows_acl import (
    _NESTED_TOKEN_DETAIL,
    _probe_failure,
    temp_write_sid,
    workspace_write_sid,
)

_SID_PATTERN = r"^S-1-5-21-\d+-\d+-\d+-\d+$"


class SandboxIdentityTest(unittest.TestCase):
    def test_workspace_sid_is_stable_across_spelling_and_case(self) -> None:
        first = workspace_write_sid(Path(r"D:\Work\Repo"))
        second = workspace_write_sid(Path(r"d:\work\repo"))
        self.assertEqual(first, second)
        self.assertRegex(first, _SID_PATTERN)

    def test_workspace_sid_differs_between_workspaces(self) -> None:
        self.assertNotEqual(
            workspace_write_sid(Path(r"D:\Work\One")),
            workspace_write_sid(Path(r"D:\Work\Two")),
        )

    def test_temp_sid_is_stable_for_one_directory(self) -> None:
        directory = Path(r"C:\Users\example\AppData\Local\Temp\alembic-sbx-a")
        self.assertEqual(temp_write_sid(directory), temp_write_sid(directory))
        self.assertRegex(temp_write_sid(directory), _SID_PATTERN)

    def test_temp_sid_differs_between_directories(self) -> None:
        self.assertNotEqual(
            temp_write_sid(Path(r"C:\Temp\alembic-sbx-a")),
            temp_write_sid(Path(r"C:\Temp\alembic-sbx-b")),
        )


class SandboxPolicyTest(unittest.TestCase):
    def test_policy_defaults_to_one_session(self) -> None:
        policy = SandboxPolicy(workspace=Path.cwd())
        self.assertEqual(policy.session_id, "default")
        self.assertIsNone(policy.temp_dir)

    def test_status_public_shape(self) -> None:
        status = SandboxStatus(True, "windows-acl", "win32", "ready", "partial")
        payload = status.public()
        self.assertTrue(payload["ready"])
        self.assertEqual(payload["enforcement"], "partial")
        self.assertEqual(payload["reasons"], [])
        self.assertNotIn("network_modes", payload)


class SandboxTokenProbeTest(unittest.TestCase):
    def test_nested_token_failure_gets_actionable_detail(self) -> None:
        detail, reason = _probe_failure(True, "Could not create the restricted token.")
        self.assertEqual(detail, _NESTED_TOKEN_DETAIL)
        self.assertEqual(reason, "sandbox_nested_token")

    def test_plain_failure_keeps_win32_detail(self) -> None:
        detail, reason = _probe_failure(False, "Could not create the restricted token.")
        self.assertEqual(detail, "Could not create the restricted token.")
        self.assertEqual(reason, "sandbox_token_unavailable")

    @unittest.skipUnless(os.name == "nt", "Windows-only status")
    def test_cached_probe_failure_keeps_nested_reason(self) -> None:
        from tools.sandbox.windows_acl import WindowsAclSandbox

        sandbox = WindowsAclSandbox()
        sandbox._probe_error = _NESTED_TOKEN_DETAIL
        sandbox._probe_reason = "sandbox_nested_token"
        status = sandbox.status()
        self.assertFalse(status.ready)
        self.assertEqual(status.reasons, ("sandbox_nested_token",))


if __name__ == "__main__":
    unittest.main()
