"""Locate application-owned portable runtimes without downloads or host dependencies.

Provision with scripts/provision_runtimes.py before distribution. Runtime selection
only changes child PATH; all agent commands still require the configured sandbox.
"""
from __future__ import annotations

import json
import os
import platform
import sys
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path


@dataclass(frozen=True)
class BundledRuntime:
    """One app-owned command-line runtime exposed to the agent."""

    label: str
    path: Path
    version: str = ""


def runtime_root() -> Path:
    """Return the fixed bundle location, never a workspace or environment override."""
    base = Path(sys.executable).resolve().parent if getattr(sys, "frozen", False) else Path(__file__).resolve().parent.parent
    return base / "runtimes" / "win32-x64"


def runtime_paths(root: Path | None = None) -> list[Path]:
    """Return complete installed runtime directories for native Windows x64."""
    if sys.platform != "win32" or platform.machine().lower() not in {"amd64", "x86_64"}:
        return []
    root = runtime_root() if root is None else root
    try:
        if not (root / "installed.json").is_file():
            return []
        required = [root / "node" / "node.exe", root / "python" / "python.exe", root / "pnpm" / "pnpm.exe", root / "bin" / "pnpm.cmd"]
        if not all(path.is_file() for path in required):
            return []
    except OSError:
        # An inaccessible build artifact is indistinguishable from a missing
        # bundle here; fall back to the sanitized host PATH without failing the
        # command before the sandbox is reached.
        return []
    return [root / "bin", root / "node", root / "python", root / "python" / "Scripts"]


def add_runtime_path(env: dict[str, str]) -> dict[str, str]:
    """Prepend deterministic bundled tools to an already sanitized environment."""
    paths = runtime_paths()
    if paths:
        existing = env.get("PATH", "")
        env["PATH"] = os.pathsep.join([*(str(path) for path in paths), *([existing] if existing else [])])
    return env


def _runtime_versions(receipt: Path) -> dict[str, str]:
    """Read versions from the provision receipt; missing/corrupt receipts are optional."""
    try:
        modified = receipt.stat().st_mtime_ns
    except OSError:
        return {}
    return _read_runtime_versions(str(receipt), modified)


@lru_cache(maxsize=8)
def _read_runtime_versions(path_text: str, _modified: int) -> dict[str, str]:
    # The receipt carries a hash for every bundled file and is large; cache it
    # until the file changes so prompt assembly stays cheap.
    try:
        data = json.loads(Path(path_text).read_text(encoding="utf-8"))
        artifacts = data.get("lock", {}).get("artifacts", {})
        return {
            str(key): str(value.get("version", ""))
            for key, value in artifacts.items()
            if isinstance(value, dict) and value.get("version")
        }
    except (OSError, ValueError, TypeError, AttributeError):
        return {}


def bundled_runtimes() -> tuple[BundledRuntime, ...]:
    """Return the installed Python, Node.js and pnpm binaries with absolute paths.

    This is the single source used by the implicit workspace-dependencies prompt
    section. It follows :func:`runtime_paths`, so a frozen distribution resolves
    the bundle relative to the backend executable; a partial or missing bundle
    yields an empty tuple rather than a host fallback.
    """
    if not runtime_paths():
        return ()
    root = runtime_root()
    versions = _runtime_versions(root / "installed.json")
    candidates = (
        ("Python", "python", root / "python" / "python.exe"),
        ("Node.js", "node", root / "node" / "node.exe"),
        ("pnpm", "pnpm", root / "pnpm" / "pnpm.exe"),
    )
    found: list[BundledRuntime] = []
    for label, key, path in candidates:
        try:
            if not path.is_file():
                continue
        except OSError:
            continue
        found.append(BundledRuntime(label, path, versions.get(key, "")))
    return tuple(found)
