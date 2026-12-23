# agents/agent.py
"""Agent assembly: model, tools, and runtime guards such as retries and call limits.

The tool list is not hard-coded here; it is derived from :mod:`tools.registry`,
so the web UI and the CLI always share one tool set.
"""

from __future__ import annotations

from dataclasses import replace
from pathlib import Path

from langchain.agents import create_agent
from langchain.agents.middleware import (
    AgentMiddleware,
    ModelRetryMiddleware,
)
from langchain_deepseek import ChatDeepSeek

from config.settings import settings
from prompts.builder import SURFACE_CLI, build_system_prompt
from tools.catalog import (
    TOOL_SEARCH_NAME,
    ToolActivation,
    build_contracts,
    enabled_tool_names,
    entry_names_for_tools,
    resolve_exposure,
    turn_disallowed_tools,
)
from tools.context import SessionRef, ToolContext
from tools.images import vision_from_model
from tools.registry import build_tools, tool_timeouts

from agents.approval import (
    DEFAULT_PERMISSION_MODE,
    ApprovalGate,
    ApprovalPolicy,
    console_asker,
    normalize_permission_mode,
)
from agents.loop_guard import (
    ParallelToolGateMiddleware,
    RepeatToolReminderMiddleware,
    ToolTimeoutMiddleware,
)
from config.permission_rules import PermissionRulesStore, PermissionRuleset, load_project_rules
from agents.compaction import PrefixSummarizer
from agents.model_usage import stabilize_stream_usage
from agents.react import ReActAgent


def cli_tool_context(
    *,
    session_ref: SessionRef | None = None,
    asker=None,
    todo_store=None,
    process_manager=None,
    sandbox=None,
    sandbox_policy=None,
) -> ToolContext:
    """Tool context for CLI mode; the workspace defaults to the current directory."""
    workspace = Path(settings.workspace_dir or Path.cwd()).expanduser().resolve()
    return ToolContext(
        workspace=workspace,
        max_output_chars=settings.max_tool_output_chars,
        command_timeout=float(settings.command_timeout),
        terminal=settings.terminal_preference,
        session=session_ref or SessionRef(settings.session_id),
        asker=asker,
        todo_store=todo_store,
        process_manager=process_manager,
        sandbox=sandbox,
        sandbox_policy=sandbox_policy,
    )


def cli_enabled_tools() -> set[str]:
    """Load extensions before reading persisted CLI tool enable states."""
    from extensions.manager import get_default_manager
    from config.store import ToolStore

    get_default_manager()
    return ToolStore().enabled_tools()


def build_default_tools(ctx: ToolContext | None = None) -> list:
    """Build tool instances from the CLI configuration."""
    from config.store import ToolStore

    enabled = cli_enabled_tools()
    return build_tools(enabled, ToolStore().configs(), ctx or cli_tool_context())


def cli_permission_mode() -> str:
    """Read the persisted default permission mode; CLI runs with the same modes as the web UI."""
    try:
        from config.store import PreferencesStore

        return normalize_permission_mode(PreferencesStore().get().get("permission_mode"))
    except Exception:  # preferences are optional for the CLI
        return DEFAULT_PERMISSION_MODE


def cli_permission_rules() -> PermissionRuleset:
    """Load the CLI's user rules from the application data directory."""
    return PermissionRulesStore(Path(settings.data_dir) / "permissions.json").get()


def cli_custom_system_prompt() -> str:
    """Read the selected named prompt body used by the CLI."""
    try:
        from config.store import PreferencesStore, PromptStore

        store = PromptStore()
        store.migrate_legacy(str(PreferencesStore().get().get("custom_system_prompt") or ""))
        return store.selected_content()
    except Exception:  # prompts are optional for the CLI
        return ""


def build_cli_approval() -> ApprovalGate | None:
    """CLI approval switch: asks on the terminal, enabled by default.

    ``APPROVAL_ENABLED=false`` only disables approval prompts; irreversible
    high-risk commands are still rejected by the command policy, and explicit ask
    rules stay closed instead of turning into allows.
    """
    mode = cli_permission_mode()
    workspace = Path(settings.workspace_dir or Path.cwd()).expanduser().resolve()
    return ApprovalGate(
        policy=ApprovalPolicy(
            mode=mode,
            rules=cli_permission_rules(),
            project_rules=load_project_rules(workspace),
            prompts_enabled=settings.approval_enabled,
            shell=settings.terminal_preference,
        ),
        ask=console_asker,
    )


def build_model() -> ChatDeepSeek:
    """Create the chat model; the same model also summarizes earlier conversation."""
    if not settings.deepseek_api_key:
        raise RuntimeError("缺少 DEEPSEEK_API_KEY，请在 .env 中配置后再运行。")
    if not settings.model_name:
        raise RuntimeError("缺少 MODEL_NAME，请在 .env 中填写模型名称后再运行。")
    return stabilize_stream_usage(
        ChatDeepSeek(
            model=settings.model_name,
            temperature=0,
            api_key=settings.deepseek_api_key,
        )
    )


def cli_subagent_models() -> dict[str, str]:
    """Read the built-in subagent model preferences for CLI delegation."""
    try:
        from config.store import PreferencesStore

        value = PreferencesStore().get().get("subagent_models")
    except Exception:  # preferences are optional for the CLI
        return {}
    return {str(key): str(item) for key, item in value.items()} if isinstance(value, dict) else {}


def cli_model_config():
    """Describe the CLI's env model as a ModelConfig for child agents.

    Returns ``None`` when the CLI has no model name, which keeps delegation on the
    parent model and lets a profile that names a model fail explicitly.
    """
    if not settings.model_name:
        return None
    from config.store import ModelConfig

    from agents.model_factory import PROVIDER_BASE_URLS

    return ModelConfig(
        id="cli",
        name=settings.model_name,
        provider="deepseek",
        provider_id="deepseek",
        provider_name="DeepSeek",
        model=settings.model_name,
        base_url=PROVIDER_BASE_URLS["deepseek"],
        api_key=settings.deepseek_api_key or "",
        thinking="none",
        thinking_levels=["low", "high", "max"],
        supports_reasoning=True,
        supports_images=False,
        context_length=settings.model_context_window,
        max_output_tokens=0,
    )


def build_middleware(
    approval: "ApprovalGate | None" = None,
    *,
    exposure=None,
) -> list[AgentMiddleware]:
    """Runtime guard middleware:

    - retry failed model calls automatically (network jitter, rate limits);
    - remind the model when it repeats one call with identical arguments (advisory only);
    - control request exposure and route deferred execution;
    - approval, so a human decision sits inside the model call;
    - the per-step parallel gate, then the cooperative timeout a tool declares as
      the innermost layer: the budget covers the tool's own execution, not the
      time a person spends deciding or waiting for a parallel slot.

    There is no per-turn call budget: the loop ends when the model stops calling
    tools or when the user cancels.
    """

    # 重试耗尽时交给会话的错误通道，避免把供应商异常写成代理回复。
    middleware: list[AgentMiddleware] = [
        ModelRetryMiddleware(max_retries=settings.model_max_retries, on_failure="error"),
    ]
    if settings.repeat_tool_reminder:
        middleware.append(
            RepeatToolReminderMiddleware(tuple(settings.repeat_reminder_thresholds))
        )
    if exposure is not None:
        middleware.append(exposure)
    if approval is not None:
        from agents.approval import ApprovalMiddleware

        middleware.append(ApprovalMiddleware(approval))
    middleware.append(
        ParallelToolGateMiddleware(
            settings.max_parallel_tool_calls if settings.enable_parallel_tool_calls else 1
        )
    )
    middleware.append(ToolTimeoutMiddleware(tool_timeouts()))
    return middleware


def build_agent(
    *,
    model=None,
    tools=None,
    middleware=None,
    approval: ApprovalGate | None = None,
    ctx: ToolContext | None = None,
    engine: str | None = None,
    subagents=None,
):
    """Assemble the agent; dependencies are injectable for tests or model substitution.

    ``engine="tool_calling"`` (default) uses native tool calling from LangChain
    ``create_agent``; ``engine="react"`` runs the native ReAct text loop (strict
    single-step parsing, an optional compatibility mode). Passing ``middleware``
    is treated as tool_calling.
    """
    agent, _summarizer = assemble_agent(
        model=model,
        tools=tools,
        middleware=middleware,
        approval=approval,
        ctx=ctx,
        engine=engine,
        subagents=subagents,
    )
    return agent


def assemble_agent(
    *,
    model=None,
    tools=None,
    middleware=None,
    approval: ApprovalGate | None = None,
    ctx: ToolContext | None = None,
    engine: str | None = None,
    subagents=None,
):
    """Return ``(agent, summarizer)`` so compaction can replay the live prefix.

    The summarizer must see the same system prompt and the same tool declarations
    as the agent itself; otherwise its auxiliary request stops matching the
    conversation's cached prefix at the first differing byte.
    """
    resolved_engine = (engine or settings.agent_engine).strip().lower()
    chat_model = model or build_model()
    tool_ctx = ctx or cli_tool_context()
    if tool_ctx.vision is None:
        tool_ctx = replace(tool_ctx, vision=vision_from_model(chat_model))
    managed = tools is None
    enabled_entries = cli_enabled_tools() if managed else entry_names_for_tools(
        {str(getattr(tool, "name", "")) for tool in tools}
    )
    enabled_names = enabled_tool_names(enabled_entries)
    activation = tool_ctx.activation or ToolActivation()
    updates: dict = {}
    if tool_ctx.activation is None:
        updates["activation"] = activation
    if not tool_ctx.enabled_tool_names:
        updates["enabled_tool_names"] = enabled_names
    if updates:
        tool_ctx = replace(tool_ctx, **updates)
    if subagents is not None and tool_ctx.subagents is None:
        from agents.model_factory import create_chat_model
        from agents.subagents.manager import LaunchContext

        tool_ctx = replace(
            tool_ctx,
            subagents=subagents.bind(
                LaunchContext(
                    session_id=tool_ctx.session_id,
                    workspace=tool_ctx.workspace or Path.cwd(),
                    model=chat_model,
                    model_cfg=cli_model_config(),
                    model_factory=create_chat_model,
                    builtin_model_overrides=cli_subagent_models(),
                    enabled_tools=set(enabled_entries),
                    # The child resolves its own exposure from the full enabled set.
                    visible_tools=set(enabled_names),
                    tool_configs={},
                    approval=approval,
                    asker=tool_ctx.asker,
                    emit=tool_ctx.emit,
                    terminal=tool_ctx.terminal,
                    surface=SURFACE_CLI,
                    engine=resolved_engine,
                    activation=activation,
                    sandbox=tool_ctx.sandbox,
                    sandbox_policy=tool_ctx.sandbox_policy,
                    cancel_event=tool_ctx.cancel_event,
                    vision=tool_ctx.vision,
                    todo_store=tool_ctx.todo_store,
                    process_manager=tool_ctx.process_manager,
                )
            ),
        )
    # The delegation tools capture the bound service at build time, so the agent's
    # tool set must be assembled after the context carries the manager.
    if managed:
        tools = build_default_tools(tool_ctx)
    contracts = build_contracts(tools)
    disallowed = turn_disallowed_tools(tool_ctx)
    exposure = resolve_exposure(
        contracts,
        activation,
        turn_disallowed=disallowed,
        search_enabled=any(contract.name == TOOL_SEARCH_NAME for contract in contracts),
    )
    effective_engine = "tool_calling" if middleware is not None else resolved_engine
    system_prompt = build_system_prompt(
        str(tool_ctx.workspace) if tool_ctx.workspace else "",
        tools=exposure.visible,
        deferred_tools=exposure.deferred,
        terminal=tool_ctx.terminal,
        surface=SURFACE_CLI,
        engine=effective_engine,
        model=settings.model_name,
        custom_prompt=cli_custom_system_prompt(),
    )

    if resolved_engine == "react" and middleware is None:
        agent = ReActAgent(
            chat_model,
            tools,
            system_prompt,
            approval=approval,
            activation=activation,
            basic_names=[name for name in exposure.visible if name not in exposure.controls],
            extended_names=sorted(exposure.deferred),
            meta_names=sorted(exposure.controls),
            model_max_retries=settings.model_max_retries,
            max_output_chars=settings.max_tool_output_chars,
        )
        summarizer = PrefixSummarizer(
            model=chat_model,
            system_prompt=system_prompt,
            engine="react",
            max_tokens=settings.compact_summary_max_tokens or None,
        )
        return agent, summarizer

    visibility = None
    if managed:
        from agents.tool_exposure import ToolExposureMiddleware

        visibility = ToolExposureMiddleware(
            contracts=contracts,
            exposure=exposure,
            activation=activation,
            tools=tools,
            turn_disallowed=disallowed,
        )
    if middleware is None:
        middleware = build_middleware(approval, exposure=visibility)
    agent = create_agent(
        chat_model,
        tools=tools,
        system_prompt=system_prompt,
        middleware=middleware,
    )
    summarizer = PrefixSummarizer(
        model=chat_model,
        system_prompt=system_prompt,
        tools=(
            (lambda: [tool for tool in tools if getattr(tool, "name", "") in exposure.visible])
            if managed
            else tools
        ),
        engine="tool_calling",
        max_tokens=settings.compact_summary_max_tokens or None,
    )
    return agent, summarizer
