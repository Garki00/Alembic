"""Shared native decisions for tool dispatch and file operations."""

from agents import native_core


def registration(rows, enabled):
    """Build ordinary tools before catalog consumers without expanding authorizations."""
    expected = [[], []]
    for name, meta, buildable in rows:
        if buildable and name in enabled:
            expected[int(meta)].append(name)
    return tuple(guarded("registration", dict(rows=rows, enabled=sorted(enabled)), expected, [[], []]))


def replacement(text: str, old: str, new: str, many: bool) -> tuple[int, str | None]:
    if not old:
        raise ValueError("old_string must not be empty.")
    if native_core.available():
        count, updated = native_core.request("replace", [text, old, new, many])
        if type(count) is not int or count < 0 or (
            (count == 1 or (count > 1 and many)) != isinstance(updated, str)
        ):
            raise ValueError("Invalid replacement plan.")
        return count, updated
    count = text.count(old)
    if not count or (count > 1 and not many):
        return count, None
    return count, text.replace(old, new)


def guarded(operation, payload, expected, denied):
    """Require agreement with the reference policy before granting access."""
    if not native_core.available():
        return expected
    try:
        result = native_core.request(operation, payload)
    except Exception:
        return denied
    return result if result == expected else denied


def read_state(entry, current):
    previous, complete = entry if entry is not None else (None, False)
    if entry is None:
        expected = "read_required"
    elif previous != current:
        expected = "stale_read"
    else:
        expected = "complete" if complete else "partial"
    return guarded("read", [previous, current, complete], expected, "stale_read")


def unsupported_terminal(name: str) -> str:
    from tools.errors import tool_error

    reason = (
        "WSL terminals are not supported under the Windows sandbox: WSL processes do not inherit the restricted token."
        if name == "wsl" else
        "Git Bash cannot run under the write-restricted sandbox: MSYS2 creates a named signal pipe "
        "whose default security descriptor does not grant the sandbox capability."
    )
    return tool_error("sandbox_unsupported", reason, hint="Use cmd or PowerShell 7 when the sandbox is active.")


def terminal_gate(name, sandbox, policy):
    if name in ("gitbash", "wsl"):
        expected = "sandbox_unsupported"
    elif name not in ("cmd", "powershell"):
        expected = "unknown_terminal"
    elif sandbox is None or policy is None:
        expected = "sandbox_unavailable"
    else:
        expected = "run"
    return guarded("terminal", [name, sandbox is not None, policy is not None],
                   expected, "sandbox_unavailable")


def route(indirect, blocked, deferred, loaded, present):
    if blocked:
        expected = "tool_unavailable_this_turn"
    elif not indirect and deferred:
        expected = "tool_not_loaded"
    elif indirect and not deferred:
        expected = "not_a_deferred_tool"
    elif indirect and not loaded:
        expected = "schema_not_loaded"
    elif indirect and not present:
        expected = "tool_unavailable"
    else:
        expected = "run"
    return guarded("route", [indirect, blocked, deferred, loaded, present],
                   expected, "tool_unavailable_this_turn")


def extension_status(closed, enabled, connected, unchanged):
    expected = "disabled" if closed or not enabled or not connected else "ready" if unchanged else "changed"
    return guarded("extension", [closed, enabled, connected, unchanged], expected, "disabled")


def numbered(text: str, start: int) -> list[str]:
    if native_core.available():
        return native_core.request("numbered", [text, start])
    lines = text.split("\n")
    width = len(str(start + len(lines) - 1))
    return [f"{index:>{width}}| {line}" for index, line in enumerate(lines, start)]


def git_status(lines: list[str]) -> tuple[str, list[str]]:
    if native_core.available():
        return tuple(native_core.request("git_status", lines))
    branch = ""
    changes = []
    for line in lines:
        if line.startswith("## "):
            branch = line[3:].strip()
        elif line.strip():
            changes.append(line)
    return branch, changes


def log_tail(lines: list[str], limit: int) -> str:
    if native_core.available():
        return native_core.request("log_tail", [lines, limit])
    if len(lines) > limit:
        lines = [f"…[{len(lines)} log lines total; showing the last {limit}]…", *lines[-limit:]]
    return "\n".join(lines)
