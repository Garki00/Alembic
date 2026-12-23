# config/store.py
"""Persistent configuration of the web workspace: model list, tool switches and
parameters, and workspace selection.

Everything is stored in the project's ``data/`` directory (ignored by .gitignore):

- ``data/models.json``: model list plus the active model;
- ``data/tools.json``: per-tool enable state and parameters (such as the QWeather key);
- ``data/workspace.json``: the active workspace and recently used directories.

API keys stay local; responses only ever contain a mask.
"""

from __future__ import annotations

import json
import os
import threading
import uuid
from dataclasses import asdict, dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any, Iterable, Mapping

from config.settings import settings

# 工具清单与参数定义只有一份，在 tools/registry.py；这里只做持久化与对外输出。
from tools.registry import LEGACY_TOOL_GROUPS, TOOL_SPECS, ToolField, ToolSpec, capability_for

__all__ = [
    "AppPaths",
    "ModelConfig",
    "ModelStore",
    "PreferencesStore",
    "PromptStore",
    "ToolField",
    "ToolSpec",
    "ToolStore",
    "Workspace",
    "WorkspaceStore",
]

_PROJECT_ROOT = Path(__file__).resolve().parent.parent

# 工具配置结构版本：
# v2 起 run_command 默认开启（审批机制上线）；
# v3 起实时天气默认关闭（需要用户自己的和风天气凭据与 API Host）。
_TOOLS_SCHEMA_VERSION = 4

# 工作区配置结构版本：v2 起从「单个当前目录 + 最近使用」变成命名工作区列表
_WORKSPACE_SCHEMA_VERSION = 2


def _now() -> str:
    return datetime.now().isoformat(timespec="seconds")


def _resolve(path: str | Path) -> Path:
    target = Path(path).expanduser()
    if not target.is_absolute():
        target = _PROJECT_ROOT / target
    return target


class _JsonFile:
    """Minimal JSON file store: lazy loading, atomic writes, thread safety.

    Reloads when the file changes underneath us: each ``load`` compares the
    file's ``(mtime_ns, size)`` with the stamp taken when the cache was filled.
    Writes keep using a temporary file plus ``os.replace``, so a reader only
    ever sees a complete file.
    """

    def __init__(self, path: str | Path) -> None:
        self.path = _resolve(path)
        self._lock = threading.RLock()
        self._cached: dict[str, Any] | None = None
        # 缓存对应的 (mtime_ns, size)；None 表示磁盘上没有这个文件
        self._stamp: tuple[int, int] | None = None
        # 上一次写入失败：此时内存态比磁盘新，不能让磁盘内容覆盖它
        self._dirty = False

    def _disk_stamp(self) -> tuple[int, int] | None:
        try:
            info = self.path.stat()
        except OSError:
            return None
        return (info.st_mtime_ns, info.st_size)

    def load(self, default: dict[str, Any]) -> dict[str, Any]:
        with self._lock:
            # 迁移 Rust 网关期间会有两个进程读写同一批配置文件；以前“读过一次
            # 就永远用内存那份”会让 Python 看不到另一个进程刚写入的值，表现为
            # “设置保存了但不生效”。戳记变了就重读。
            stamp = self._disk_stamp()
            if self._cached is not None and (self._dirty or stamp == self._stamp):
                return json.loads(json.dumps(self._cached))
            if stamp is None:
                self._cached = json.loads(json.dumps(default))
                self._stamp = None
                return json.loads(json.dumps(default))
            try:
                raw = self.path.read_text(encoding="utf-8")
            except OSError:
                # 读失败通常是另一个进程正在替换文件（Windows 共享冲突）：不能把
                # 已经拿到的好配置换成默认值，否则供应商/偏好会在内存里静默清空。
                # 不推进戳记，下一次 load 会重试。
                if self._cached is None:
                    self._cached = json.loads(json.dumps(default))
                    self._stamp = None
                return json.loads(json.dumps(self._cached))
            try:
                data = json.loads(raw)
            except ValueError:
                # 内容确实是坏的（含非 UTF-8）：同样不能覆盖好缓存；推进戳记，
                # 避免每次 load 都去读同一份坏内容，等文件再变时重试。
                if self._cached is None:
                    self._cached = json.loads(json.dumps(default))
                self._stamp = stamp
                return json.loads(json.dumps(self._cached))
            if not isinstance(data, dict):
                if self._cached is None:
                    self._cached = json.loads(json.dumps(default))
                self._stamp = stamp
                return json.loads(json.dumps(self._cached))
            self._cached = data
            self._stamp = stamp
            return json.loads(json.dumps(data))

    def save(self, data: dict[str, Any]) -> None:
        with self._lock:
            self._cached = json.loads(json.dumps(data))
            try:
                self.path.parent.mkdir(parents=True, exist_ok=True)
                tmp = self.path.with_name(self.path.name + ".tmp")
                tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
                os.replace(tmp, self.path)
            except OSError:
                # 只读环境：保留内存态即可，不阻断请求。标记 dirty 是为了让
                # 下一次 load 仍然用这份内存态，而不是拿磁盘上的旧内容覆盖它。
                self._dirty = True
                return
            self._dirty = False
            self._stamp = self._disk_stamp()


# ---------------------------------------------------------------------------
# 模型
# ---------------------------------------------------------------------------
_THINKING_LEVELS = ("none", "low", "high", "max")
_DEFAULT_THINKING_LEVELS = ["low", "high", "max"]
_DEFAULT_CONTEXT_LENGTH = 128_000
_DEFAULT_MAX_OUTPUT_TOKENS = 8_192


def default_model_limits(provider: str, model: str) -> dict[str, Any]:
    """Known model limits and capabilities; unknown models get conservative, editable defaults.

    The upstream /models endpoint returns only IDs, not context windows or image support,
    so the public limits of the model family are used as defaults. Users can override them
    in the model settings.
    """
    text = f"{provider} {model}".lower()

    context = _DEFAULT_CONTEXT_LENGTH
    output = _DEFAULT_MAX_OUTPUT_TOKENS
    if "gpt-5" in text:
        context, output = 400_000, 128_000
    elif "gpt-4.1" in text:
        context, output = 1_048_576, 32_768
    elif "gpt-4o" in text or "gpt-4-turbo" in text:
        context, output = 128_000, 16_384
    elif any(token in text for token in ("o1", "o3", "o4")):
        context, output = 200_000, 100_000
    elif "claude" in text:
        context, output = 200_000, 64_000
    elif "gemini" in text:
        context, output = 1_048_576, 8_192
    elif "grok" in text:
        context, output = 256_000, 16_384
    elif "kimi" in text or "moonshot" in text:
        context, output = 256_000, 16_384
    elif "minimax" in text or "abab" in text:
        context, output = 1_000_000, 32_768
    elif "doubao" in text or text.startswith("ep-"):
        context, output = 256_000, 16_384
    elif "qwen" in text:
        context, output = 131_072, 8_192
    elif "deepseek" in text:
        context, output = 128_000, 8_192
    elif "glm" in text:
        context, output = 128_000, 4_096

    images = any(
        token in text
        for token in (
            "gpt-4o", "gpt-4.1", "gpt-5", "claude", "gemini", "grok",
            "vision", "qwen-vl", "qwen2.5-vl", "vl-", "omni", "llava",
        )
    )
    return {
        "context_length": context,
        "max_output_tokens": output,
        "supports_images": images,
        "supports_reasoning": True,
    }


def _thinking_level(value: Any) -> str:
    text = str(value or "none").strip().lower()
    return text if text in _THINKING_LEVELS else "none"


#: Wire protocols a provider entry can use. Empty means "provider default".
API_MODES = ("openai", "anthropic", "openai-responses")

#: Model roles: ``chat`` drives conversations, ``image`` backs image generation.
MODEL_KINDS = ("chat", "image")


def _model_kind(value: Any) -> str:
    """Normalize a stored model kind; unknown or missing values mean ``chat``."""
    text = str(value or "").strip().lower()
    return text if text in MODEL_KINDS else "chat"


def _api_mode(value: Any) -> str:
    """Normalize a stored API mode; unknown or missing values mean "default"."""
    text = str(value or "").strip().lower()
    return text if text in API_MODES else ""


def _sort_levels(values: Iterable[str]) -> list[str]:
    chosen: list[str] = []
    for value in values or ():
        level = _thinking_level(value)
        if level not in chosen:
            chosen.append(level)
    chosen.sort(key=_THINKING_LEVELS.index)
    return chosen


def _derive_thinking_levels(raw: Any, current: Any) -> tuple[list[str], str]:
    """Return (selectable level list, current level).

    When older data has no ``thinking_levels`` the default is low/high/max; if the stored
    current level is not in that set (for example ``none``), it is added so upgrading does
    not change model behavior.
    """
    current_level = _thinking_level(current)
    if isinstance(raw, list) and raw:
        levels = _sort_levels(raw)
        if not levels:
            levels = list(_DEFAULT_THINKING_LEVELS)
        if current_level not in levels:
            current_level = levels[-1]
        return levels, current_level
    levels = list(_DEFAULT_THINKING_LEVELS)
    if current_level not in levels:
        levels = _sort_levels([*levels, current_level])
    return levels, current_level


def _slugify(text: str, fallback: str) -> str:
    slug = "".join(ch if ch.isalnum() or ch in "-_" else "-" for ch in str(text).lower())
    return slug.strip("-")[:32] or fallback


def _unique_id(taken: Iterable[str], base: str) -> str:
    slug = _slugify(base, "item")
    seen = {str(item) for item in taken if item}
    candidate = slug
    index = 2
    while candidate in seen:
        candidate = f"{slug}-{index}"
        index += 1
    return candidate


@dataclass
class ProviderModel:
    """One model entry under a provider."""

    id: str
    model: str
    name: str = ""
    kind: str = "chat"
    thinking: str = "high"
    thinking_levels: list[str] = field(default_factory=lambda: list(_DEFAULT_THINKING_LEVELS))
    temperature: float = 0.0
    supports_reasoning: bool = True
    supports_images: bool = False
    context_length: int = 0
    max_output_tokens: int = 0

    def public(self, provider: str = "") -> dict[str, Any]:
        limits = default_model_limits(provider, self.model)
        return {
            "id": self.id,
            "model": self.model,
            "name": self.name,
            "kind": self.kind,
            "thinking": self.thinking,
            "thinking_levels": list(self.thinking_levels),
            "temperature": self.temperature,
            "supports_reasoning": self.supports_reasoning,
            "supports_images": self.supports_images,
            "context_length": self.context_length or limits["context_length"],
            "max_output_tokens": self.max_output_tokens or limits["max_output_tokens"],
        }


@dataclass
class ProviderConfig:
    """One model provider (a group of models sharing a Base URL / API key)."""

    id: str
    provider: str = "custom"
    name: str = ""
    base_url: str = ""
    api_key: str = ""
    #: Wire protocol for this provider: ``openai``, ``anthropic`` or "" for the
    #: provider's own default.
    api_mode: str = ""
    models: list[ProviderModel] = field(default_factory=list)
    updated_at: str = field(default_factory=_now)

    def public(self) -> dict[str, Any]:
        """Shape returned to the frontend: never includes the raw API key."""
        key = self.api_key or ""
        return {
            "id": self.id,
            "provider": self.provider,
            "name": self.name,
            "base_url": self.base_url,
            "api_mode": self.api_mode,
            "api_key_set": bool(key),
            "api_key_hint": _mask(key),
            "models": [item.public(self.provider) for item in self.models],
            "updated_at": self.updated_at,
        }


@dataclass
class ModelConfig:
    """Runtime view of the active model (provider configuration plus the selected model)."""

    id: str
    name: str
    provider: str = "custom"
    provider_id: str = ""
    provider_name: str = ""
    model: str = ""
    base_url: str = ""
    api_key: str = ""
    api_mode: str = ""
    kind: str = "chat"
    temperature: float = 0.0
    thinking: str = "high"
    thinking_levels: list[str] = field(default_factory=lambda: list(_DEFAULT_THINKING_LEVELS))
    supports_reasoning: bool = True
    supports_images: bool = False
    context_length: int = 0
    max_output_tokens: int = 0
    updated_at: str = field(default_factory=_now)

    def public(self) -> dict[str, Any]:
        """Shape returned to the frontend: never includes the raw API key."""
        data = asdict(self)
        key = data.pop("api_key", "") or ""
        data["api_key_set"] = bool(key)
        data["api_key_hint"] = _mask(key)
        return data


class ModelStore:
    """Provider list, the model list of each provider, and the active model."""

    SCHEMA_VERSION = 2
    DEFAULT_PROVIDER_ID = "prov-deepseek"
    DEFAULT_MODEL_ID = "deepseek-default"

    def __init__(self, path: str | Path | None = None) -> None:
        self.file = _JsonFile(path or settings.models_file)

    # ---- 读取 ----
    def _load(self) -> dict[str, Any]:
        data = self.file.load(self._seed())
        if "providers" not in data:
            data = self._migrate(data)
            self.file.save(data)
        return data

    def providers(self) -> list[ProviderConfig]:
        data = self._load()
        return [
            self._parse_provider(item)
            for item in data.get("providers", [])
            if isinstance(item, dict) and item.get("id")
        ]

    def get_provider(self, provider_id: str) -> ProviderConfig | None:
        for provider in self.providers():
            if provider.id == provider_id:
                return provider
        return None

    @property
    def active_provider_id(self) -> str:
        data = self._load()
        providers = data.get("providers", [])

        def has_chat(item: dict[str, Any]) -> bool:
            return any(
                _model_kind(model.get("kind")) == "chat"
                for model in item.get("models", [])
                if isinstance(model, dict)
            )

        active = data.get("active_provider_id")
        selected = next((item for item in providers if item.get("id") == active), None)
        # A provider that only holds image models cannot own the chat selection.
        if selected is not None and has_chat(selected):
            return str(active)
        chat_provider = next((item for item in providers if has_chat(item)), None)
        if chat_provider is not None:
            return str(chat_provider["id"])
        return str(active or (providers[0]["id"] if providers else ""))

    @property
    def active_model_id(self) -> str:
        data = self._load()
        provider_id = self.active_provider_id
        provider = next(
            (item for item in data.get("providers", []) if item.get("id") == provider_id),
            None,
        )
        models = (provider or {}).get("models", [])
        active = data.get("active_model_id")
        selected = next((item for item in models if item.get("id") == active), None)
        # Image models cannot run a conversation, so activation always resolves to a chat model.
        if selected is not None and _model_kind(selected.get("kind")) == "chat":
            return str(active)
        chat = next(
            (item for item in models if _model_kind(item.get("kind")) == "chat"),
            None,
        )
        if chat is not None:
            return str(chat["id"])
        return str(models[0]["id"]) if models else ""

    def active(self) -> ModelConfig | None:
        return self.get_chat_model(self.active_provider_id, self.active_model_id)

    def get_chat_model(self, provider_id: str, model_id: str) -> ModelConfig | None:
        """Resolve an explicit chat model without changing the active model."""
        if not provider_id or not model_id:
            return None
        provider = self.get_provider(provider_id)
        if provider is None:
            return None
        model = next((item for item in provider.models if item.id == model_id and item.kind == "chat"), None)
        if model is None:
            return None
        return self._model_config(provider, model)

    def active_image(self) -> "ModelConfig | None":
        """Return the image model used by ``generate_image``.

        Preference order: an image model under the active provider, then the
        first image model in any provider. ``None`` means image generation is
        not configured.
        """
        providers = self.providers()
        active_id = self.active_provider_id
        ordered = sorted(providers, key=lambda item: item.id != active_id)
        for provider in ordered:
            model = next((item for item in provider.models if item.kind == "image"), None)
            if model is not None:
                return self._model_config(provider, model)
        return None

    def _model_config(self, provider: ProviderConfig, model: ProviderModel) -> ModelConfig:
        limits = default_model_limits(provider.provider, model.model)
        return ModelConfig(
            id=model.id,
            name=model.name or model.model,
            provider=provider.provider,
            provider_id=provider.id,
            provider_name=provider.name,
            model=model.model,
            base_url=provider.base_url,
            api_key=provider.api_key,
            api_mode=provider.api_mode,
            kind=model.kind,
            temperature=model.temperature,
            thinking=model.thinking,
            thinking_levels=list(model.thinking_levels),
            supports_reasoning=model.supports_reasoning,
            supports_images=model.supports_images,
            context_length=model.context_length or limits["context_length"],
            max_output_tokens=model.max_output_tokens or limits["max_output_tokens"],
            updated_at=provider.updated_at,
        )

    def needs_setup(self) -> bool:
        """Whether no usable provider exists yet (key + Base URL + at least one chat model)."""
        for provider in self.providers():
            if (
                provider.api_key.strip()
                and provider.base_url.strip()
                and any(model.kind == "chat" for model in provider.models)
            ):
                return False
        return True

    # ---- 写入 ----
    def upsert_provider(self, payload: dict[str, Any]) -> ProviderConfig:
        data = self._load()
        providers: list[dict[str, Any]] = list(data.get("providers", []))
        provider_id = str(payload.get("id") or "").strip()
        existing: dict[str, Any] | None = None
        if provider_id:
            existing = next((item for item in providers if item.get("id") == provider_id), None)
        if existing is None:
            provider_id = provider_id or _unique_id(
                (item.get("id") for item in providers),
                f"prov-{payload.get('provider') or 'custom'}",
            )
            existing = {"id": provider_id, "api_key": ""}
            providers.append(existing)

        api_key = str(payload.get("api_key") or "").strip()
        if not api_key:  # 留空表示沿用旧 Key
            api_key = str(existing.get("api_key") or "")

        raw_models = payload.get("models")
        if raw_models is None:
            models = list(existing.get("models", []))
        else:
            models = self._normalize_models(
                raw_models,
                existing.get("models", []),
                str(payload.get("provider") or existing.get("provider") or "custom"),
            )

        existing.update(
            {
                "id": provider_id,
                "provider": str(payload.get("provider") or existing.get("provider") or "custom").strip(),
                "name": str(payload.get("name") or "").strip(),
                "base_url": str(payload.get("base_url") or "").strip(),
                "api_mode": _api_mode(payload.get("api_mode", existing.get("api_mode"))),
                "api_key": api_key,
                "models": models,
                "updated_at": _now(),
            }
        )
        data["providers"] = providers
        self._ensure_active(data)
        self.file.save(data)
        return self._parse_provider(existing)

    def delete_provider(self, provider_id: str) -> bool:
        data = self._load()
        providers = [item for item in data.get("providers", []) if item.get("id") != provider_id]
        if len(providers) == len(data.get("providers", [])):
            return False
        data["providers"] = providers
        if data.get("active_provider_id") == provider_id:
            data["active_provider_id"] = ""
            data["active_model_id"] = ""
        self._ensure_active(data)
        self.file.save(data)
        return True

    def set_active(self, provider_id: str, model_id: str = "") -> bool:
        data = self._load()
        provider = next(
            (item for item in data.get("providers", []) if item.get("id") == provider_id),
            None,
        )
        if provider is None:
            return False
        models = provider.get("models", [])
        if model_id and not any(item.get("id") == model_id for item in models):
            return False
        if not model_id:
            model_id = str(models[0]["id"]) if models else ""
        if not model_id:
            return False
        data["active_provider_id"] = provider_id
        data["active_model_id"] = model_id
        self.file.save(data)
        return True

    def set_thinking(self, provider_id: str, model_id: str, thinking: str) -> bool:
        """Update only the current thinking level of one model (must be one of its selectable levels)."""
        data = self._load()
        provider = next(
            (item for item in data.get("providers", []) if item.get("id") == provider_id),
            None,
        )
        if provider is None:
            return False
        model = next(
            (item for item in provider.get("models", []) if item.get("id") == model_id),
            None,
        )
        if model is None:
            return False
        levels, _current = _derive_thinking_levels(
            model.get("thinking_levels"), model.get("thinking")
        )
        level = _thinking_level(thinking)
        if level not in levels:
            return False
        model["thinking_levels"] = levels
        model["thinking"] = level
        self.file.save(data)
        return True

    def config_exists(self) -> bool:
        """Whether a provider configuration file already exists (False on a first launch).

        ``ensure_saved`` creates the file on the first bootstrap, so this must be read
        before that call to tell a genuine first launch from a later one.
        """
        return self.file.path.exists()

    def ensure_saved(self) -> None:
        """Write the default configuration on first run so users can edit or back it up directly."""
        if not self.file.path.exists():
            self.file.save(self._seed())
            return
        self._load()

    # ---- 内部 ----
    def _seed(self) -> dict[str, Any]:
        """Empty configuration for first run; an entry is created only when a key and model name are set explicitly."""
        key = os.getenv("DEEPSEEK_API_KEY", "").strip()
        model_name = os.getenv("MODEL_NAME", "").strip()
        if not (key and model_name):
            return {
                "version": self.SCHEMA_VERSION,
                "providers": [],
                "active_provider_id": "",
                "active_model_id": "",
            }
        base_url = os.getenv("DEEPSEEK_BASE_URL", "https://api.deepseek.com").strip()
        return {
            "version": self.SCHEMA_VERSION,
            "providers": [
                {
                    "id": self.DEFAULT_PROVIDER_ID,
                    "provider": "deepseek",
                    "name": "",
                    "base_url": base_url,
                    "api_key": key,
                    "models": [
                        {
                            "id": self.DEFAULT_MODEL_ID,
                            "model": model_name,
                            "name": "",
                            "thinking": "high",
                            "thinking_levels": list(_DEFAULT_THINKING_LEVELS),
                            "temperature": 0,
                        }
                    ],
                    "updated_at": _now(),
                }
            ],
            "active_provider_id": self.DEFAULT_PROVIDER_ID,
            "active_model_id": self.DEFAULT_MODEL_ID,
        }

    def _migrate(self, data: dict[str, Any]) -> dict[str, Any]:
        """Migrate the old flat model list into providers with model lists."""
        legacy = data.get("models") or []
        groups: dict[tuple[str, str, str], list[dict[str, Any]]] = {}
        for item in legacy:
            if not isinstance(item, dict):
                continue
            provider = str(item.get("provider") or "custom").strip()
            base_url = str(item.get("base_url") or "").strip()
            api_key = str(item.get("api_key") or "")
            groups.setdefault((provider, base_url, api_key), []).append(item)

        providers: list[dict[str, Any]] = []
        active_legacy = str(data.get("active_id") or "")
        active_provider_id = ""
        active_model_id = ""
        for index, ((provider, base_url, api_key), items) in enumerate(groups.items(), 1):
            provider_id = f"prov-{index}-{_slugify(provider, 'provider')}"
            models: list[dict[str, Any]] = []
            seen_models: set[str] = set()
            for item in items:
                model = str(item.get("model") or "").strip()
                if not model or model in seen_models:
                    continue
                seen_models.add(model)
                model_id = str(item.get("id") or "").strip() or _unique_id(
                    (row["id"] for row in models), model
                )
                models.append(
                    {
                        "id": model_id,
                        "model": model,
                        "name": str(item.get("name") or "").strip(),
                        "thinking": "none",
                        "temperature": float(item.get("temperature") or 0),
                    }
                )
            if not models:
                continue
            providers.append(
                {
                    "id": provider_id,
                    "provider": provider,
                    "name": "",
                    "base_url": base_url,
                    "api_key": api_key,
                    "models": models,
                    "updated_at": str(items[0].get("updated_at") or _now()),
                }
            )
            if active_legacy and any(row["id"] == active_legacy for row in models):
                active_provider_id = provider_id
                active_model_id = active_legacy

        if not active_provider_id and providers:
            active_provider_id = str(providers[0]["id"])
            active_model_id = str(providers[0]["models"][0]["id"])
        return {
            "version": self.SCHEMA_VERSION,
            "providers": providers,
            "active_provider_id": active_provider_id,
            "active_model_id": active_model_id,
        }

    def _normalize_models(
        self,
        raw_models: Any,
        existing_models: Any,
        provider: str = "",
    ) -> list[dict[str, Any]]:
        existing = {
            str(item.get("id")): item
            for item in (existing_models or [])
            if isinstance(item, dict) and item.get("id")
        }
        result: list[dict[str, Any]] = []
        seen_models: set[str] = set()
        for item in raw_models or []:
            if not isinstance(item, dict):
                continue
            model = str(item.get("model") or "").strip()
            if not model or model in seen_models:
                continue
            seen_models.add(model)
            model_id = str(item.get("id") or "").strip()
            if not model_id or any(row.get("id") == model_id for row in result):
                model_id = _unique_id((row.get("id", "") for row in result), model)
            previous = existing.get(model_id, {})
            raw_levels = item.get("thinking_levels")
            if raw_levels is None:
                raw_levels = previous.get("thinking_levels")
            current = item.get("thinking", previous.get("thinking", "max"))
            levels, current = _derive_thinking_levels(raw_levels, current)
            limits = default_model_limits(provider, model)

            def _bool_value(key: str, fallback: bool) -> bool:
                value = item.get(key, previous.get(key, fallback))
                if value is None:
                    value = previous.get(key, fallback)
                return bool(value)

            def _int_value(key: str, fallback: int) -> int:
                try:
                    value = int(item.get(key, previous.get(key, fallback)) or fallback)
                except (TypeError, ValueError):
                    value = fallback
                return max(0, value)

            result.append(
                {
                    "id": model_id,
                    "model": model,
                    "name": str(item.get("name") or previous.get("name") or "").strip(),
                    "kind": _model_kind(item.get("kind", previous.get("kind"))),
                    "thinking": current,
                    "thinking_levels": levels,
                    "temperature": float(
                        item.get("temperature", previous.get("temperature", 0)) or 0
                    ),
                    "supports_reasoning": _bool_value(
                        "supports_reasoning", limits["supports_reasoning"]
                    ),
                    "supports_images": _bool_value(
                        "supports_images", limits["supports_images"]
                    ),
                    "context_length": _int_value(
                        "context_length", limits["context_length"]
                    ),
                    "max_output_tokens": _int_value(
                        "max_output_tokens", limits["max_output_tokens"]
                    ),
                }
            )
        return result

    def _ensure_active(self, data: dict[str, Any]) -> None:
        providers = data.get("providers", [])
        provider = next(
            (item for item in providers if item.get("id") == data.get("active_provider_id")),
            None,
        )
        if provider is None or not provider.get("models"):
            provider = next(
                (
                    item
                    for item in providers
                    if any(
                        _model_kind(model.get("kind")) == "chat"
                        for model in item.get("models", [])
                    )
                ),
                None,
            ) or next((item for item in providers if item.get("models")), None)
            data["active_provider_id"] = provider["id"] if provider else ""
        if provider is None:
            data["active_model_id"] = ""
            return
        models = provider.get("models", [])
        chat_models = [item for item in models if _model_kind(item.get("kind")) == "chat"]
        if not any(item.get("id") == data.get("active_model_id") for item in chat_models):
            data["active_model_id"] = (chat_models or models)[0]["id"]

    @staticmethod
    def _parse_provider(item: dict[str, Any]) -> ProviderConfig:
        models: list[ProviderModel] = []
        for row in item.get("models", []):
            if not isinstance(row, dict):
                continue
            model = str(row.get("model") or "").strip()
            if not model:
                continue
            levels, current = _derive_thinking_levels(
                row.get("thinking_levels"), row.get("thinking")
            )
            limits = default_model_limits(
                str(item.get("provider") or "custom"), model
            )
            models.append(
                ProviderModel(
                    id=str(row.get("id") or model),
                    model=model,
                    name=str(row.get("name") or ""),
                    kind=_model_kind(row.get("kind")),
                    thinking=current,
                    thinking_levels=levels,
                    temperature=float(row.get("temperature") or 0),
                    supports_reasoning=bool(
                        row.get("supports_reasoning", limits["supports_reasoning"])
                    ),
                    supports_images=bool(
                        row.get("supports_images", limits["supports_images"])
                    ),
                    context_length=int(
                        row.get("context_length") or limits["context_length"]
                    ),
                    max_output_tokens=int(
                        row.get("max_output_tokens") or limits["max_output_tokens"]
                    ),
                )
            )
        return ProviderConfig(
            id=str(item.get("id", "")),
            provider=str(item.get("provider") or "custom"),
            name=str(item.get("name") or ""),
            base_url=str(item.get("base_url") or ""),
            api_key=str(item.get("api_key") or ""),
            api_mode=_api_mode(item.get("api_mode")),
            models=models,
            updated_at=str(item.get("updated_at") or ""),
        )


# ---------------------------------------------------------------------------
# 工具
# ---------------------------------------------------------------------------
# ToolField / ToolSpec / TOOL_SPECS 定义在 tools/registry.py（文件顶部导入），
# 与 Agent 实际可用的工具保持同一事实来源。


def _mask(value: str) -> str:
    """Turn a secret into a displayable mask, keeping only the last 4 characters."""
    if not value:
        return ""
    return f"••••{value[-4:]}" if len(value) >= 4 else "••••"


def _mask_multiline(value: str) -> str:
    """Multi-line secrets (such as PEM) are not partially shown; only their length is reported."""
    return f"{len(value)} 字符" if value else ""


class ToolStore:
    """Tool enable states and parameters."""

    def __init__(self, path: str | Path | None = None) -> None:
        self.file = _JsonFile(path or settings.tools_file)

    def _load(self) -> dict[str, Any]:
        """Migrate before exposing state, including callers that skip bootstrap."""
        self.ensure_saved()
        return self.file.load(self._seed())

    def state(self) -> dict[str, dict[str, Any]]:
        data = self._load()
        state: dict[str, dict[str, Any]] = {}
        for name, spec in tuple(TOOL_SPECS.items()):
            entry = data.get("tools", {}).get(name, {})
            stored = entry.get("config", {}) or {}
            config = {}
            for f in spec.fields:
                value = stored.get(f.key)
                config[f.key] = str(f.default if value is None else value)
            state[name] = {
                "enabled": bool(entry.get("enabled", spec.default_enabled)),
                "config": config,
            }
        return state

    def update(
        self,
        name: str,
        *,
        enabled: bool | None = None,
        config: dict[str, Any] | None = None,
        clear: list[str] | None = None,
    ) -> bool:
        if name in LEGACY_TOOL_GROUPS:
            return all(self.update(member, enabled=enabled, config=config, clear=clear)
                       for member in LEGACY_TOOL_GROUPS[name])
        spec = TOOL_SPECS.get(name)
        if spec is None:
            return False
        data = self._load()
        tools = data.setdefault("tools", {})
        entry = tools.setdefault(name, {"enabled": spec.default_enabled, "config": {}})
        current = entry.setdefault("config", {})
        if enabled is not None:
            entry["enabled"] = bool(enabled)

        valid_keys = {field.key for field in spec.fields}
        # 显式清除（留空表示“保持原值”，所以清空必须有单独入口）
        for key in clear or []:
            if key in valid_keys:
                current[key] = ""

        if config:
            for field in spec.fields:
                if field.key not in config or config[field.key] is None:
                    continue
                value = str(config[field.key])
                # 密钥：留空或回传掩码都表示“不修改”，避免把真实密钥覆盖成 ••••
                if field.secret and (not value.strip() or value.startswith("••••")):
                    continue
                current[field.key] = field.normalize(value)
        self.file.save(data)
        return True

    def enabled_tools(self) -> set[str]:
        return {name for name, entry in self.state().items() if entry["enabled"]}

    def configs(self) -> dict[str, dict[str, str]]:
        """Parameter table of the enabled entries (secrets included), injected per entry when the agent is built.

        Parameters are scoped to the agent assembled for this turn instead of being written
        into ``os.environ``, where concurrent sessions with different credentials would
        overwrite each other and any code in the process could read them.
        """
        return {
            name: dict(entry["config"])
            for name, entry in self.state().items()
            if entry["enabled"]
        }

    def public(self) -> list[dict[str, Any]]:
        state = self.state()
        result: list[dict[str, Any]] = []
        for spec in tuple(TOOL_SPECS.values()):
            entry = state.get(spec.name)
            if entry is None:
                continue
            config = entry["config"]
            fields = []
            for f in spec.fields:
                raw = config.get(f.key, "")
                item = f.public()
                item.update(
                    {
                        # 密钥永不回显：前端留空即表示保持原值
                        "value": "" if f.secret else raw,
                        "value_set": bool(raw),
                        "hint": (_mask_multiline(raw) if f.multiline else _mask(raw)) if f.secret else "",
                    }
                )
                fields.append(item)
            result.append(
                {
                    "name": spec.name,
                    "label": spec.label,
                    "description": spec.description,
                    "risk": spec.risk,
                    "capability": capability_for(spec.name),
                    "tool_names": list(spec.tool_names),
                    "source": spec.source,
                    "source_id": spec.source_id,
                    "default_enabled": spec.default_enabled,
                    "experimental": spec.experimental,
                    "enabled": entry["enabled"],
                    "fields": fields,
                }
            )
        return result

    def ensure_saved(self) -> None:
        """Write the defaults to disk; for an existing file, add new entries and run one-time migrations."""
        if not self.file.path.exists():
            self.file.save(self._seed())
            return

        data = self.file.load(self._seed())
        tools = data.setdefault("tools", {})
        changed = False
        # Expand old groups before seeding missing entries. Explicit member values win.
        for group, members in LEGACY_TOOL_GROUPS.items():
            legacy = tools.pop(group, None)
            if legacy is None:
                continue
            changed = True
            for member in members:
                inherited = {**legacy, "config": dict(legacy.get("config") or {})}
                if member in tools:
                    explicit = tools[member]
                    inherited.update(explicit)
                    inherited["config"] = {
                        **dict(legacy.get("config") or {}),
                        **dict(explicit.get("config") or {}),
                    }
                tools[member] = inherited
        for name, spec in tuple(TOOL_SPECS.items()):
            if name in tools:
                continue
            tools[name] = {
                "enabled": spec.default_enabled,
                "config": {f.key: os.getenv(f.key, f.default) for f in spec.fields},
            }
            changed = True

        # v1 → v2：审批上线后 run_command 默认打开。v1 里它从未被真正启用过，
        # 旧的 enabled=false 只是当时的默认值，不是用户的选择，因此直接迁移。
        # v2 → v3：实时天气改为默认关闭（需要用户自己的凭据与 API Host）。
        try:
            version = int(data.get("version", 1))
        except (TypeError, ValueError):
            version = _TOOLS_SCHEMA_VERSION
        if version < 2:
            tools.setdefault("run_command", {"config": {}})["enabled"] = True
        if version < 3:
            tools.setdefault("get_weather", {"config": {}})["enabled"] = False
        if version < _TOOLS_SCHEMA_VERSION:
            data["version"] = _TOOLS_SCHEMA_VERSION
            changed = True

        if changed:
            self.file.save(data)

    def _seed(self) -> dict[str, Any]:
        tools = {}
        for name, spec in tuple(TOOL_SPECS.items()):
            tools[name] = {
                "enabled": spec.default_enabled,
                "config": {f.key: os.getenv(f.key, f.default) for f in spec.fields},
            }
        return {"version": _TOOLS_SCHEMA_VERSION, "tools": tools}


# ---------------------------------------------------------------------------
# 工作区
# ---------------------------------------------------------------------------
@dataclass
class Workspace:
    """A named workspace; sessions are grouped under it in the sidebar."""

    id: str
    name: str
    path: str
    created_at: str = field(default_factory=_now)

    def public(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "name": self.name,
            "path": self.path,
            "created_at": self.created_at,
        }


class WorkspaceStore:
    """Named workspace list (data/workspace.json).

    The legacy format was ``{"current": ..., "recent": [...]}``; it is migrated on first
    read to ``{"version": 2, "active_id": ..., "workspaces": [...]}``.
    """

    MAX_NAME = 40

    def __init__(self, path: str | Path | None = None, default: str | Path | None = None) -> None:
        self.file = _JsonFile(path or settings.workspace_file)
        self.default_path = str(_resolve(default or _PROJECT_ROOT))

    # ---- 读取 ----
    def list(self) -> list[Workspace]:
        data = self._load()
        return [
            Workspace(
                id=str(item.get("id", "")),
                name=str(item.get("name") or item.get("path") or ""),
                path=str(item.get("path", "")),
                created_at=str(item.get("created_at", "")),
            )
            for item in data.get("workspaces", [])
            if item.get("id") and item.get("path")
        ]

    def get(self, workspace_id: str) -> Workspace | None:
        for workspace in self.list():
            if workspace.id == workspace_id:
                return workspace
        return None

    @property
    def active_id(self) -> str:
        data = self._load()
        active = str(data.get("active_id") or "")
        workspaces = data.get("workspaces", [])
        if active and any(item.get("id") == active for item in workspaces):
            return active
        return str(workspaces[0]["id"]) if workspaces else ""

    def active(self) -> Workspace | None:
        return self.get(self.active_id)

    def state(self) -> dict[str, Any]:
        return {
            "workspaces": [workspace.public() for workspace in self.list()],
            "active_id": self.active_id,
        }

    # ---- 写入 ----
    def set_active(self, workspace_id: str) -> bool:
        data = self._load()
        if not any(item.get("id") == workspace_id for item in data.get("workspaces", [])):
            return False
        data["active_id"] = workspace_id
        self.file.save(data)
        return True

    def add(self, path: str, name: str = "", workspace_id: str = "") -> Workspace:
        """Add a workspace.

        ``workspace_id`` lets a caller adopt a specific id. Recovery uses it to
        re-create a workspace that a session still points at, so the conversation
        becomes visible again instead of dangling on an unknown workspace.
        """
        target = _resolve(path)
        if not target.is_dir():
            raise ValueError(f"目录不存在：{target}")

        data = self._load()
        if any(item.get("path") == str(target) for item in data.get("workspaces", [])):
            raise ValueError("该目录已经添加过了")
        taken = {str(item.get("id") or "") for item in data.get("workspaces", [])}
        adopted = (workspace_id or "").strip()
        if adopted and adopted in taken:
            raise ValueError("该工作区 ID 已存在")
        workspace = Workspace(
            id=adopted or f"ws-{uuid.uuid4().hex[:8]}",
            name=self._clean_name(name) or target.name or str(target),
            path=str(target),
        )
        data.setdefault("workspaces", []).append(workspace.public())
        data["active_id"] = workspace.id
        self.file.save(data)
        return workspace

    def rename(self, workspace_id: str, name: str) -> bool:
        clean = self._clean_name(name)
        if not clean:
            return False
        data = self._load()
        for item in data.get("workspaces", []):
            if item.get("id") == workspace_id:
                item["name"] = clean
                self.file.save(data)
                return True
        return False

    def remove(self, workspace_id: str) -> bool:
        data = self._load()
        remaining = [item for item in data.get("workspaces", []) if item.get("id") != workspace_id]
        if len(remaining) == len(data.get("workspaces", [])):
            return False
        data["workspaces"] = remaining
        if data.get("active_id") == workspace_id:
            data["active_id"] = remaining[0]["id"] if remaining else ""
        self.file.save(data)
        return True

    def ensure_saved(self) -> None:
        """Write the default workspace on first run so it can be edited or backed up directly."""
        if not self.file.path.exists():
            self.file.save(self._seed())

    def browse(self, path: str | None = None) -> dict[str, Any]:
        """List subdirectories; no path means the drive roots on Windows."""
        if not path:
            drives = self._drives()
            if drives:
                return {"path": "", "parent": None, "dirs": drives}
        target = _resolve(path) if path else self._default_dir()
        if not target.is_dir():
            raise ValueError(f"目录不存在：{target}")
        dirs: list[dict[str, str]] = []
        try:
            for child in sorted(target.iterdir(), key=lambda p: p.name.lower()):
                if not child.is_dir() or child.name.startswith("."):
                    continue
                if child.name in {"__pycache__", "node_modules", ".venv"}:
                    continue
                dirs.append({"name": child.name, "path": str(child)})
        except OSError as exc:
            raise ValueError(f"无法读取目录：{exc}") from exc
        parent = target.parent if target.parent != target else None
        return {
            "path": str(target),
            "parent": str(parent) if parent else None,
            "dirs": dirs,
        }

    # ---- 内部 ----
    def _drives(self) -> list[dict[str, str]]:
        drives: list[dict[str, str]] = []
        for letter in "CDEFGHIJKLMNOPQRSTUVWXYZ":
            root = Path(f"{letter}:\\")
            try:
                if root.is_dir():
                    drives.append({"name": f"{letter}:", "path": str(root)})
            except OSError:
                continue
        return drives

    def _default_dir(self) -> Path:
        active = self.active()
        return Path(active.path) if active else Path(self.default_path)

    def _clean_name(self, name: str) -> str:
        return " ".join(str(name or "").split())[: self.MAX_NAME]

    def _load(self) -> dict[str, Any]:
        data = self.file.load(self._seed())
        if isinstance(data.get("workspaces"), list):
            return data
        return self._migrate(data)

    def _migrate(self, data: dict[str, Any]) -> dict[str, Any]:
        """Migrate the old 'current directory + recent' format into a named workspace list."""
        paths: list[str] = []
        current = str(data.get("current") or "")
        if current:
            paths.append(current)
        for item in data.get("recent") or []:
            if item and str(item) not in paths:
                paths.append(str(item))

        workspaces: list[dict[str, Any]] = []
        for raw in paths:
            resolved = _resolve(raw)
            if not resolved.is_dir():
                continue
            workspace = Workspace(
                id=f"ws-{uuid.uuid4().hex[:8]}",
                name=resolved.name or str(resolved),
                path=str(resolved),
            )
            workspaces.append(workspace.public())

        if not workspaces:
            seeded = self._seed()
            self.file.save(seeded)
            return seeded

        active = next(
            (item["id"] for item in workspaces if item["path"] == current),
            workspaces[0]["id"],
        )
        migrated = {
            "version": _WORKSPACE_SCHEMA_VERSION,
            "active_id": active,
            "workspaces": workspaces,
        }
        self.file.save(migrated)
        return migrated

    def _seed(self) -> dict[str, Any]:
        """A fresh install adds no workspace; the user picks a directory in the UI first."""
        return {
            "version": _WORKSPACE_SCHEMA_VERSION,
            "active_id": "",
            "workspaces": [],
        }


# ---------------------------------------------------------------------------
# 界面偏好（通用设置）
# ---------------------------------------------------------------------------
TRANSCRIPT_VIEW_MODES = ("compact", "standard", "detailed", "verbose")
COLLAPSE_TIMINGS = ("completion", "next_input")
#: Permission modes ordered from strictest to loosest; the UI and the approval layer share this list.
PERMISSION_MODES = ("plan", "build", "edit", "yolo")
LEGACY_PERMISSION_MODES = {
    "read_only": "plan",
    "approval_all": "build",
    "workspace_write": "build",
    "full_access": "yolo",
}
TERMINAL_CHOICES = ("powershell", "cmd", "gitbash", "wsl")
LINK_TARGETS = ("sidebar", "browser")
THEME_MODES = ("light", "dark", "system")
DEFAULT_TRANSCRIPT_VIEW = "standard"
DEFAULT_COLLAPSE_TIMING = "completion"
DEFAULT_PERMISSION_MODE = "build"
DEFAULT_TERMINAL = "powershell"
DEFAULT_LINK_TARGET = "sidebar"
DEFAULT_THEME = "light"
PREFERENCES_VERSION = 3
#: Built-in subagent types whose default model can be chosen in Settings.
SUBAGENT_MODEL_KEYS = ("general-purpose", "Explore")


def normalize_subagent_models(value: Any) -> dict[str, str]:
    """Keep only known built-in agent types with a non-empty model value."""
    if not isinstance(value, Mapping):
        return {}
    result: dict[str, str] = {}
    for key in SUBAGENT_MODEL_KEYS:
        raw = value.get(key)
        if isinstance(raw, str) and raw.strip():
            result[key] = raw.strip()[:200]
    return result


#: Upper bound for the user-provided system prompt body.
MAX_CUSTOM_SYSTEM_PROMPT_CHARS = 20_000


def normalize_custom_system_prompt(value: Any) -> str:
    """Keep a user-provided identity body verbatim, bounded and NUL-free."""
    if not isinstance(value, str):
        return ""
    return value.replace("\x00", "")[:MAX_CUSTOM_SYSTEM_PROMPT_CHARS]


def _normalize_preferences(data: Mapping[str, Any]) -> dict[str, Any]:
    mode = str(data.get("transcript_view") or DEFAULT_TRANSCRIPT_VIEW).strip().lower()
    if mode not in TRANSCRIPT_VIEW_MODES:
        mode = DEFAULT_TRANSCRIPT_VIEW
    timing = str(data.get("collapse_timing") or DEFAULT_COLLAPSE_TIMING).strip().lower()
    if timing not in COLLAPSE_TIMINGS:
        timing = DEFAULT_COLLAPSE_TIMING
    permission = str(data.get("permission_mode") or DEFAULT_PERMISSION_MODE).strip().lower()
    # 版本迁移：v1 的 read_only 实际语义是「所有工具都要审批」（v2 改名为 approval_all，
    # v3 并入 build）；v2 的四档在 v3 里按语义映射到 plan / build / edit / yolo。
    try:
        version = int(data.get("version", 1))
    except (TypeError, ValueError):
        version = 1
    if version < 2 and permission == "read_only":
        permission = "build"
    permission = LEGACY_PERMISSION_MODES.get(permission, permission)
    if permission not in PERMISSION_MODES:
        permission = DEFAULT_PERMISSION_MODE
    terminal = str(data.get("terminal") or DEFAULT_TERMINAL).strip().lower()
    if terminal not in TERMINAL_CHOICES:
        terminal = DEFAULT_TERMINAL
    link_target = str(data.get("link_target") or DEFAULT_LINK_TARGET).strip().lower()
    if link_target not in LINK_TARGETS:
        link_target = DEFAULT_LINK_TARGET
    developer = data.get("developer_tools", False)
    if isinstance(developer, str):
        developer = developer.strip().lower() in {"1", "true", "on", "yes"}
    theme = str(data.get("theme") or DEFAULT_THEME).strip().lower()
    if theme not in THEME_MODES:
        theme = DEFAULT_THEME
    keep_first = data.get("compact_keep_first_turn", False)
    if isinstance(keep_first, str):
        keep_first = keep_first.strip().lower() in {"1", "true", "on", "yes"}
    return {
        "theme": theme,
        "transcript_view": mode,
        "collapse_timing": timing,
        "permission_mode": permission,
        "terminal": terminal,
        "link_target": link_target,
        "developer_tools": bool(developer),
        "compact_keep_first_turn": bool(keep_first),
        "subagent_models": normalize_subagent_models(data.get("subagent_models")),
        "custom_system_prompt": normalize_custom_system_prompt(data.get("custom_system_prompt")),
    }


class PreferencesStore:
    """Persistence for general preferences: work steps, permissions, terminal preference, and link opening.

    These are machine-local preferences that do not affect model requests; they live in the
    user data directory so they survive browser changes and reloads.
    """

    def __init__(self, path: str | Path | None = None) -> None:
        self.file = _JsonFile(path or settings.preferences_file)

    def get(self) -> dict[str, Any]:
        return _normalize_preferences(
            self.file.load(
                {
                    "version": PREFERENCES_VERSION,
                    "theme": DEFAULT_THEME,
                    "transcript_view": DEFAULT_TRANSCRIPT_VIEW,
                    "collapse_timing": DEFAULT_COLLAPSE_TIMING,
                    "permission_mode": DEFAULT_PERMISSION_MODE,
                    "terminal": DEFAULT_TERMINAL,
                    "link_target": DEFAULT_LINK_TARGET,
                    "developer_tools": False,
                    "compact_keep_first_turn": False,
                    "subagent_models": {},
                    "custom_system_prompt": "",
                }
            )
        )

    def update(self, patch: Mapping[str, Any]) -> dict[str, Any]:
        current = self.get()
        if "theme" in patch:
            theme = str(patch["theme"]).strip().lower()
            if theme not in THEME_MODES:
                raise ValueError("theme 只能是 light / dark / system")
            current["theme"] = theme
        if "transcript_view" in patch:
            mode = str(patch["transcript_view"]).strip().lower()
            if mode not in TRANSCRIPT_VIEW_MODES:
                raise ValueError("transcript_view 只能是 compact / standard / detailed / verbose")
            current["transcript_view"] = mode
        if "collapse_timing" in patch:
            timing = str(patch["collapse_timing"]).strip().lower()
            if timing not in COLLAPSE_TIMINGS:
                raise ValueError("collapse_timing 只能是 completion / next_input")
            current["collapse_timing"] = timing
        if "permission_mode" in patch:
            permission = str(patch["permission_mode"]).strip().lower()
            permission = LEGACY_PERMISSION_MODES.get(permission, permission)
            if permission not in PERMISSION_MODES:
                raise ValueError("permission_mode 只能是 plan / build / edit / yolo")
            current["permission_mode"] = permission
        if "terminal" in patch:
            terminal = str(patch["terminal"]).strip().lower()
            if terminal not in TERMINAL_CHOICES:
                raise ValueError("terminal 只能是 powershell / cmd / gitbash / wsl")
            current["terminal"] = terminal
        if "link_target" in patch:
            target = str(patch["link_target"]).strip().lower()
            if target not in LINK_TARGETS:
                raise ValueError("link_target 只能是 sidebar / browser")
            current["link_target"] = target
        if "developer_tools" in patch:
            value = patch["developer_tools"]
            current["developer_tools"] = value if isinstance(value, bool) else (
                str(value).strip().lower() in {"1", "true", "on", "yes"}
            )
        if "compact_keep_first_turn" in patch:
            value = patch["compact_keep_first_turn"]
            current["compact_keep_first_turn"] = value if isinstance(value, bool) else (
                str(value).strip().lower() in {"1", "true", "on", "yes"}
            )
        if "subagent_models" in patch:
            value = patch["subagent_models"]
            if not isinstance(value, Mapping):
                raise ValueError("subagent_models 需要对象")
            current["subagent_models"] = normalize_subagent_models(value)
        if "custom_system_prompt" in patch:
            value = patch["custom_system_prompt"]
            if not isinstance(value, str):
                raise ValueError("custom_system_prompt 需要文本")
            if len(value) > MAX_CUSTOM_SYSTEM_PROMPT_CHARS:
                raise ValueError(f"系统提示词不能超过 {MAX_CUSTOM_SYSTEM_PROMPT_CHARS} 个字符")
            current["custom_system_prompt"] = value.replace("\x00", "")
        payload = dict(current)
        payload["version"] = PREFERENCES_VERSION
        self.file.save(payload)
        return current


# ---------------------------------------------------------------------------
# 提示词
# ---------------------------------------------------------------------------
#: Named system prompts. The built-in default prompt is virtual and never stored.
PROMPTS_VERSION = 1
MAX_PROMPT_NAME_CHARS = 80


class PromptStore:
    """Named system prompts that replace the identity and rules sections.

    Only one prompt is selected at a time; an empty selection means the built-in
    default. The selection and the prompt bodies are machine-local data.
    """

    def __init__(self, path: str | Path | None = None) -> None:
        self.file = _JsonFile(path or (Path(settings.data_dir) / "prompts.json"))

    def _load(self) -> dict[str, Any]:
        data = self.file.load(
            {"version": PROMPTS_VERSION, "selected": "", "prompts": []}
        )
        prompts: list[dict[str, str]] = []
        seen: set[str] = set()
        for item in data.get("prompts") or []:
            if not isinstance(item, Mapping):
                continue
            prompt_id = str(item.get("id") or "").strip()
            name = str(item.get("name") or "").strip()
            if not prompt_id or not name or prompt_id in seen:
                continue
            seen.add(prompt_id)
            prompts.append(
                {
                    "id": prompt_id,
                    "name": name[:MAX_PROMPT_NAME_CHARS],
                    "content": str(item.get("content") or ""),
                    "created_at": str(item.get("created_at") or ""),
                    "updated_at": str(item.get("updated_at") or ""),
                }
            )
        selected = str(data.get("selected") or "").strip()
        if selected and selected not in seen:
            selected = ""
        return {"version": PROMPTS_VERSION, "selected": selected, "prompts": prompts}

    def _save(self, state: Mapping[str, Any]) -> None:
        self.file.save(
            {
                "version": PROMPTS_VERSION,
                "selected": str(state.get("selected") or ""),
                "prompts": list(state.get("prompts") or []),
            }
        )

    def state(self) -> dict[str, Any]:
        """Return ``{"selected": str, "prompts": [...]}`` for the frontend."""
        return self._load()

    def _validated(self, name: Any, content: Any) -> tuple[str, str]:
        text = str(name or "").strip()
        if not text:
            raise ValueError("提示词名称不能为空")
        if len(text) > MAX_PROMPT_NAME_CHARS:
            raise ValueError(f"提示词名称不能超过 {MAX_PROMPT_NAME_CHARS} 个字符")
        body = str(content or "").replace("\x00", "")
        if not body.strip():
            raise ValueError("提示词内容不能为空")
        if len(body) > MAX_CUSTOM_SYSTEM_PROMPT_CHARS:
            raise ValueError(f"提示词内容不能超过 {MAX_CUSTOM_SYSTEM_PROMPT_CHARS} 个字符")
        return text, body

    def create(self, name: Any, content: Any) -> dict[str, str]:
        """Append a new prompt and return it; the selection does not change."""
        state = self._load()
        label, body = self._validated(name, content)
        prompt = {
            "id": f"p-{uuid.uuid4().hex[:12]}",
            "name": label,
            "content": body,
            "created_at": _now(),
            "updated_at": _now(),
        }
        state["prompts"].append(prompt)
        self._save(state)
        return dict(prompt)

    def update(
        self,
        prompt_id: str,
        *,
        name: Any = None,
        content: Any = None,
    ) -> dict[str, str]:
        """Update one prompt; omitted fields keep their current value."""
        state = self._load()
        target = next((item for item in state["prompts"] if item["id"] == prompt_id), None)
        if target is None:
            raise KeyError(prompt_id)
        label, body = self._validated(
            target["name"] if name is None else name,
            target["content"] if content is None else content,
        )
        target["name"] = label
        target["content"] = body
        target["updated_at"] = _now()
        self._save(state)
        return dict(target)

    def delete(self, prompt_id: str) -> dict[str, Any]:
        """Delete one prompt; deleting the selected prompt returns to the default."""
        state = self._load()
        remaining = [item for item in state["prompts"] if item["id"] != prompt_id]
        if len(remaining) == len(state["prompts"]):
            raise KeyError(prompt_id)
        state["prompts"] = remaining
        if state["selected"] == prompt_id:
            state["selected"] = ""
        self._save(state)
        return state

    def select(self, prompt_id: Any) -> dict[str, Any]:
        """Select a prompt by id; an empty id restores the built-in default."""
        state = self._load()
        selected = str(prompt_id or "").strip()
        if selected and not any(item["id"] == selected for item in state["prompts"]):
            raise KeyError(selected)
        state["selected"] = selected
        self._save(state)
        return state

    def selected_content(self) -> str:
        """Return the selected prompt body, or an empty string for the default."""
        state = self._load()
        selected = state["selected"]
        if not selected:
            return ""
        item = next((row for row in state["prompts"] if row["id"] == selected), None)
        return str(item["content"]) if item else ""

    def migrate_legacy(self, content: str) -> None:
        """Import the former single custom prompt once, when no store exists yet."""
        if self.file.path.exists():
            return
        text = str(content or "").replace("\x00", "").strip()
        if not text:
            return
        prompt = self.create("自定义提示词", text)
        self.select(prompt["id"])


# ---------------------------------------------------------------------------
# 汇总
# ---------------------------------------------------------------------------
class AppPaths:
    """Path set of the web app; lets tests inject a temporary directory."""

    def __init__(self, data_dir: str | Path | None = None) -> None:
        base = _resolve(data_dir or settings.data_dir)
        self.data_dir = base
        self.models_file = base / "models.json"
        self.tools_file = base / "tools.json"
        self.workspace_file = base / "workspace.json"
        self.permissions_file = base / "permissions.json"
        self.prompts_file = base / "prompts.json"
        self.preferences_file = (
            _resolve(settings.preferences_file) if data_dir is None else base / "preferences.json"
        )
