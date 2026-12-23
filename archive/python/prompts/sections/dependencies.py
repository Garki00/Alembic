# prompts/sections/dependencies.py
"""Workspace dependency announcement: the app-owned command-line runtimes.

This is an implicit tool: it is not exposed as a model-callable function and
does not appear in the tool settings. It exists so the system prompt can name
the exact bundled Python, Node.js and pnpm binaries, including in a frozen
distribution where the bundle lives next to the backend executable.
"""

from __future__ import annotations

from tools.runtimes import bundled_runtimes
from prompts.sections.types import STABLE, SYSTEM, PromptSection


def build_workspace_dependencies_section(*, command_tools: bool = True) -> PromptSection | None:
    """Return the absolute bundled runtime paths, or ``None`` when unavailable."""
    if not command_tools:
        return None
    runtimes = bundled_runtimes()
    if not runtimes:
        return None

    lines = [
        "# Workspace dependencies",
        "The application ships its own command-line runtimes. Use these absolute "
        "paths for project commands instead of host installations:",
    ]
    for runtime in runtimes:
        version = f" {runtime.version}" if runtime.version else ""
        lines.append(f"- {runtime.label}{version}: `{runtime.path}`")
    lines.append(
        "`python`, `node`, and `pnpm` on PATH already resolve to these copies. "
        "Prefer a repository-local environment (`.venv`, `node_modules/.bin`) when "
        "the project defines one; do not hardcode a host interpreter path."
    )
    return PromptSection(
        name="Workspace Dependencies",
        source="workspace_dependencies",
        content="\n".join(lines),
        cache_hint=STABLE,
        target=SYSTEM,
    )
