# tools/sandbox_access.py
"""Dynamic, read-only sandbox grants for directories outside the workspace.

The command sandbox is write-restricted and does not expose a path allowlist.
This tool lets the agent request one extra directory for reading; the normal
approval card is the authorization gate, and the grant never enables writes.
"""

from __future__ import annotations

import os
from pathlib import Path

from langchain.tools import tool

from tools.context import ToolContext
from tools.errors import tool_error
from tools.spec import RISK_EXEC, SIDE_EFFECT_SYSTEM, ToolSpec


def _denied_root(root: Path) -> bool:
    """Reject a whole drive and the Windows system tree; subdirectories stay allowed."""
    from tools.execution_core import guarded

    try:
        windows = Path(os.environ.get("WINDIR", r"C:\Windows")).resolve()
        parents = list(root.parents)
        allowed = root.parent != root and root != windows and windows not in parents
        data = dict(root=os.path.normcase(str(root)), windows=os.path.normcase(str(windows)),
                    parents=[os.path.normcase(str(path)) for path in parents])
        return not guarded("grant", data, allowed, False)
    except (OSError, RuntimeError):
        # 无法解析系统目录时，不能确认授权范围安全。
        return True


def build_sandbox_access_tools(ctx: ToolContext):
    """Build the user-approved read grant tool for one turn."""

    @tool
    def sandbox_access(path: str, reason: str = "") -> str:
        """Grant the command sandbox read access to a directory outside the workspace.

        Use it only when a command must read a dependency or asset tree that is
        outside the workspace; it does not grant write access. The path must be
        an existing directory. Calling this tool asks the user for approval.

        Args:
            path: Absolute directory path, or a path relative to the workspace.
            reason: One short sentence explaining why the command needs it.
        """
        raw = (path or "").strip()
        if not raw:
            return tool_error("empty_path", "path must not be empty.")
        if ctx.sandbox is None:
            return tool_error(
                "sandbox_unavailable",
                "No command sandbox is available; read access was not granted.",
            )
        grant = getattr(ctx.sandbox, "grant_read", None)
        if not callable(grant):
            return tool_error(
                "sandbox_grant_unsupported",
                "This sandbox backend cannot grant extra read roots.",
            )

        candidate = Path(raw).expanduser()
        if not candidate.is_absolute():
            if ctx.workspace is None:
                return tool_error("no_workspace", "A relative path needs a workspace.")
            candidate = ctx.workspace / candidate
        try:
            root = candidate.resolve()
        except OSError as exc:
            return tool_error("invalid_path", f"Could not resolve the path: {exc}")
        if not root.is_dir():
            return tool_error("not_a_directory", f"Directory does not exist: {root}")
        workspace = ctx.workspace.resolve() if ctx.workspace is not None else None
        if workspace is not None and (root == workspace or workspace in root.parents):
            return f"Already inside the workspace; no extra grant is needed: {root}"
        if _denied_root(root):
            return tool_error(
                "path_not_allowed",
                "Whole drives and the Windows system directory cannot be granted.",
                hint="Choose a specific dependency or asset directory.",
            )

        try:
            granted = grant(root, session_id=ctx.session_id)
        except Exception as exc:
            return tool_error("sandbox_grant_failed", f"Could not grant read access: {exc}")
        target = granted if isinstance(granted, Path) else root
        note = f" Reason: {reason.strip()}" if reason.strip() else ""
        return f"Read access granted to {target}.{note} Writes remain workspace-only."

    return [sandbox_access]


TOOL_ENTRIES: tuple[ToolSpec, ...] = (
    ToolSpec(
        name="sandbox_access",
        label="沙盒授权",
        description="为命令沙盒授予工作区外目录的只读访问",
        risk=RISK_EXEC,
        tool_names=("sandbox_access",),
        builder=lambda _config, ctx: build_sandbox_access_tools(ctx),
        capability={
            "risk_level": "high",
            "side_effect_scope": SIDE_EFFECT_SYSTEM,
            "needs_approval": True,
            "always_ask": True,
            "permission_name": "sandbox_access",
        },
    ),
)
