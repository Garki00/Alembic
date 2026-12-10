# agents/context.py
"""Session context: multi-turn history, local persistence, and cache-aware compaction.

- ``ChatSession`` holds every message of the current session and hands the whole list
  to the agent each turn, so a multi-turn conversation carries context naturally;
- history is saved per session ID as ``memory/<session>.json``, so a restarted process
  can continue the conversation;
- the context token count combines the provider's exact prompt size with the
  locally estimated surface movement since that sample, so the reading follows
  compaction and newly appended messages; it falls back to a local character
  estimate only when no provider usage exists;
- every turn also folds the provider's cache buckets into a per-turn and a per-session
  total (:mod:`agents.usage`), so the cache hit rate is measurable instead of guessed;
- above the threshold (the smaller of the window share and the message budget
  left after the reply reserve and the headroom) earlier turns are replaced by
  one checkpoint message. The summary request replays the conversation's own
  prefix (system prompt, tool declarations, the exact shadowed messages) so it
  is served from the provider's warm cache, and the retained tail is never
  rewritten;
- oversized tool results are pruned locally before a summary is requested, and only
  newly produced messages are truncated, so a stable prefix stays byte-identical;
- a provider-confirmed context overflow compacts the head and retries the request once;
- when summarization fails (for example a failed summary request) it degrades to
  dropping older messages with an explicit note, keeping the conversation usable.
"""

from __future__ import annotations

import json
import logging
import os
import re
import threading
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any, Callable, Mapping, Sequence
from uuid import uuid4

from langchain_core.messages import (
    AIMessage,
    AIMessageChunk,
    BaseMessage,
    HumanMessage,
    ToolMessage,
    get_buffer_string,
    messages_from_dict,
    messages_to_dict,
)

from agents.compaction import (
    COMPACTION_INSTRUCTION,
    COMPACTION_INSTRUCTION_KEEP_FIRST,
    COMPACTION_PREAMBLE,
    TOOL_OUTPUT_TRUNCATED,
    checkpoint_message,
    first_turn_end,
    is_checkpoint_text,
    is_context_overflow_error,
    prune_tool_messages,
    select_shadow_start,
    select_shadow_start_by_budget,
)
from agents.model_cancel import ModelStreamCancelled
from agents.model_errors import model_failure_message
from agents.usage import SessionUsage, TurnUsage, fold_turn_usage, usage_from_message
from config.settings import settings

logger = logging.getLogger(__name__)

_PROJECT_ROOT = Path(__file__).resolve().parent.parent
_SESSION_ID_UNSAFE = re.compile(r"[^0-9A-Za-z_.\-]+")

#: 压缩检查点的固定前缀；用它识别摘要消息（旧会话里的旧标记也仍能识别）
SUMMARY_PREFIX = COMPACTION_PREAMBLE


def with_image_blocks(
    history: Sequence[BaseMessage],
    blocks: Sequence[dict[str, Any]] | None,
) -> list[BaseMessage]:
    """Return a model-only copy of ``history`` with image parts on the latest user turn.

    The stored message stays plain text so persistence, display text, and
    compaction stay unchanged; only the request that follows the upload carries
    the image bytes. Later turns can call ``read_image`` when they need the image
    again.
    """
    if not blocks:
        return list(history)
    messages = list(history)
    for index in range(len(messages) - 1, -1, -1):
        message = messages[index]
        if not isinstance(message, HumanMessage):
            continue
        kwargs = dict(getattr(message, "additional_kwargs", {}) or {})
        if kwargs.get("alembic_internal"):
            continue
        text = message_text(message)
        content: list[dict[str, Any]] = [{"type": "text", "text": text}]
        content.extend(dict(block) for block in blocks)
        messages[index] = HumanMessage(
            content=content,
            additional_kwargs=kwargs,
            id=getattr(message, "id", None),
        )
        break
    return messages

#: 仅用于没有前缀回放能力的旧摘要器（例如测试替身或外部脚本）
_SUMMARY_PROMPT = """Summarize this conversation for continuation.
Keep only: user goals, confirmed facts and decisions, changed files, verification
results, and unresolved next steps. Omit greetings, repetition, raw tool output,
and secrets. Output bullets only.

Conversation:
{messages}
"""

_TITLE_PROMPT = """Write a short title for this conversation.
Rules: at most 6 words or 24 characters; same language as the conversation; no quotes,
no trailing punctuation, no explanations. Output the title only.

User: {user}
Assistant: {assistant}
Title:"""

#: Output budget for the best-effort title request. Titles are one line; a
#: provider that cannot stop early must not turn this into a long generation.
TITLE_MAX_TOKENS = 64


# ---------------------------------------------------------------------------
# 基础工具
# ---------------------------------------------------------------------------
def _now() -> str:
    return datetime.now().isoformat(timespec="seconds")


def _now_ms() -> int:
    """Epoch milliseconds for per-message timestamps."""
    return int(datetime.now().timestamp() * 1000)


def _turn_timestamp() -> str:
    """A per-turn clock note appended after the user text.

    It must stay out of the system prompt: a changing timestamp before the
    conversation messages invalidates the provider's prefix cache for the whole
    history. Appending it to the new user message keeps every earlier message
    byte-identical, so only the new tail needs processing.
    """
    clock = datetime.now().astimezone()
    offset = clock.strftime("%z")
    zone = f"UTC{offset[:3]}:{offset[3:]}" if offset else "local time"
    return f"[Current time: {clock.strftime('%Y-%m-%d %H:%M')} ({zone})]"


def message_text(message: Any) -> str:
    """Return the plain text of a message (supports both ``str`` and content blocks)."""
    content = getattr(message, "content", "")
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts: list[str] = []
        for block in content:
            if isinstance(block, str):
                parts.append(block)
            elif isinstance(block, dict):
                text = block.get("text")
                if isinstance(text, str):
                    parts.append(text)
        return "".join(parts)
    return str(content or "")


def thought_key(text: str) -> str:
    """Deduplication fingerprint for reasoning: ignores provider-side whitespace differences."""
    return re.sub(r"\s+", "", text or "")


def reasoning_text(message: Any) -> str:
    """Extract visible reasoning text returned by the provider, covering common OpenAI/DeepSeek shapes."""
    parts: list[str] = []

    def append(value: Any) -> None:
        if isinstance(value, str):
            if value:
                parts.append(value)
            return
        if isinstance(value, list):
            for item in value:
                append(item)
            return
        if not isinstance(value, dict):
            return
        block_type = str(value.get("type") or "").lower()
        if block_type in {"reasoning", "reasoning_content", "thinking", "summary_text"}:
            for key in ("text", "content", "reasoning", "reasoning_content", "summary"):
                append(value.get(key))
        elif "summary" in value:
            append(value.get("summary"))

    for container_name in ("additional_kwargs", "response_metadata"):
        container = getattr(message, container_name, None)
        if isinstance(container, dict):
            for key in ("reasoning_content", "reasoning", "thinking", "reasoning_text"):
                append(container.get(key))

    content = getattr(message, "content", None)
    if isinstance(content, list):
        for block in content:
            append(block)

    unique = [part for part in dict.fromkeys(parts) if part.strip()]
    if len(unique) == 1:
        return unique[0]
    return "\n\n".join(part.strip() for part in unique)


def _approx_tokens(text: str) -> int:
    """Rough token estimate: one per CJK character, about one per four other characters."""
    if not text:
        return 0
    cjk = 0
    for char in text:
        if "\u4e00" <= char <= "\u9fff" or "\u3040" <= char <= "\u30ff":
            cjk += 1
    other = len(text) - cjk
    return cjk + max(0, other // 4)


def estimate_tokens(messages: Sequence[BaseMessage]) -> int:
    """Local approximation (fallback used only when API usage is unavailable).

    Counts roughly by character mix: one token per CJK character, about one token per
    four other characters, plus per-message framing overhead. It excludes the system
    prompt and tool schemas, so the error can reach ±30%; use it only as a fallback,
    normally :func:`context_tokens` returns the API usage.
    """
    total = 0
    for message in messages:
        text = message_text(message)
        tool_calls = getattr(message, "tool_calls", None)
        if tool_calls:
            text += " " + json.dumps(tool_calls, ensure_ascii=False)
        total += _approx_tokens(text) + 4  # 每条消息的框架开销
    return total


def _latest_usage(messages: Sequence[BaseMessage]) -> tuple[int, Any] | None:
    """Index and provider usage of the newest provider-backed assistant message."""
    for index in range(len(messages) - 1, -1, -1):
        message = messages[index]
        if not isinstance(message, AIMessage):
            continue
        usage = usage_from_message(message)
        if usage is None or usage.prompt_tokens <= 0:
            continue
        return index, usage
    return None


def _anchor_value(anchor: Mapping[str, Any] | None) -> tuple[int, int] | None:
    """Validate a stored anchor as ``(prompt_tokens, surface_tokens)``."""
    if not isinstance(anchor, Mapping):
        return None
    prompt = anchor.get("prompt_tokens")
    surface = anchor.get("surface_tokens")
    if not isinstance(prompt, int) or isinstance(prompt, bool) or prompt <= 0:
        return None
    if not isinstance(surface, int) or isinstance(surface, bool) or surface < 0:
        return None
    return prompt, surface


def context_anchor(messages: Sequence[BaseMessage]) -> dict[str, int] | None:
    """Price the surface behind the newest provider prompt sample.

    The provider reports one prompt size per request. Recording the locally
    estimated size of the messages that request already contained lets a later
    read apply only the surface movement since the sample, so compaction and
    newly appended messages are reflected before the next request reports usage.
    """
    latest = _latest_usage(messages)
    if latest is None:
        return None
    index, usage = latest
    return {
        "prompt_tokens": usage.prompt_tokens,
        "surface_tokens": estimate_tokens(messages[:index]),
        "at": _now_ms(),
    }


def context_tokens(
    messages: Sequence[BaseMessage],
    anchor: Mapping[str, Any] | None = None,
) -> tuple[int, str]:
    """Estimate the next request's prompt size and where the number came from.

    A stored anchor combines the provider's exact prompt size with the local
    surface delta since that sample. Without one (older sessions) the newest
    usage-bearing message is priced the same way, and without any provider
    usage the whole history is estimated locally.
    """
    stored = _anchor_value(anchor)
    if stored is not None:
        prompt, sampled_surface = stored
        return max(0, prompt + estimate_tokens(messages) - sampled_surface), "provider"
    latest = _latest_usage(messages)
    if latest is not None:
        index, usage = latest
        return usage.prompt_tokens + estimate_tokens(messages[index:]), "provider"
    return estimate_tokens(messages), "estimate"


def cap_tool_outputs(
    messages: Sequence[BaseMessage],
    max_tokens: int,
) -> list[BaseMessage]:
    """Truncate tool output that exceeds the budget before it enters history (similar to Codex's tool_output_token_limit).

    Long logs and large file contents fill the window quickly, so output is cut to a token
    budget and marked explicitly; the model can call the tool again when it needs details.
    """
    if max_tokens <= 0:
        return list(messages)

    capped: list[BaseMessage] = []
    for message in messages:
        if isinstance(message, ToolMessage):
            # read_file already applies its own byte and token guards; capping it
            # again would undo the paginated partial view.
            if getattr(message, "name", None) == "read_file":
                capped.append(message)
                continue
            text = message_text(message)
            tokens = _approx_tokens(text)
            if tokens > max_tokens:
                # 按估算值换算成字符预算，留出标记的空间
                keep = max_tokens * 4
                marker = TOOL_OUTPUT_TRUNCATED.format(tokens=tokens)
                message = message.model_copy(update={"content": f"{text[:keep]}\n{marker}"})
        capped.append(message)
    return capped


def _final_text(messages: Sequence[BaseMessage]) -> str:
    """Return the last AI reply that has body text."""
    for message in reversed(messages):
        if isinstance(message, AIMessage):
            text = message_text(message).strip()
            if text:
                return text
    return ""


def is_branch_reply(message: BaseMessage) -> bool:
    """Return whether a message can end a branched conversation."""
    return (
        isinstance(message, AIMessage)
        and not message.tool_calls
        and bool(message_text(message).strip())
    )


# ---------------------------------------------------------------------------
# 历史持久化
# ---------------------------------------------------------------------------
def session_slug(session_id: str) -> str:
    """Turn a session ID into a safe file name to prevent path traversal."""
    raw = (session_id or "default").strip() or "default"
    slug = _SESSION_ID_UNSAFE.sub("_", raw).strip("._-")[:64] or "default"
    if slug != raw:
        import hashlib

        slug += "-" + hashlib.sha1(raw.encode("utf-8")).hexdigest()[:8]
    return slug


def title_from_text(text: str, limit: int = 40) -> str:
    """Derive a short session title from the first user message."""
    value = re.sub(r"```.*?```", " ", str(text or ""), flags=re.S)
    value = re.sub(r"\[Attached files\].*?\[/Attached files\]", " ", value, flags=re.S)
    value = re.sub(r"https?://\S+", " ", value)
    value = re.sub(r"[\r\n\t]+", " ", value)
    value = re.sub(r"\s+", " ", value).strip(" #>-")
    return value[:limit]


@dataclass
class SessionMeta:
    """Session metadata (also written to the JSON file for the session list)."""

    session_id: str
    created_at: str = field(default_factory=_now)
    updated_at: str = field(default_factory=_now)
    turns: int = 0
    compactions: int = 0
    message_count: int = 0
    last_compaction_turn: int = 0
    workspace_id: str = ""
    #: 会话所属工作区的目录。工作区配置丢失（例如重置配置）时用它把工作区恢复回来，
    #: 否则会话会挂在一个已经不存在的工作区上：列表里看不见，却又能被打开。
    workspace_path: str = ""
    title: str = ""
    pinned: bool = False
    archived: bool = False
    #: 累计用量（含缓存读/写桶），持久化以便刷新页面后仍能看到命中率
    usage: dict[str, Any] = field(default_factory=dict)
    #: Provider prompt sample plus the surface it priced; see :func:`context_anchor`
    context_anchor: dict[str, Any] = field(default_factory=dict)
    #: 压缩记录（条数、摘要、位置），用于刷新后仍在对话流里展示压缩提示
    compaction_log: list[dict[str, Any]] = field(default_factory=list)


class SessionStore:
    """Persist session history as JSON files."""

    def __init__(self, directory: str | Path | None = None) -> None:
        path = Path(directory or settings.memory_dir).expanduser()
        if not path.is_absolute():
            path = _PROJECT_ROOT / path
        self.directory = path

    def path(self, session_id: str) -> Path:
        return self.directory / f"{session_slug(session_id)}.json"

    def load(self, session_id: str) -> tuple[list[BaseMessage], SessionMeta]:
        path = self.path(session_id)
        if not path.exists():
            return [], SessionMeta(session_id=session_id)
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
            messages = messages_from_dict(payload.get("messages", []))
            meta = SessionMeta(
                session_id=payload.get("session_id", session_id),
                created_at=payload.get("created_at", _now()),
                updated_at=payload.get("updated_at", _now()),
                turns=int(payload.get("turns", 0)),
                compactions=int(payload.get("compactions", 0)),
                message_count=len(messages),
                last_compaction_turn=int(payload.get("last_compaction_turn", 0)),
                workspace_id=str(payload.get("workspace_id", "")),
                workspace_path=str(payload.get("workspace_path", "")),
                title=str(payload.get("title", "")),
                pinned=bool(payload.get("pinned", False)),
                archived=bool(payload.get("archived", False)),
                usage=payload.get("usage") if isinstance(payload.get("usage"), dict) else {},
                context_anchor=(
                    payload.get("context_anchor")
                    if isinstance(payload.get("context_anchor"), dict)
                    else {}
                ),
                compaction_log=(
                    [
                        item
                        for item in payload.get("compaction_log", [])
                        if isinstance(item, dict)
                    ][-50:]
                    if isinstance(payload.get("compaction_log"), list)
                    else []
                ),
            )
            return messages, meta
        except (OSError, ValueError, TypeError) as exc:
            logger.warning("读取会话 %s 失败，按新会话处理：%s", session_id, exc)
            return [], SessionMeta(session_id=session_id)

    def load_title(self, session_id: str) -> str:
        """Read the stored title without deserializing the message history."""
        path = self.path(session_id)
        if not path.exists():
            return ""
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError, TypeError):
            return ""
        return str(payload.get("title") or "")

    def load_display(self, session_id: str) -> list[BaseMessage]:
        """Full user-visible text; falls back to the model messages for older sessions."""
        path = self.path(session_id)
        if not path.exists():
            return []
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError, TypeError) as exc:
            logger.warning("读取会话原文 %s 失败：%s", session_id, exc)
            return []
        raw = payload.get("display_messages")
        if not isinstance(raw, list):
            raw = payload.get("messages", [])
        try:
            return messages_from_dict(raw)
        except (TypeError, ValueError) as exc:
            logger.warning("解析会话原文 %s 失败：%s", session_id, exc)
            return []

    def save(
        self,
        session_id: str,
        messages: Sequence[BaseMessage],
        meta: SessionMeta,
        display_messages: Sequence[BaseMessage] | None = None,
    ) -> bool:
        visible = list(display_messages if display_messages is not None else messages)
        payload = {
            "session_id": meta.session_id,
            "created_at": meta.created_at,
            "updated_at": meta.updated_at,
            "turns": meta.turns,
            "compactions": meta.compactions,
            "message_count": len(visible),
            "last_compaction_turn": meta.last_compaction_turn,
            "workspace_id": meta.workspace_id,
            "workspace_path": meta.workspace_path,
            "title": meta.title,
            "pinned": meta.pinned,
            "archived": meta.archived,
            "usage": meta.usage or {},
            "context_anchor": meta.context_anchor or {},
            "compaction_log": meta.compaction_log,
            "messages": messages_to_dict(list(messages)),
            # 用户可见的完整原文；模型上下文可以独立压缩，不能覆盖这一份。
            "display_messages": messages_to_dict(visible),
        }
        path = self.path(session_id)
        try:
            self.directory.mkdir(parents=True, exist_ok=True)
            tmp = path.with_name(path.name + ".tmp")
            tmp.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
            os.replace(tmp, path)
            return True
        except OSError as exc:  # 磁盘只读、权限不足等，不影响本轮对话
            logger.warning("保存会话 %s 失败：%s", session_id, exc)
            return False

    def delete(self, session_id: str) -> bool:
        path = self.path(session_id)
        try:
            path.unlink()
            return True
        except FileNotFoundError:
            return False
        except OSError as exc:
            logger.warning("删除会话 %s 失败：%s", session_id, exc)
            return False

    def update_workspace(
        self,
        session_id: str,
        workspace_id: str,
        workspace_path: str = "",
    ) -> bool:
        """Rewrite only the workspace fields of a stored session.

        Recovery uses this to re-attach a session to the workspace that now owns
        its directory, without touching the message history.
        """
        path = self.path(session_id)
        if not path.exists():
            return False
        try:
            payload = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError, TypeError) as exc:
            logger.warning("修复会话 %s 的工作区失败：%s", session_id, exc)
            return False
        payload["workspace_id"] = workspace_id
        if workspace_path:
            payload["workspace_path"] = workspace_path
        try:
            tmp = path.with_name(path.name + ".tmp")
            tmp.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
            os.replace(tmp, path)
            return True
        except OSError as exc:
            logger.warning("写入会话 %s 的工作区失败：%s", session_id, exc)
            return False

    def duplicate(
        self, session_id: str, new_id: str, title: str, *, through_message: int | None = None
    ) -> SessionMeta | None:
        """Copy a full session or branch at a reply in its display history."""
        source = self.path(session_id)
        if not source.exists():
            return None
        try:
            payload = json.loads(source.read_text(encoding="utf-8"))
        except (OSError, ValueError, TypeError) as exc:
            logger.warning("复制会话 %s 失败：%s", session_id, exc)
            return None
        if through_message is not None:
            visible = payload.get("display_messages")
            if not isinstance(visible, list):
                visible = payload.get("messages", [])
            if not 1 <= through_message <= len(visible):
                raise ValueError("分支回复不在对话历史中")
            prefix = visible[:through_message]
            messages = messages_from_dict(prefix)
            if not is_branch_reply(messages[-1]):
                raise ValueError("分支位置必须是一条代理回复")
            if through_message < len(visible):
                # 父会话当前摘要可能包含分支点后的内容，用可见原文恢复此前的模型上下文。
                payload.update({
                    "messages": prefix,
                    "display_messages": prefix,
                    "message_count": len(prefix),
                    "turns": sum(isinstance(message, HumanMessage) for message in messages),
                    "compactions": 0,
                    "last_compaction_turn": 0,
                    "compaction_log": [],
                    "context_anchor": {},
                    "usage": {},
                })
        now = _now()
        payload.update({
            "session_id": new_id,
            "title": title,
            "pinned": False,
            "archived": False,
            "created_at": now,
            "updated_at": now,
        })
        target = self.path(new_id)
        try:
            self.directory.mkdir(parents=True, exist_ok=True)
            tmp = target.with_name(target.name + ".tmp")
            tmp.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
            os.replace(tmp, target)
        except OSError as exc:
            logger.warning("复制会话 %s 失败：%s", new_id, exc)
            return None
        _messages, meta = self.load(new_id)
        return meta

    def list_sessions(self) -> list[SessionMeta]:
        if not self.directory.exists():
            return []
        sessions: list[SessionMeta] = []
        for path in sorted(self.directory.glob("*.json")):
            try:
                payload = json.loads(path.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                continue
            sessions.append(
                SessionMeta(
                    session_id=payload.get("session_id", path.stem),
                    created_at=payload.get("created_at", ""),
                    updated_at=payload.get("updated_at", ""),
                    turns=int(payload.get("turns", 0)),
                    compactions=int(payload.get("compactions", 0)),
                    message_count=int(payload.get("message_count", 0)),
                    workspace_id=str(payload.get("workspace_id", "")),
                    workspace_path=str(payload.get("workspace_path", "")),
                    title=str(payload.get("title", "")),
                    pinned=bool(payload.get("pinned", False)),
                    archived=bool(payload.get("archived", False)),
                )
            )
        sessions.sort(key=lambda item: item.updated_at, reverse=True)
        return sessions


# ---------------------------------------------------------------------------
# 上下文压缩
# ---------------------------------------------------------------------------
def _summarize(summarizer, messages: Sequence[BaseMessage], prefix: Sequence[BaseMessage] = ()) -> str:
    """Ask the summarizer for a checkpoint body.

    A :class:`~agents.compaction.PrefixSummarizer` replays the live prefix
    (system prompt, tool declarations, the preserved head, the exact shadowed
    messages) so the auxiliary request is served from the provider's warm cache.
    Anything else keeps the legacy single-string prompt.
    """
    if getattr(summarizer, "replays_prefix", False):
        instruction = COMPACTION_INSTRUCTION_KEEP_FIRST if prefix else COMPACTION_INSTRUCTION
        try:
            return summarizer.summarize(
                list(messages), prefix=list(prefix), instruction=instruction
            )
        except TypeError as exc:
            if "unexpected keyword" not in str(exc):
                raise
            return summarizer.summarize(list(messages))
    prompt = _SUMMARY_PROMPT.format(messages=get_buffer_string(list(messages)))
    response = summarizer.invoke(prompt)
    text = message_text(response).strip()
    if not text:
        raise ValueError("摘要模型返回了空内容")
    return text


def _title_request_model(model):
    """Bind the short, non-thinking request used for a title when supported.

    Qwen-style deployments think by default, and their thinking can consume the
    whole output budget before the title starts. Asking those routes for a
    non-thinking answer keeps this auxiliary call short; other models keep
    their own request defaults.
    """
    if not hasattr(model, "openai_api_base"):
        return model
    name = str(
        getattr(model, "model_name", "") or getattr(model, "model", "") or ""
    ).lower()
    base = str(getattr(model, "openai_api_base", "") or "").lower()
    markers = ("qwen", "siliconflow", "dashscope", "aliyuncs")
    if not any(marker in name or marker in base for marker in markers):
        return model
    try:
        return model.bind(
            max_tokens=TITLE_MAX_TOKENS,
            extra_body={"enable_thinking": False},
        )
    except Exception as exc:  # 绑定失败时保留模型默认请求
        logger.debug("标题模型无法绑定非思考参数：%s", exc)
        return model


def _generate_title(model, messages: Sequence[BaseMessage]) -> str:
    """Ask the model for a short title from the first user/assistant exchange."""
    user = ""
    assistant = ""
    for message in messages:
        kind = getattr(message, "type", "")
        if kind == "human" and not user:
            user = message_text(message).strip()
        elif kind == "ai" and not assistant:
            text = message_text(message).strip()
            if text:
                assistant = text
        if user and assistant:
            break
    if not user:
        return ""
    prompt = _TITLE_PROMPT.format(user=user[:600], assistant=assistant[:600])
    response = _title_request_model(model).invoke(prompt)
    text = message_text(response).strip()
    if not text:
        return ""
    line = next((item.strip() for item in text.splitlines() if item.strip()), "")
    line = re.sub(r"^(title|标题)\s*[:：]\s*", "", line, flags=re.I)
    line = line.strip(" \"'`“”‘’")
    line = re.sub(r"\s+", " ", line).strip(" .。!！?？")
    return line[:30]


def compact_messages(
    messages: Sequence[BaseMessage],
    summarizer,
    keep_recent: int = 8,
    *,
    retain_tokens: int | None = None,
    preserved: int = 0,
    start: int | None = None,
) -> tuple[list[BaseMessage], str | None]:
    """Replace the oldest span with one checkpoint message.

    ``preserved`` messages at the head are kept byte-for-byte (the optional
    first exchange); ``retain_tokens`` bounds the tail by context volume instead
    of message count. The retained tail is returned unchanged and in order, so
    the next request reuses its cache from the checkpoint onwards; a summary
    that would not shrink the span is rejected and the original history is kept.

    Returns:
        ``(new message list, summary text)``. ``(original, None)`` when there is
        nothing to compact, the summary is empty, or it does not shrink.
    """
    preserved = max(0, min(preserved, len(messages)))
    if start is None:
        if retain_tokens and retain_tokens > 0:
            start = select_shadow_start_by_budget(
                messages, retain_tokens, min_start=preserved
            )
        else:
            start = select_shadow_start(messages, keep_recent, min_start=preserved)
    if start <= preserved:
        return list(messages), None

    head = list(messages[:preserved])
    older = list(messages[preserved:start])
    recent = list(messages[start:])
    if not older:
        return list(messages), None

    try:
        summary = _summarize(summarizer, older, prefix=head)
    except Exception as exc:  # 摘要失败不应中断对话
        logger.warning("上下文摘要失败，降级为省略更早消息：%s", exc)
        note = HumanMessage(
            content=f"({len(older)} earlier messages were omitted because summarization failed; ask again if you need those details.)"
        )
        return [*head, note, *recent], None

    checkpoint = checkpoint_message(summary)
    if estimate_tokens([checkpoint]) >= estimate_tokens(older):
        # 摘要没有缩小上下文：替换只会多花 token 并打断缓存，保持原样。
        logger.warning("摘要未缩小上下文（%s 条消息），保留原历史", len(older))
        return list(messages), None
    return [*head, checkpoint, *recent], summary


# ---------------------------------------------------------------------------
# 上下文预算
# ---------------------------------------------------------------------------
def context_budget(
    window: int,
    output_reserve: int | None = None,
    *,
    trigger_ratio: float | None = None,
    headroom: int | None = None,
    retain: int | None = None,
) -> tuple[int, int]:
    """Return ``(trigger_tokens, retain_tokens)`` for a context window.

    The trigger is the smaller of the window share and what remains after the
    reply reserve and the headroom, so a large window keeps room for one more
    reply and one summary request. When the headroom exceeds the message budget
    (small windows) the window share is used instead of a zero trigger. The
    retained tail is a share of the message budget and stays below the trigger,
    so a compaction can always shrink the history.
    """
    total = max(256, int(window or settings.model_context_window))
    reserve = int(
        output_reserve
        if output_reserve is not None
        else settings.compact_output_reserve_tokens
    )
    # A reply cannot reserve more than half the window; without this clamp a
    # large default reserve would erase a small window's budget entirely.
    reserve = min(max(0, reserve), total // 2)
    usable = max(1, total - reserve)
    room = int(headroom if headroom is not None else settings.compact_headroom_tokens)
    room = min(max(0, room), usable)
    ratio = trigger_ratio or settings.compact_trigger_ratio
    budget = usable - room
    if budget <= 0:
        # Headroom larger than the window: the window share is the only
        # meaningful ceiling, not an empty budget.
        budget = usable
    threshold = max(1, min(int(total * ratio), budget, usable))
    keep = int(retain if retain is not None else usable * settings.compact_retain_ratio)
    keep = max(1, min(keep, max(1, threshold - 1)))
    return threshold, keep


# ---------------------------------------------------------------------------
# 会话
# ---------------------------------------------------------------------------
@dataclass
class TurnResult:
    """Result of one question/answer turn."""

    text: str
    new_messages: list[BaseMessage]
    context_tokens: int
    compacted: bool = False
    token_source: str = "estimate"
    #: 本轮所有模型请求折叠后的用量（含缓存读/写桶）
    usage: TurnUsage = field(default_factory=TurnUsage)
    error: str = ""
    recovery_id: str = ""
    persisted: bool = False

    def usage_dict(self) -> dict[str, Any]:
        return self.usage.to_dict()


@dataclass
class CompactionReport:
    """One completed compaction, shared by the live event and the session log."""

    id: str
    count: int
    summary: str
    tokens_before: int
    tokens_after: int
    reason: str = "auto"
    pruned: int = 0
    mode: str = "summary"

    def event(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "count": self.count,
            "summary": self.summary,
            "tokens_before": self.tokens_before,
            "tokens_after": self.tokens_after,
            "reason": self.reason,
            "pruned": self.pruned,
            "mode": self.mode,
        }


def _seal_cancelled_tool_calls(messages: Sequence[BaseMessage]) -> list[BaseMessage]:
    """Give every dangling tool call a cancelled result.

    A stop can land after the assistant announced a tool call but before the
    tool returned. Persisting that without a matching ToolMessage would make the
    next provider request invalid, so close the pair before writing history.
    """
    result = list(messages)
    answered = {
        str(getattr(message, "tool_call_id", "") or "")
        for message in result
        if isinstance(message, ToolMessage)
    }
    calls: dict[str, Any] = {}
    for message in result:
        if not isinstance(message, AIMessage):
            continue
        for call in getattr(message, "tool_calls", None) or []:
            call_id = str(call.get("id") or "")
            if call_id and call_id not in answered:
                calls[call_id] = call
    for call_id, call in calls.items():
        result.append(
            ToolMessage(
                content=(
                    "Error: [cancelled] The turn was stopped before this tool "
                    "returned a result."
                ),
                tool_call_id=call_id,
                name=str(call.get("name") or "tool"),
            )
        )
    return result


#: 两次自动压缩之间至少间隔的轮数，避免压缩后立刻二次触发
MIN_TURNS_BETWEEN_COMPACTIONS = 2


class ChatSession:
    """Multi-turn session with persistence and automatic compaction."""

    def __init__(
        self,
        agent,
        session_id: str | None = None,
        *,
        store: SessionStore | None = None,
        summarizer=None,
        max_context_tokens: int | None = None,
        max_context_messages: int | None = None,
        keep_recent: int | None = None,
        model_context_window: int | None = None,
        max_output_tokens: int | None = None,
        compact_headroom_tokens: int | None = None,
        compact_retain_tokens: int | None = None,
        compact_reserve_tokens: int | None = None,
        trigger_ratio: float | None = None,
        max_tool_output_tokens: int | None = None,
        keep_first_turn: bool = False,
        workspace_id: str = "",
        workspace_path: str = "",
        hydrate: bool = True,
        generate_title: bool = True,
        defer_title: bool = False,
        title_lock: threading.Lock | None = None,
        cancel_event: Any = None,
        on_compaction: Callable[[str, dict[str, Any]], None] | None = None,
    ) -> None:
        self.agent = agent
        self.session_id = session_id or settings.session_id
        self.store = store or SessionStore()
        self.summarizer = summarizer
        # ``threading.Event`` owned by the caller; set when the turn must stop.
        self.cancel_event = cancel_event
        # Optional UI hook: called as (event_name, payload) around compaction.
        self.on_compaction = on_compaction
        #: 最近一次成功压缩的记录（手动压缩接口据此返回摘要）
        self.last_compaction: dict[str, Any] | None = None
        # Subagent sessions are internal: their titles are never shown, so the
        # extra title request is skipped instead of spending a model call.
        self.generate_title = bool(generate_title)
        # Web turns finish their stream first and generate the title afterwards;
        # CLI callers keep the synchronous path. The lock serializes the title
        # write with turn persistence when the caller owns a session lock.
        self.defer_title = bool(defer_title)
        self.title_lock = title_lock
        self._title_thread: threading.Thread | None = None

        self.model_context_window = model_context_window or settings.model_context_window
        self.max_output_tokens = int(
            max_output_tokens or settings.compact_output_reserve_tokens
        )
        # ``compact_reserve_tokens`` is the legacy name of the headroom override.
        headroom = compact_headroom_tokens or compact_reserve_tokens
        threshold, retain = self._context_budget(
            trigger_ratio=trigger_ratio, headroom=headroom, retain=compact_retain_tokens
        )
        self.compact_headroom_tokens = int(
            headroom if headroom is not None else settings.compact_headroom_tokens
        )
        self.max_context_tokens = (
            max_context_tokens or settings.max_context_tokens or threshold
        )
        # The retained tail must stay below the effective trigger, including an
        # explicitly configured one, otherwise compaction could never shrink.
        # An explicit ``keep_recent`` opts into message-count retention instead
        # of the token budget (used by tests and by callers that want a fixed
        # message window).
        self.compact_retain_tokens = 0 if keep_recent is not None else max(
            1, min(retain, max(1, int(self.max_context_tokens) // 2))
        )
        # Message-count pressure is opt-in only (tests / explicit overrides);
        # production sessions are bounded by tokens alone.
        self.max_context_messages = max_context_messages
        self.keep_recent = keep_recent or settings.keep_recent_messages
        self.max_tool_output_tokens = (
            max_tool_output_tokens or settings.max_tool_output_tokens
        )
        self.keep_first_turn = bool(keep_first_turn)

        self.messages: list[BaseMessage] = []
        self.display_messages: list[BaseMessage] = []
        self.meta = SessionMeta(session_id=self.session_id)
        if hydrate:
            self.messages, self.meta = self.store.load(self.session_id)
            self.display_messages = self.store.load_display(self.session_id)
            if not self.display_messages:
                self.display_messages = list(self.messages)
        self.session_usage = SessionUsage.from_dict(self.meta.usage)
        # 工作区归属以调用方为准（会话文件里的旧值可能为空）
        if workspace_id:
            self.meta.workspace_id = workspace_id
        if workspace_path:
            self.meta.workspace_path = workspace_path

    # ---- 查询 ----
    def _context_budget(
        self,
        *,
        trigger_ratio: float | None = None,
        headroom: int | None = None,
        retain: int | None = None,
    ) -> tuple[int, int]:
        """Return ``(trigger_tokens, retain_tokens)`` for this session."""
        return context_budget(
            self.model_context_window,
            self.max_output_tokens,
            trigger_ratio=trigger_ratio,
            headroom=headroom,
            retain=retain,
        )

    def __len__(self) -> int:
        return len(self.messages)

    def usage(self) -> tuple[int, str]:
        """Current context ``(tokens, source)``: the next request's prompt estimate."""
        return context_tokens(self.messages, self.meta.context_anchor)

    def needs_compaction(self) -> bool:
        tokens, _source = self.usage()
        if tokens > self.max_context_tokens:
            return True
        # Message-count pressure is only active when a caller sets an explicit
        # bound; production sessions are measured by tokens alone.
        return bool(
            self.max_context_messages
            and len(self.messages) > self.max_context_messages
        )

    def stats(self) -> dict[str, Any]:
        tokens, source = self.usage()
        return {
            "session_id": self.session_id,
            "turns": self.meta.turns,
            "messages": len(self.messages),
            "tokens": tokens,
            "token_source": source,
            "compactions": self.meta.compactions,
            "max_tokens": self.max_context_tokens,
            "max_messages": self.max_context_messages or 0,
            "context_window": int(self.model_context_window),
            "model_context_window": self.model_context_window,
            "output_reserve_tokens": self.max_output_tokens,
            "headroom_tokens": self.compact_headroom_tokens,
            "retain_tokens": self.compact_retain_tokens,
            "keep_first_turn": self.keep_first_turn,
            "updated_at": self.meta.updated_at,
            "usage": self.session_usage.to_dict(),
        }

    def recent(self, limit: int = 10) -> list[BaseMessage]:
        """Recent user-visible text; compaction only affects the model context."""
        source = self.display_messages or self.messages
        return source[-limit:] if limit > 0 else list(source)

    # ---- 主流程 ----
    def ask(
        self,
        question: str,
        *,
        images: Sequence[dict[str, Any]] | None = None,
    ) -> TurnResult:
        """Send one question and return the reply plus the messages added this turn."""
        compacted = self._begin_turn(question)
        history = list(self.messages)
        messages: list[BaseMessage] | None = None
        retried = False
        while True:
            try:
                messages = self._invoke(history, images)
                break
            except BaseException as exc:
                # 提供方确认溢出：压缩头部后重发一次（非流式路径同样适用）
                if (
                    isinstance(exc, Exception)
                    and not retried
                    and settings.overflow_recovery
                    and is_context_overflow_error(exc)
                    and self._recover_from_overflow()
                ):
                    retried = True
                    history = list(self.messages)
                    continue
                # 本轮失败：撤销刚追加的提问，保持历史一致
                self.messages = history[:-1]
                if self.display_messages:
                    self.display_messages.pop()
                raise
        return self._finish_turn(history, messages or history, compacted)

    def ask_stream(
        self,
        question: str,
        *,
        internal: bool = False,
        images: Sequence[dict[str, Any]] | None = None,
        preserve_failure: bool = False,
        recovery: bool = False,
        stream_disconnected: threading.Event | None = None,
    ):
        """Stream one question, yielding events in order:

        - ``("compacted", None)``: the context was compacted before this turn started;
        - ``("thought", text)``: intermediate ReAct reasoning (work-step preview, not part
          of the final answer);
        - ``("delta", text)``: incremental model output;
        - ``("tool", {"id", "name", "args"})``: the model started a tool call;
        - ``("tool_result", {"id", "name", "content"})``: a tool result;
        - ``("done", TurnResult)``: the turn is finished (history and disk already written).

        ``internal`` marks system-triggered continuations such as a finished background
        task: the message still enters the model context, but the frontend may hide it
        from the transcript instead of treating it as user input.
        """
        compacted = self._begin_turn(question, internal=internal, recovery=recovery)
        if compacted:
            yield ("compacted", None)

        def finish_interrupted(history: list[BaseMessage], state: dict[str, Any] | None = None):
            text = (state or {}).get("streamed_text") or ""
            error = "连接已中断。" if stream_disconnected is not None and stream_disconnected.is_set() else ""
            result = self._finish_interrupted(history, text, compacted, state=state, error=error)
            if not error:
                yield ("cancelled", {"text": text})
            yield ("done", result)

        # 压缩也可能耗时：取消在压缩结束后立刻生效，不再发起主模型请求。
        if self._cancelled():
            yield from finish_interrupted(list(self.messages))
            return

        # 提供方确认上下文溢出时：压缩头部后重发同一个请求（只重试一次）。
        # 仅当还没有向界面吐出任何内容时才重试，否则会重复输出。
        max_attempts = 2 if settings.overflow_recovery else 1
        attempt = 0
        while True:
            history = list(self.messages)
            state: dict[str, Any] = {
                "emitted": False,
                "messages": None,
                "streamed_text": "",
                "cancelled": False,
            }
            try:
                yield from self._stream_attempt(history, state, images)
            except BaseException as exc:
                if self._cancelled() or isinstance(exc, ModelStreamCancelled):
                    yield from finish_interrupted(history, state)
                    return
                recovered = (
                    isinstance(exc, Exception)
                    and attempt + 1 < max_attempts
                    and not state["emitted"]
                    and is_context_overflow_error(exc)
                    and self._recover_from_overflow()
                )
                if recovered:
                    attempt += 1
                    continue
                if preserve_failure and isinstance(exc, Exception):
                    yield ("done", self._finish_interrupted(
                        history, state["streamed_text"], compacted, state=state,
                        error=model_failure_message(exc),
                    ))
                    return
                self.messages = history[:-1]
                if self.display_messages:
                    self.display_messages.pop()
                raise

            if state["cancelled"]:
                yield from finish_interrupted(history, state)
                return
            break

        result = self._finish_turn(history, state["messages"] or history, compacted)
        yield ("done", result)

    def _stream_attempt(
        self,
        history: list[BaseMessage],
        state: dict[str, Any],
        images: Sequence[dict[str, Any]] | None = None,
    ):
        """Consume one streamed attempt, recording emitted output in ``state``."""
        model_history = with_image_blocks(history, images)
        emitted_tools: set[str] = set()
        emitted_results: set[str] = set()
        emitted_thoughts: set[str] = set()
        # Reasoning chunks are accumulated in one string. Providers do not
        # always give streamed chunks a stable id, so a per-id buffer cannot
        # tell which AI message a value belongs to; the turn-level suffix check
        # below does.
        streamed_reasoning = ""
        fallback_reasoning_id = ""
        # ReAct emits its own ``thought`` events. Native tool-calling agents do
        # not, so derive them from AI messages that carry tool calls: that text
        # is the model's reasoning for the action, not part of the final answer.
        derive_step_thoughts = not getattr(self.agent, "emits_thought_events", False)
        messages: list[BaseMessage] | None = None
        if self._cancelled():
            state["cancelled"] = True
            return
        stream = getattr(self.agent, "stream", None)
        if stream is None:  # 不支持流式的 Agent（例如测试替身）
            messages = self._invoke(history, images)
            state["messages"] = messages
            if self._cancelled():
                state["cancelled"] = True
                state["streamed_text"] = _final_text(
                    [item for item in messages[len(history):] if isinstance(item, AIMessage)]
                )
            return
        streamed_text = ""
        iterator = stream(
            {"messages": model_history}, stream_mode=["messages", "values"]
        )
        try:
            for mode, payload in iterator:
                # Stop is checked per streamed chunk. Closing the iterator below
                # terminates the provider response instead of letting the
                # abandoned turn generate (and bill) to completion.
                if self._cancelled():
                    state["cancelled"] = True
                    state["streamed_text"] = streamed_text
                    if getattr(self.agent, "_alembic_model_cancel", False):
                        # 模型包装器在下一个分片处抛 ModelStreamCancelled 并
                        # 关闭上游；这里继续拉取但不能直接 close，否则
                        # LangGraph 会等模型任务跑完才返回。
                        try:
                            for _chunk in iterator:
                                pass
                        except ModelStreamCancelled:
                            pass
                    break
                if mode == "thought":
                    if payload:
                        state["emitted"] = True
                        yield (
                            "thought",
                            payload if isinstance(payload, dict) else str(payload),
                        )
                    continue
                if mode == "messages":
                    chunk, _meta = payload
                    if isinstance(chunk, AIMessageChunk):
                        native_reasoning_delta = reasoning_text(chunk)
                        if native_reasoning_delta:
                            reasoning_id = (
                                str(getattr(chunk, "id", "") or fallback_reasoning_id)
                                or f"reasoning-{uuid4().hex[:12]}"
                            )
                            fallback_reasoning_id = reasoning_id
                            streamed_reasoning += native_reasoning_delta
                            state["emitted"] = True
                            yield (
                                "thought",
                                {
                                    "id": reasoning_id,
                                    "text": native_reasoning_delta,
                                    "append": True,
                                },
                            )
                        delta = message_text(chunk)
                        if delta:
                            streamed_text += delta
                            state["emitted"] = True
                            yield ("delta", delta)
                    continue
                if mode != "values" or not isinstance(payload, dict):
                    continue
                current = list(payload.get("messages") or [])
                messages = current
                state["messages"] = current
                for message in current[len(history):]:
                    if isinstance(message, ToolMessage):
                        result_id = str(
                            getattr(message, "tool_call_id", "")
                            or f"{getattr(message, 'name', '')}:{len(emitted_results)}"
                        )
                        if result_id in emitted_results:
                            continue
                        emitted_results.add(result_id)
                        state["emitted"] = True
                        yield (
                            "tool_result",
                            {
                                "id": result_id,
                                "name": getattr(message, "name", "") or "",
                                "content": message_text(message),
                            },
                        )
                        continue
                    if not isinstance(message, AIMessage):
                        continue
                    calls = list(message.tool_calls or [])
                    native_reasoning = reasoning_text(message).strip()
                    if native_reasoning:
                        # The same reasoning often arrives twice: once as
                        # streamed chunks and once on the final AIMessage.
                        # Providers may normalize spaces/newlines between
                        # the two, so compare whitespace-insensitive keys.
                        native_key = thought_key(native_reasoning)
                        already_streamed = thought_key(streamed_reasoning).endswith(native_key)
                        if already_streamed:
                            emitted_thoughts.add(native_key)
                        elif native_key not in emitted_thoughts:
                            emitted_thoughts.add(native_key)
                            state["emitted"] = True
                            yield ("thought", native_reasoning)
                    if derive_step_thoughts and calls:
                        thought_text = message_text(message).strip()
                        thought_text_key = thought_key(thought_text)
                        if thought_text_key and thought_text_key not in emitted_thoughts:
                            emitted_thoughts.add(thought_text_key)
                            state["emitted"] = True
                            yield ("thought", thought_text)
                    for call in calls:
                        key = str(call.get("id") or call.get("name"))
                        if key in emitted_tools:
                            continue
                        emitted_tools.add(key)
                        state["emitted"] = True
                        yield (
                            "tool",
                            {
                                "id": call.get("id"),
                                "name": call.get("name"),
                                "args": call.get("args") or {},
                            },
                        )
        finally:
            # 供中断路径落盘：异常或取消时也可能已经吐出了部分正文。
            state["streamed_text"] = streamed_text
            # 无论是正常结束、取消还是异常，都释放上游流（HTTP 连接随之关闭）。
            close = getattr(iterator, "close", None)
            if callable(close):
                try:
                    close()
                except Exception as exc:  # 清理失败不应覆盖真正的流错误
                    logger.debug("关闭模型流失败：%s", exc)

    def compact(
        self,
        keep_recent: int | None = None,
        *,
        force: bool = False,
        retain_tokens: int | None = None,
        reason: str = "auto",
    ) -> bool:
        """Condense the oldest span of the history; return whether anything changed.

        Every step is shaped by prefix caching:

        0. when the session keeps its first exchange, that head is copied
           verbatim and never summarized; the auxiliary request replays it too;
        1. the retained tail starts at a user message and never splits a tool
           call from its result; its size comes from the token budget;
        2. oversized tool results inside the shadow are pruned locally first
           (no model call) and the run stops early if that is enough;
        3. otherwise a prefix-replaying summarizer replaces the shadow with one
           checkpoint message, leaving the tail byte-identical;
        4. a summary that does not shrink the span is rejected.

        ``reason`` is forwarded to the UI hook (``auto`` / ``manual`` /
        ``overflow``); ``on_compaction`` receives ``compaction_started`` before
        the summary request blocks and ``compaction_completed`` afterwards.
        """
        if self.summarizer is None:
            raise RuntimeError("当前会话没有配置摘要模型，无法压缩。")
        keep = keep_recent if keep_recent is not None else self.keep_recent
        preserved = self._preserved_count()
        start = self._shadow_start(preserved, keep, retain_tokens)
        if start <= preserved and force:
            # A manual compaction should shrink something even when the whole
            # history still fits the retain budget. Keep only the final message
            # as the tail so the checkpoint covers the rest; if that leaves no
            # real shadow (for example only a checkpoint), the normal checks
            # below reject it instead of spending a summary call.
            start = select_shadow_start(self.messages, 1, min_start=preserved)
        if start <= preserved:
            return False

        head = list(self.messages[:preserved])
        shadow = list(self.messages[preserved:start])
        tail = list(self.messages[start:])

        # 头部只剩一条检查点时，再摘要一次不会带来新信息：跳过，省下一次调用，
        # 也避免把同一个检查点在每次触发时都重写一遍。
        if len(shadow) == 1 and is_checkpoint_text(message_text(shadow[0])):
            return False

        report_id = uuid4().hex[:12]
        tokens_before = estimate_tokens(self.messages)
        pruned, pruned_count = prune_tool_messages(shadow, self.max_tool_output_tokens)
        if pruned_count and not force:
            candidate = [*head, *pruned, *tail]
            if not self._over_threshold(candidate):
                self.messages = candidate
                report = CompactionReport(
                    id=report_id,
                    count=pruned_count,
                    summary="",
                    tokens_before=tokens_before,
                    tokens_after=estimate_tokens(candidate),
                    reason=reason,
                    pruned=pruned_count,
                    mode="prune",
                )
                self._record_compaction(report)
                self._emit_compaction("compaction_completed", report.event())
                logger.info("压缩：修剪了 %s 条超长工具输出，无需摘要调用", pruned_count)
                return True

        # 摘要请求可能持续很久：先告诉界面「正在压缩」，再阻塞等待。
        self._emit_compaction(
            "compaction_started",
            {"id": report_id, "reason": reason, "messages": len(shadow)},
        )
        if self._cancelled():
            self._emit_compaction(
                "compaction_failed",
                {"id": report_id, "reason": reason, "message": "cancelled"},
            )
            return False
        try:
            messages, summary = compact_messages(
                self.messages,
                self.summarizer,
                keep,
                retain_tokens=self.compact_retain_tokens,
                preserved=preserved,
                start=start,
            )
        except Exception as exc:
            self._emit_compaction(
                "compaction_failed",
                {"id": report_id, "reason": reason, "message": str(exc)},
            )
            raise
        if self._cancelled():
            # 停止后不再改写历史；已经发出的摘要请求无法撤回，但不落盘。
            self._emit_compaction(
                "compaction_failed",
                {"id": report_id, "reason": reason, "message": "cancelled"},
            )
            return False
        if summary is None:
            # 摘要失败或未缩小：至少把已经完成的修剪落地，避免白跑一趟。
            if pruned_count:
                self.messages = [*head, *pruned, *tail]
                report = CompactionReport(
                    id=report_id,
                    count=pruned_count,
                    summary="",
                    tokens_before=tokens_before,
                    tokens_after=estimate_tokens(self.messages),
                    reason=reason,
                    pruned=pruned_count,
                    mode="prune",
                )
                self._record_compaction(report)
                self._emit_compaction("compaction_completed", report.event())
                return True
            self._emit_compaction(
                "compaction_failed",
                {"id": report_id, "reason": reason, "message": "no_shrink"},
            )
            return False
        self.messages = messages
        report = CompactionReport(
            id=report_id,
            count=len(shadow),
            summary=summary,
            tokens_before=tokens_before,
            tokens_after=estimate_tokens(self.messages),
            reason=reason,
        )
        self._record_compaction(report)
        self._emit_compaction("compaction_completed", report.event())
        return True

    def _preserved_count(self) -> int:
        """Messages kept verbatim at the head (the first exchange, when enabled)."""
        if not self.keep_first_turn:
            return 0
        end = first_turn_end(self.messages)
        # Only preserve a head that still leaves a span to condense.
        return end if 0 < end < len(self.messages) - 1 else 0

    def _shadow_start(self, preserved: int, keep: int, retain_tokens: int | None = None) -> int:
        """Start of the retained tail, measured by tokens."""
        retain = retain_tokens if retain_tokens is not None else self.compact_retain_tokens
        if retain:
            return select_shadow_start_by_budget(
                self.messages, retain, min_start=preserved
            )
        return select_shadow_start(self.messages, keep, min_start=preserved)

    def reset(self) -> None:
        """Clear the current session (also deletes the history file on disk)."""
        self.messages = []
        self.display_messages = []
        self.meta = SessionMeta(session_id=self.session_id)
        self.session_usage = SessionUsage()
        self.store.delete(self.session_id)

    # ---- 内部实现 ----
    def _begin_turn(self, question: str, *, internal: bool = False, recovery: bool = False) -> bool:
        text = (question or "").strip()
        if not text:
            raise ValueError("问题不能为空")
        message = HumanMessage(content=text)
        if internal:
            message.additional_kwargs["alembic_internal"] = True
        if recovery:
            message.additional_kwargs["alembic_recovery"] = True
        # 记录发送时间：前端用它显示消息时间与「用时」。
        message.additional_kwargs["alembic_time"] = _now_ms()
        # 模型看到带时间戳的版本；用户可见的原文保持纯净。
        model_message = HumanMessage(
            content=f"{text}\n\n{_turn_timestamp()}",
            additional_kwargs=dict(message.additional_kwargs),
        )
        self.messages.append(model_message)
        self.display_messages.append(message)
        return self._maybe_compact()

    def _invoke(
        self,
        history: list[BaseMessage],
        images: Sequence[dict[str, Any]] | None = None,
    ) -> list[BaseMessage]:
        result = self.agent.invoke({"messages": with_image_blocks(history, images)})
        messages = list(result.get("messages", [])) if isinstance(result, dict) else []
        return messages or history

    def _cancelled(self) -> bool:
        return bool(self.cancel_event is not None and self.cancel_event.is_set())

    def _emit_compaction(self, kind: str, payload: dict[str, Any]) -> None:
        callback = self.on_compaction
        if callback is None:
            return
        try:
            callback(kind, payload)
        except Exception as exc:  # UI 事件失败不能影响压缩本身
            logger.warning("发送压缩事件失败：%s", exc)

    def _finish_interrupted(
        self,
        history: list[BaseMessage],
        streamed_text: str,
        compacted: bool,
        *,
        state: dict[str, Any] | None = None,
        error: str = "",
    ) -> TurnResult:
        """Persist completed tool steps and partial text after an interruption.

        Dropping the partial text would make the next reload disagree with the
        screen; dropping tool messages would lose the record of side effects the
        tools already performed. Dangling tool calls are sealed with a cancelled
        result so the next provider request stays valid.
        """
        messages = list((state or {}).get("messages") or history)
        if len(messages) < len(history):
            messages = list(history)
        messages = _seal_cancelled_tool_calls(messages)
        text = streamed_text or ""
        last = messages[-1] if messages else None
        if text and not (
            isinstance(last, AIMessage)
            and not last.tool_calls
            and message_text(last).strip() == text.strip()
        ):
            last = AIMessage(content=text)
            messages.append(last)
        if error:
            recovery_id = uuid4().hex
            # 没有回复正文时直接标记最后一条真实消息，避免给供应商回放空的 assistant 消息。
            marker = messages[-1] if len(messages) > len(history) else self.display_messages[-1]
            marker.additional_kwargs.update(alembic_error=error, alembic_recovery_id=recovery_id)
            result = self._finish_turn(history, messages, compacted, stopped=True)
            result.text = next(
                (message_text(message) for message in reversed(result.new_messages) if is_branch_reply(message)),
                "",
            )
            result.error = error if result.persisted else f"{error} 恢复点未能保存。"
            result.recovery_id = recovery_id if result.persisted else ""
            return result
        if isinstance(last, AIMessage) and not last.tool_calls:
            last.additional_kwargs["alembic_stopped"] = True
        return self._finish_turn(history, messages, compacted, stopped=True)

    def _finish_turn(
        self,
        history: list[BaseMessage],
        messages: list[BaseMessage],
        compacted: bool,
        *,
        stopped: bool = False,
    ) -> TurnResult:
        # 只截断本轮新增的工具输出：改写已经发出去的历史消息，会让提供方的
        # 前缀缓存从被改写的位置起全部失效，还会在每轮重复截断同一条消息。
        raw_new = messages[len(history):] if len(messages) >= len(history) else []
        new_messages = cap_tool_outputs(raw_new, self.max_tool_output_tokens)
        # 本轮产生的消息补一个完成时间，前端据此显示「已完成，用时…」和结束时间。
        finish_ms = _now_ms()
        for message in new_messages:
            kwargs = getattr(message, "additional_kwargs", None)
            if isinstance(kwargs, dict) and "alembic_time" not in kwargs:
                kwargs["alembic_time"] = finish_ms
        self.messages = [*history, *new_messages]
        if new_messages:
            # 模型上下文可能刚被压缩，但用户可见的原文始终按增量追加。
            self.display_messages.extend(new_messages)
        # Price the prompt sample against the surface the provider actually saw:
        # new tool output is truncated only after the request, so the untruncated
        # span is the right baseline and the next read counts the reduction.
        # Only a sample produced by this turn replaces the stored anchor; a turn
        # without a billed request keeps the previous coordinate space.
        combined = [*history, *raw_new]
        latest = _latest_usage(combined)
        if latest is not None and latest[0] >= len(history):
            anchor = context_anchor(combined)
            if anchor is not None:
                self.meta.context_anchor = anchor

        turn_usage = fold_turn_usage(new_messages)
        if turn_usage.known:
            self.session_usage.add_turn(turn_usage)
            self.meta.usage = self.session_usage.to_dict()

        self.meta.turns += 1
        self.meta.updated_at = _now()
        first_turn = self.meta.turns == 1
        if first_turn and not self.meta.title:
            if stopped:
                # A stopped first turn keeps a displayable fallback title
                # instead of spending another model call on a turn the user
                # already ended.
                self.meta.title = self._fallback_title()
            elif not self.generate_title:
                pass
            elif self.summarizer is None or not self.defer_title:
                # No model is available, or the caller wants the title now.
                self.meta.title = self._first_turn_title()
        persisted = self._persist()
        if (
            self.defer_title
            and first_turn
            and not self.meta.title
            and self.generate_title
            and self.summarizer is not None
        ):
            self.schedule_title()
        tokens, source = self.usage()
        return TurnResult(
            text=_final_text(messages) or "（模型没有返回内容）",
            new_messages=new_messages,
            context_tokens=tokens,
            compacted=compacted,
            token_source=source,
            usage=turn_usage,
            persisted=persisted,
        )

    def _fallback_title(self) -> str:
        """Title shown when the model title is not available (or was skipped)."""
        source = self.display_messages or self.messages
        question = next(
            (
                message_text(message)
                for message in source
                if getattr(message, "type", "") == "human"
            ),
            "",
        )
        return title_from_text(question)

    def _first_turn_title(self) -> str:
        fallback = self._fallback_title()
        if self.summarizer is None:
            return fallback
        # 标题是一次冷启动的小请求，用摘要器背后的原始模型；前缀回放摘要器
        # 本身没有 invoke()，不该为了标题重建一遍会话前缀。
        model = getattr(self.summarizer, "model", self.summarizer)
        if not hasattr(model, "invoke"):
            return fallback
        try:
            return _generate_title(model, self.messages) or fallback
        except Exception as exc:  # 标题失败不影响本轮对话
            logger.warning("生成对话标题失败，回退首条内容：%s", exc)
            return fallback

    def schedule_title(self) -> None:
        """Generate the first-turn title off the completed turn's critical path."""
        if (
            not self.generate_title
            or self.meta.title
            or self.meta.turns != 1
            or self._title_thread is not None
        ):
            return
        thread = threading.Thread(
            target=self._generate_title_task,
            name=f"alembic-title-{self.session_id}",
            daemon=True,
        )
        self._title_thread = thread
        try:
            thread.start()
        except Exception as exc:  # 标题线程启动失败不影响已落盘的本轮
            self._title_thread = None
            logger.warning("无法启动标题生成线程：%s", exc)

    def _generate_title_task(self) -> None:
        try:
            title = self._first_turn_title()
            if title:
                self.save_title(title)
        except Exception as exc:  # 标题是尽力而为，失败保留退级标题
            logger.warning("生成对话标题失败：%s", exc)
        finally:
            self._title_thread = None

    def save_title(self, title: str) -> None:
        """Persist a generated title without rewriting newer turn data."""
        clean = str(title or "").strip()
        if not clean:
            return
        lock = self.title_lock
        if lock is None:
            self._save_title(clean)
            return
        with lock:
            self._save_title(clean)

    def _save_title(self, title: str) -> None:
        messages, meta = self.store.load(self.session_id)
        if not messages or meta.title:
            return
        meta.title = title[:80]
        meta.updated_at = _now()
        display = self.store.load_display(self.session_id) or messages
        self.store.save(self.session_id, messages, meta, display_messages=display)
        self.meta.title = meta.title

    def _maybe_compact(self) -> bool:
        if self._cancelled():
            return False
        if self.summarizer is None or not self.needs_compaction():
            return False
        # 刚压缩过就再压一次通常是徒劳的：摘要本身也会占上下文
        if self.meta.turns - self.meta.last_compaction_turn < MIN_TURNS_BETWEEN_COMPACTIONS:
            return False
        compacted = False
        keep = self.keep_recent
        retain = self.compact_retain_tokens
        for index in range(1 + max(0, settings.compaction_retries)):
            if self._cancelled():
                break
            try:
                changed = self.compact(
                    keep_recent=keep,
                    force=index > 0,
                    retain_tokens=retain,
                    reason="auto",
                )
            except Exception as exc:  # 压缩失败不影响本轮对话
                logger.warning("自动压缩失败，本轮继续使用完整历史：%s", exc)
                return compacted
            compacted = compacted or changed
            if not changed or not self.needs_compaction():
                break
            # Still above the trigger: shrink both the retained budget and the
            # message-based fallback so the pressure really drops.
            keep = max(1, keep // 2)
            if retain:
                retain = max(settings.compact_min_retain_tokens, retain // 2)
        return compacted

    def _recover_from_overflow(self) -> bool:
        """Compact the head aggressively after a provider-confirmed overflow."""
        if self.summarizer is None or self._cancelled():
            return False
        keep = max(1, min(self.keep_recent, settings.overflow_retain_messages))
        try:
            changed = self.compact(keep_recent=keep, force=True, reason="overflow")
        except Exception as exc:
            logger.warning("上下文溢出后压缩失败：%s", exc)
            return False
        if changed:
            logger.info("上下文溢出：已压缩头部，重发同一请求")
        return changed

    def _over_threshold(self, messages: Sequence[BaseMessage]) -> bool:
        tokens, _source = context_tokens(messages, self.meta.context_anchor)
        if tokens > self.max_context_tokens:
            return True
        return bool(
            self.max_context_messages and len(messages) > self.max_context_messages
        )

    def _record_compaction(self, report: CompactionReport) -> None:
        entry = report.event()
        # 记录压缩发生时用户可见消息的位置：刷新后把提示插回原来的轮次之间。
        entry["after_message"] = len(self.display_messages or self.messages)
        entry["at"] = _now()
        self.last_compaction = entry
        self.meta.compaction_log.append(entry)
        if len(self.meta.compaction_log) > 50:
            del self.meta.compaction_log[:-50]
        self.meta.compactions += 1
        self.meta.last_compaction_turn = self.meta.turns
        self.meta.updated_at = _now()
        self._persist()

    def _persist(self) -> bool:
        # A deferred title may be written between this session's construction and
        # this write; keep the stored title instead of restoring an empty one.
        if not self.meta.title:
            stored_title = self.store.load_title(self.session_id)
            if stored_title:
                self.meta.title = stored_title
        return self.store.save(
            self.session_id,
            self.messages,
            self.meta,
            display_messages=self.display_messages or self.messages,
        )
