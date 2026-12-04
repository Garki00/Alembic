# config/settings.py
"""Runtime configuration: every value comes from environment variables (which the
project root ``.env`` can supply).
"""

import os
import sys
from pathlib import Path

from dotenv import load_dotenv

load_dotenv()

_PROJECT_ROOT = Path(__file__).resolve().parent.parent


def resolve_app_home() -> Path:
    """User-level data directory."""
    env = (os.getenv("ALEMBIC_HOME", "").strip() or os.getenv("SMART_AGENT_HOME", "").strip())
    if env:
        return Path(env).expanduser().resolve()

    if sys.platform == "win32":
        base = os.getenv("APPDATA") or str(Path.home() / "AppData" / "Roaming")
    elif sys.platform == "darwin":
        base = str(Path.home() / "Library" / "Application Support")
    else:
        base = os.getenv("XDG_DATA_HOME") or str(Path.home() / ".local" / "share")
    return Path(base) / "Alembic"


def resolve_default_workspace() -> Path:
    """Workspace added by default on the first run."""
    env = os.getenv("WORKSPACE_DIR", "").strip()
    if env:
        return Path(env).expanduser().resolve()
    if getattr(sys, "frozen", False):
        return Path.home()
    return _PROJECT_ROOT


def _env_int(name: str, default: int) -> int:
    """Read a positive integer environment variable."""
    raw = os.getenv(name)
    if raw is None or not raw.strip():
        return default
    try:
        value = int(raw)
    except ValueError:
        return default
    return value if value > 0 else default


def _env_nonneg_int(name: str, default: int) -> int:
    """Read a non-negative integer environment variable (0 disables a feature)."""
    raw = os.getenv(name)
    if raw is None or not raw.strip():
        return default
    try:
        value = int(raw)
    except ValueError:
        return default
    return value if value >= 0 else default


def _env_int_list(name: str, default: list[int]) -> list[int]:
    """Read a comma-separated list of positive integers (for example reminder thresholds)."""
    raw = os.getenv(name)
    if raw is None or not raw.strip():
        return list(default)
    values: list[int] = []
    for part in raw.split(","):
        try:
            value = int(part.strip())
        except ValueError:
            continue
        if value > 0:
            values.append(value)
    return sorted(set(values)) or list(default)


def _env_float(name: str, default: float, *, upper: float) -> float:
    """Read a float environment variable in the range (0, upper]."""
    raw = os.getenv(name)
    if raw is None or not raw.strip():
        return default
    try:
        value = float(raw)
    except ValueError:
        return default
    return value if 0 < value <= upper else default


def _env_bool(name: str, default: bool) -> bool:
    """Read a boolean environment variable."""
    raw = os.getenv(name)
    if raw is None:
        return default
    return raw.strip().lower() not in {"0", "false", "no", "off"}


class Settings:
    # 模型配置
    model_name = os.getenv("MODEL_NAME", "")
    deepseek_api_key = os.getenv("DEEPSEEK_API_KEY")

    # Agent 引擎
    agent_engine = os.getenv("AGENT_ENGINE", "tool_calling").strip().lower()
    if agent_engine not in {"react", "tool_calling"}:
        agent_engine = "tool_calling"

    # 数据目录
    app_home = str(resolve_app_home())
    legacy_root = str(_PROJECT_ROOT)

    # 会话与上下文
    memory_dir = os.getenv("MEMORY_DIR", os.path.join(app_home, "memory"))
    session_id = os.getenv("SESSION_ID", "default")

    # 网页工作区
    data_dir = os.getenv("DATA_DIR", os.path.join(app_home, "data"))
    models_file = os.getenv("MODELS_FILE", os.path.join(data_dir, "models.json"))
    tools_file = os.getenv("TOOLS_FILE", os.path.join(data_dir, "tools.json"))
    workspace_file = os.getenv("WORKSPACE_FILE", os.path.join(data_dir, "workspace.json"))
    preferences_file = os.getenv("PREFERENCES_FILE", os.path.join(data_dir, "preferences.json"))
    default_workspace = str(resolve_default_workspace())
    web_host = os.getenv("WEB_HOST", "127.0.0.1")
    web_port = _env_int("WEB_PORT", 8000)

    # 前后端分离
    frontend_url = os.getenv("FRONTEND_URL", "http://127.0.0.1:5173")
    cors_origins = [
        origin.strip()
        for origin in os.getenv(
            "CORS_ORIGINS",
            "http://127.0.0.1:5173,http://localhost:5173,"
            "http://127.0.0.1:4173,http://localhost:4173",
        ).split(",")
        if origin.strip()
    ]

    # ============================================================================
    # 上下文管理优化
    # ============================================================================

    model_context_window = _env_int("MODEL_CONTEXT_WINDOW", 200000)
    # Trigger budget: a share of the window, capped by what is left after the
    # reply reserve and a headroom that scales with the window (bounded above),
    # so small windows never collapse to zero and large windows do not compact
    # too early. RETENTION is a share of the usable window kept verbatim.
    compact_trigger_ratio = _env_float("COMPACT_TRIGGER_RATIO", 0.80, upper=1.0)
    compact_min_trigger_ratio = _env_float("COMPACT_MIN_TRIGGER_RATIO", 0.35, upper=1.0)
    compact_headroom_tokens = _env_int("COMPACT_HEADROOM_TOKENS", 65536)
    compact_headroom_ratio = _env_float("COMPACT_HEADROOM_RATIO", 0.20, upper=1.0)
    compact_retain_ratio = _env_float("COMPACT_RETAIN_RATIO", 0.16, upper=1.0)
    compact_min_retain_tokens = _env_int("COMPACT_MIN_RETAIN_TOKENS", 1024)
    compact_output_reserve_tokens = _env_int("COMPACT_OUTPUT_RESERVE_TOKENS", 8192)
    compact_reserve_tokens = _env_int("COMPACT_RESERVE_TOKENS", 12000)
    max_context_tokens = _env_int("MAX_CONTEXT_TOKENS", 0)
    keep_recent_messages = _env_int("KEEP_RECENT_MESSAGES", 12)
    max_tool_output_tokens = _env_int("MAX_TOOL_OUTPUT_TOKENS", 12000)

    # 压缩策略：摘要器回放当前前缀以复用提供方缓存（见 agents/compaction.py）
    compact_summary_max_tokens = _env_int("COMPACT_SUMMARY_MAX_TOKENS", 0)
    compaction_retries = _env_nonneg_int("COMPACTION_RETRIES", 1)
    overflow_recovery = _env_bool("OVERFLOW_RECOVERY", True)
    overflow_retain_messages = _env_int("OVERFLOW_RETAIN_MESSAGES", 4)

    # ============================================================================
    # 任务执行能力
    # ============================================================================

    # 单轮的模型调用与工具调用不设次数上限：循环由模型自己结束，或由用户停止。
    # 保留的约束是每步并行调用数、重复调用的提醒（仅提示），以及工具自己声明的
    # 合作式超时（见 agents/loop_guard.py）。
    model_max_retries = _env_int("MODEL_MAX_RETRIES", 3)

    # 并行工具调用
    enable_parallel_tool_calls = _env_bool("ENABLE_PARALLEL_TOOL_CALLS", True)
    max_parallel_tool_calls = _env_int("MAX_PARALLEL_TOOL_CALLS", 10)
    enable_tool_call_batching = _env_bool("ENABLE_TOOL_CALL_BATCHING", True)

    # 同一个工具以完全相同的参数连续调用时，在这些次数上提醒模型换一条路。
    repeat_tool_reminder = _env_bool("REPEAT_TOOL_REMINDER", True)
    repeat_reminder_thresholds = _env_int_list(
        "REPEAT_TOOL_REMINDER_THRESHOLDS", [3, 5, 8]
    )

    # ============================================================================
    # 工具运行时优化
    # ============================================================================

    max_tool_output_chars = _env_int("MAX_TOOL_OUTPUT_CHARS", 48000)
    command_timeout = _env_int("COMMAND_TIMEOUT", 300)
    long_running_timeout = _env_int("LONG_RUNNING_TIMEOUT", 1800)
    workspace_dir = os.getenv("WORKSPACE_DIR", "")

    # ============================================================================
    # 智能缓存与优化
    # ============================================================================

    enable_tool_output_cache = _env_bool("ENABLE_TOOL_OUTPUT_CACHE", True)
    tool_cache_ttl = _env_int("TOOL_CACHE_TTL", 300)
    enable_smart_compression = _env_bool("ENABLE_SMART_COMPRESSION", True)
    priority_tools = os.getenv("PRIORITY_TOOLS", "read_file,search_files,run_command,list_directory").split(",")
    enable_incremental_compression = _env_bool("ENABLE_INCREMENTAL_COMPRESSION", True)

    # ============================================================================
    # 任务分解与规划
    # ============================================================================

    enable_task_decomposition = _env_bool("ENABLE_TASK_DECOMPOSITION", True)
    task_complexity_threshold = _env_int("TASK_COMPLEXITY_THRESHOLD", 5)
    max_subtasks = _env_int("MAX_SUBTASKS", 20)
    enable_task_dag = _env_bool("ENABLE_TASK_DAG", True)

    # ============================================================================
    # 多Agent协作
    # ============================================================================

    enable_multi_agent = _env_bool("ENABLE_MULTI_AGENT", True)
    max_concurrent_agents = _env_int("MAX_CONCURRENT_AGENTS", 5)
    agent_roles = os.getenv("AGENT_ROLES", "planner,coder,reviewer,tester,documenter").split(",")
    enable_agent_communication = _env_bool("ENABLE_AGENT_COMMUNICATION", True)

    # 子代理：默认继承父轮模型与权限；深度 1 表示子代理不能再启动子代理。
    subagents_enabled = _env_bool("SUBAGENTS_ENABLED", True)
    subagent_max_depth = _env_int("SUBAGENT_MAX_DEPTH", 1)
    # 同一父会话内并发子代理模型请求的上限；超出的请求在会话内排队。
    max_concurrent_subagent_model_requests = _env_int(
        "MAX_CONCURRENT_SUBAGENT_MODEL_REQUESTS", 2
    )
    subagent_auto_background = _env_nonneg_int("SUBAGENT_AUTO_BACKGROUND_SECONDS", 90)
    subagent_profiles_dir = os.getenv(
        "SUBAGENT_PROFILES_DIR", os.path.join(app_home, "agents")
    )
    subagent_store_dir = os.getenv(
        "SUBAGENT_STORE_DIR", os.path.join(memory_dir, "subagents")
    )

    # ============================================================================
    # 错误恢复与重试
    # ============================================================================

    enable_auto_recovery = _env_bool("ENABLE_AUTO_RECOVERY", True)
    max_recovery_attempts = _env_int("MAX_RECOVERY_ATTEMPTS", 3)
    enable_exponential_backoff = _env_bool("ENABLE_EXPONENTIAL_BACKOFF", True)
    base_retry_delay = _env_int("BASE_RETRY_DELAY", 1)
    max_retry_delay = _env_int("MAX_RETRY_DELAY", 30)

    # ============================================================================
    # 审批与交互
    # ============================================================================

    approval_enabled = _env_bool("APPROVAL_ENABLED", True)
    # 审批无限期等待用户决定或对话流关闭：超时被取消，不按拒绝处理。
    # 提问默认阻塞等待；timed 模式给前台等待设一个默认时长，超时后问题仍可回答。
    question_mode = os.getenv("QUESTION_MODE", "blocking").strip().lower()
    if question_mode not in {"blocking", "timed"}:
        question_mode = "blocking"
    question_timeout = _env_int("QUESTION_TIMEOUT", 120)
    enable_batch_approval = _env_bool("ENABLE_BATCH_APPROVAL", True)
    trusted_operations = os.getenv("TRUSTED_OPERATIONS", "read_file,list_directory,search_files").split(",")

    # 命令行默认终端；网页端以「设置 → 通用 → 终端偏好」为准。
    terminal_preference = os.getenv("TERMINAL_PREFERENCE", "powershell").strip().lower()
    if terminal_preference not in {"powershell", "cmd", "gitbash", "wsl"}:
        terminal_preference = "powershell"

    # ============================================================================
    # 性能监控
    # ============================================================================

    enable_performance_monitoring = _env_bool("ENABLE_PERFORMANCE_MONITORING", True)
    enable_adaptive_limits = _env_bool("ENABLE_ADAPTIVE_LIMITS", True)
    performance_sample_interval = _env_int("PERFORMANCE_SAMPLE_INTERVAL", 10)
    cpu_threshold = _env_int("CPU_THRESHOLD", 80)
    memory_threshold = _env_int("MEMORY_THRESHOLD", 85)

    # ============================================================================
    # 日志与调试
    # ============================================================================

    log_level = os.getenv("LOG_LEVEL", "INFO").upper()
    enable_verbose_logging = _env_bool("ENABLE_VERBOSE_LOGGING", False)
    enable_profiling = _env_bool("ENABLE_PROFILING", False)
    log_rotation_size = _env_int("LOG_ROTATION_SIZE", 100)
    log_backup_count = _env_int("LOG_BACKUP_COUNT", 5)


settings = Settings()
