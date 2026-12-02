# tools/sandbox/base.py
"""Command sandbox interfaces.

Production command execution must go through :class:`SandboxRunner`. The
runner creates the child process, applies the filesystem policy, and returns a
handle with the inherited restrictions. There is deliberately no
"run without sandbox" method.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Any, Protocol


class SandboxError(RuntimeError):
    """Sandbox setup or launch failure; carries a stable machine code."""

    def __init__(self, code: str, message: str, *, hint: str = "") -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.hint = hint


@dataclass(frozen=True)
class SandboxPolicy:
    """Filesystem policy for one command."""

    workspace: Path
    session_id: str = "default"
    temp_dir: Path | None = None


@dataclass
class SandboxResult:
    """Completed command result."""

    exit_code: int
    stdout: str
    stderr: str
    duration_seconds: float = 0.0
    cancelled: bool = False
    timed_out: bool = False
    violation: str = ""


@dataclass
class SandboxStatus:
    """Result of the startup/health check shown in the UI."""

    ready: bool
    backend: str
    platform: str
    detail: str = ""
    enforcement: str = "partial"
    reasons: tuple[str, ...] = ()

    def public(self) -> dict[str, Any]:
        return {
            "ready": self.ready,
            "backend": self.backend,
            "platform": self.platform,
            "detail": self.detail,
            "enforcement": self.enforcement,
            "reasons": list(self.reasons),
        }


class SandboxProcess(Protocol):
    """Minimal process interface used by shell and the process manager."""

    @property
    def pid(self) -> int: ...

    def poll(self) -> int | None: ...

    def wait(self, timeout: float | None = None) -> int: ...

    def terminate(self, timeout: float = 5.0) -> None: ...

    def close(self) -> None: ...


class SandboxRunner(Protocol):
    """Platform backend contract."""

    def status(self) -> SandboxStatus: ...

    def prepare_workspace(self, policy: SandboxPolicy) -> None: ...

    def spawn(
        self,
        *,
        command: str,
        cwd: Path,
        env: dict[str, str],
        policy: SandboxPolicy,
        stdout_path: Path | None = None,
        stderr_path: Path | None = None,
        stdin: bool = False,
        tty: bool = False,
        shell: bool = False,
    ) -> SandboxProcess: ...

    def close(self) -> None: ...


def sandbox_unavailable(message: str, *, hint: str = "") -> SandboxError:
    return SandboxError("sandbox_unavailable", message, hint=hint)
