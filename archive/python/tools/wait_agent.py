# tools/wait_agent.py
"""Tool that waits for pending agent input without consuming it.

The wait observes the turn's inbox: subagent completion notices and messages
queued for the current session. It never backgrounds the wait and never drains
the inbox; the pending text is still delivered to the model afterwards.
"""

from __future__ import annotations

import json

from langchain.tools import tool
from pydantic import BaseModel, Field

from tools.context import ToolContext
from tools.errors import tool_error
from tools.spec import ToolSpec

MIN_WAIT_MS = 10_000
MAX_WAIT_MS = 3_600_000
DEFAULT_WAIT_MS = 30_000


class WaitAgentArgs(BaseModel):
    """Model-visible arguments for wait_agent."""

    timeout_ms: int = Field(
        default=DEFAULT_WAIT_MS,
        description=(
            "Wait duration in milliseconds, from 10000 through 3600000. "
            "Defaults to 30000."
        ),
    )


WAIT_DESCRIPTION = """Wait for input at your next step, including subagent completion notices and messages queued for this session.

Returns immediately when input is already pending. `timedOut: false` means new input is pending and will be delivered to the model after this call finishes. The wait does not consume the input and never runs the turn in the background.

Use it only when nothing but the pending result remains; otherwise continue useful independent work."""


def build_wait_agent_tools(ctx: ToolContext) -> list:
    """Build the inbox wait tool; without a subagent service it reports unavailability."""
    service = ctx.subagents

    @tool("wait_agent", description=WAIT_DESCRIPTION, args_schema=WaitAgentArgs)
    def wait_agent(timeout_ms: int = DEFAULT_WAIT_MS) -> str:
        """Wait for pending input at the next step and report whether it arrived."""
        if service is None or not hasattr(service, "wait_for_input"):
            return tool_error(
                "wait_unavailable",
                "No inbox is attached to this runtime, so the tool cannot wait.",
                hint="Continue with the task; pending results arrive with the next user message.",
            )
        if not isinstance(timeout_ms, int) or not MIN_WAIT_MS <= timeout_ms <= MAX_WAIT_MS:
            return tool_error(
                "wait_invalid_timeout",
                f"timeout_ms must be an integer from {MIN_WAIT_MS} through {MAX_WAIT_MS}.",
            )
        arrived = bool(service.wait_for_input(timeout_ms / 1000.0))
        return json.dumps({"timedOut": not arrived})

    return [wait_agent]


TOOL_ENTRIES: tuple[ToolSpec, ...] = (
    ToolSpec(
        name="wait_agent",
        label="等待代理消息",
        description="等待子代理完成通知或新消息，不把等待转到后台",
        tool_names=("wait_agent",),
        builder=lambda _config, ctx: build_wait_agent_tools(ctx),
        capability={
            "read_only": True,
            "side_effect_scope": "none",
            "risk_level": "low",
            "permission_name": "session",
        },
    ),
)
