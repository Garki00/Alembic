"""OpenAI Responses API chat model.

The Responses protocol differs from chat completions in three ways that matter
to the agent loop: system prompts travel as ``instructions``, tool calls are
first-class ``function_call`` items instead of message fields, and multimodal
input uses ``input_image`` parts. This client keeps the LangChain message
contract so the rest of the runtime (tool loop, compaction, usage accounting)
does not need a second code path.
"""

from __future__ import annotations

import json
from collections.abc import Iterator, Sequence
from typing import Any

import httpx
from langchain_core.callbacks import CallbackManagerForLLMRun
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import (
    AIMessage,
    AIMessageChunk,
    BaseMessage,
    HumanMessage,
    SystemMessage,
    ToolMessage,
)
from langchain_core.outputs import ChatGeneration, ChatGenerationChunk, ChatResult
from langchain_core.utils.function_calling import convert_to_openai_tool
from pydantic import ConfigDict, Field, SecretStr

__all__ = ["ChatResponses"]

_DEFAULT_BASE = "https://api.openai.com/v1"

#: Alembic thinking levels mapped onto the effort values the Responses API accepts.
_REASONING_EFFORT = {"low": "low", "high": "high", "max": "high"}


def _responses_url(base_url: str) -> str:
    """Normalize a base URL that may or may not include ``/v1``."""
    base = (base_url or _DEFAULT_BASE).strip().rstrip("/")
    if base.endswith("/v1"):
        base = base[: -len("/v1")]
    return f"{base}/v1/responses"


def _image_url(block: dict[str, Any]) -> str | None:
    """Return the image URL of an OpenAI-style image content block."""
    image = block.get("image_url")
    url = image.get("url") if isinstance(image, dict) else image
    return url if isinstance(url, str) and url else None


def _human_content(content: Any) -> list[dict[str, Any]]:
    if isinstance(content, str):
        return [{"type": "input_text", "text": content}]
    if not isinstance(content, list):
        return [{"type": "input_text", "text": str(content or "")}]
    parts: list[dict[str, Any]] = []
    for block in content:
        if isinstance(block, str):
            parts.append({"type": "input_text", "text": block})
            continue
        if not isinstance(block, dict):
            parts.append({"type": "input_text", "text": str(block)})
            continue
        kind = str(block.get("type") or "text")
        if kind == "text":
            parts.append({"type": "input_text", "text": str(block.get("text") or "")})
        elif kind in {"image_url", "input_image"}:
            url = _image_url(block)
            if url:
                parts.append({"type": "input_image", "image_url": url})
    return parts or [{"type": "input_text", "text": ""}]


def _assistant_text(message: AIMessage) -> str:
    content = message.content
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts: list[str] = []
        for block in content:
            if isinstance(block, str):
                parts.append(block)
            elif isinstance(block, dict) and block.get("type") == "text":
                parts.append(str(block.get("text") or ""))
        return "".join(parts)
    return str(content or "")


def _tool_output(message: ToolMessage) -> str:
    content = message.content
    if isinstance(content, list):
        return " ".join(
            str(block.get("text", "")) if isinstance(block, dict) else str(block)
            for block in content
        )
    return str(content or "")


def _tool_arguments(call: dict[str, Any]) -> str:
    args = call.get("args")
    if isinstance(args, str):
        return args
    return json.dumps(args or {}, ensure_ascii=False)


class ChatResponses(BaseChatModel):
    """Chat model backed by the OpenAI Responses API."""

    model_config = ConfigDict(populate_by_name=True, arbitrary_types_allowed=True)

    model_name: str = Field(alias="model")
    api_key: SecretStr = Field(default=SecretStr(""))
    base_url: str = _DEFAULT_BASE
    temperature: float | None = 0.0
    max_tokens: int = 8192
    timeout: float = 300.0
    #: Reasoning effort for models that accept it: ``low`` / ``high`` / ``max``.
    reasoning_effort: str = "none"
    #: Keep responses stateless; the agent already replays its own history.
    store: bool = False

    @property
    def _llm_type(self) -> str:
        return "openai-responses"

    @property
    def _identifying_params(self) -> dict[str, Any]:
        return {
            "model": self.model_name,
            "base_url": self.base_url,
            "temperature": self.temperature,
        }

    # ---- request ----
    def bind_tools(
        self,
        tools: Sequence[Any],
        *,
        tool_choice: Any = None,
        **kwargs: Any,
    ) -> Any:
        """Bind tool declarations; they are converted to Responses function tools on send."""
        return self.bind(tools=list(tools), tool_choice=tool_choice, **kwargs)

    def _headers(self) -> dict[str, str]:
        return {
            "Authorization": f"Bearer {self.api_key.get_secret_value()}",
            "content-type": "application/json",
        }

    def _build_input(self, messages: Sequence[BaseMessage]) -> list[dict[str, Any]]:
        items: list[dict[str, Any]] = []
        for message in messages:
            if isinstance(message, SystemMessage):
                continue
            if isinstance(message, ToolMessage):
                items.append(
                    {
                        "type": "function_call_output",
                        "call_id": str(getattr(message, "tool_call_id", "") or ""),
                        "output": _tool_output(message),
                    }
                )
                continue
            if isinstance(message, AIMessage):
                # Reasoning items must precede the message and function calls they belong to.
                for item in getattr(message, "additional_kwargs", {}).get("responses_items", []) or []:
                    if isinstance(item, dict):
                        items.append(item)
                text = _assistant_text(message)
                if text:
                    items.append(
                        {
                            "type": "message",
                            "role": "assistant",
                            "content": [{"type": "output_text", "text": text}],
                        }
                    )
                for call in getattr(message, "tool_calls", None) or []:
                    items.append(
                        {
                            "type": "function_call",
                            "call_id": str(call.get("id") or ""),
                            "name": str(call.get("name") or ""),
                            "arguments": _tool_arguments(call),
                        }
                    )
                continue
            items.append({"role": "user", "content": _human_content(message.content)})
        return items

    def _instructions(self, messages: Sequence[BaseMessage]) -> str:
        parts: list[str] = []
        for message in messages:
            if not isinstance(message, SystemMessage):
                continue
            content = message.content
            if isinstance(content, str):
                parts.append(content)
            elif isinstance(content, list):
                parts.extend(
                    str(block.get("text") or "")
                    for block in content
                    if isinstance(block, dict)
                )
        return "\n\n".join(part for part in parts if part)

    def _payload(
        self,
        messages: Sequence[BaseMessage],
        *,
        tools: Sequence[Any] | None = None,
        tool_choice: Any = None,
        max_tokens: int | None = None,
        stream: bool = False,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "model": self.model_name,
            "input": self._build_input(messages),
            "max_output_tokens": int(max_tokens or self.max_tokens),
            "store": bool(self.store),
        }
        instructions = self._instructions(messages)
        if instructions:
            payload["instructions"] = instructions
        effort = _REASONING_EFFORT.get(str(self.reasoning_effort or "").strip().lower())
        # Reasoning models reject sampling parameters; only send temperature for plain chat.
        if self.temperature is not None and not effort:
            payload["temperature"] = float(self.temperature)
        if effort:
            payload["reasoning"] = {"effort": effort, "summary": "auto"}
            # Needed to replay reasoning items when the response is not stored server-side.
            payload["include"] = ["reasoning.encrypted_content"]
        if tools:
            payload["tools"] = self._convert_tools(tools)
            choice = self._tool_choice(tool_choice)
            if choice is not None:
                payload["tool_choice"] = choice
        if stream:
            payload["stream"] = True
        return payload

    @staticmethod
    def _convert_tools(tools: Sequence[Any]) -> list[dict[str, Any]]:
        converted: list[dict[str, Any]] = []
        for tool in tools:
            spec = convert_to_openai_tool(tool)
            function = spec.get("function") or {}
            name = str(function.get("name") or spec.get("name") or "")
            if not name:
                continue
            converted.append(
                {
                    "type": "function",
                    "name": name,
                    "description": str(function.get("description") or ""),
                    "parameters": function.get("parameters")
                    or {"type": "object", "properties": {}},
                    "strict": False,
                }
            )
        return converted

    @staticmethod
    def _tool_choice(choice: Any) -> Any:
        if choice in (None, "", "auto"):
            return None
        if choice in {"any", "required"}:
            return "required"
        if choice == "none":
            return "none"
        if isinstance(choice, str):
            return {"type": "function", "name": choice}
        if isinstance(choice, dict):
            name = (choice.get("function") or {}).get("name") or choice.get("name")
            if name:
                return {"type": "function", "name": str(name)}
        return None

    # ---- response ----
    @staticmethod
    def _usage(usage: dict[str, Any]) -> dict[str, Any]:
        prompt = int(usage.get("input_tokens") or 0)
        output = int(usage.get("output_tokens") or 0)
        total = int(usage.get("total_tokens") or prompt + output)
        metadata: dict[str, Any] = {
            "input_tokens": prompt,
            "output_tokens": output,
            "total_tokens": total,
        }
        input_details = usage.get("input_tokens_details")
        if isinstance(input_details, dict) and "cached_tokens" in input_details:
            metadata["input_token_details"] = {
                "cache_read": int(input_details.get("cached_tokens") or 0)
            }
        output_details = usage.get("output_tokens_details")
        if isinstance(output_details, dict) and output_details.get("reasoning_tokens") is not None:
            metadata["output_token_details"] = {
                "reasoning": int(output_details.get("reasoning_tokens") or 0)
            }
        return metadata

    @staticmethod
    def _reasoning_items(output: Any) -> list[dict[str, Any]]:
        items: list[dict[str, Any]] = []
        if not isinstance(output, list):
            return items
        for item in output:
            if isinstance(item, dict) and item.get("type") == "reasoning":
                items.append(item)
        return items

    def _result(self, data: dict[str, Any]) -> ChatResult:
        text_parts: list[str] = []
        tool_calls: list[dict[str, Any]] = []
        for item in data.get("output") or []:
            if not isinstance(item, dict):
                continue
            kind = item.get("type")
            if kind == "message":
                for part in item.get("content") or []:
                    if isinstance(part, dict) and part.get("type") == "output_text":
                        text_parts.append(str(part.get("text") or ""))
            elif kind == "function_call":
                try:
                    args = json.loads(item.get("arguments") or "{}")
                except ValueError:
                    args = {}
                tool_calls.append(
                    {
                        "name": str(item.get("name") or ""),
                        "args": args if isinstance(args, dict) else {},
                        "id": str(item.get("call_id") or item.get("id") or ""),
                        "type": "tool_call",
                    }
                )
        message = AIMessage(
            content="".join(text_parts),
            tool_calls=tool_calls,
            usage_metadata=self._usage(data.get("usage") or {}),
            response_metadata={
                "status": data.get("status"),
                "response_id": data.get("id"),
            },
            additional_kwargs=self._reasoning_kwargs(data.get("output")),
        )
        return ChatResult(generations=[ChatGeneration(message=message)])

    def _reasoning_kwargs(self, output: Any) -> dict[str, Any]:
        if self.reasoning_effort == "none":
            return {}
        items = self._reasoning_items(output)
        texts: list[str] = []
        for item in items:
            for part in item.get("summary") or []:
                if isinstance(part, dict) and part.get("text"):
                    texts.append(str(part["text"]))
        kwargs: dict[str, Any] = {"responses_items": items}
        if texts:
            kwargs["reasoning_content"] = "\n".join(texts)
        return kwargs

    @staticmethod
    def _error(response: httpx.Response) -> RuntimeError:
        try:
            body = response.json()
        except ValueError:
            body = {}
        detail = body.get("error") if isinstance(body, dict) else None
        message = ""
        if isinstance(detail, dict):
            message = str(detail.get("message") or "")
        if not message:
            message = response.text[:400]
        return RuntimeError(f"Responses API error ({response.status_code}): {message}")

    # ---- invocation ----
    def _generate(
        self,
        messages: list[BaseMessage],
        stop: list[str] | None = None,
        run_manager: CallbackManagerForLLMRun | None = None,
        **kwargs: Any,
    ) -> ChatResult:
        payload = self._payload(
            messages,
            tools=kwargs.get("tools"),
            tool_choice=kwargs.get("tool_choice"),
            max_tokens=kwargs.get("max_tokens"),
        )
        with httpx.Client(timeout=self.timeout) as client:
            response = client.post(
                _responses_url(self.base_url), headers=self._headers(), json=payload
            )
        if response.status_code >= 400:
            raise self._error(response)
        return self._result(response.json())

    def _stream(
        self,
        messages: list[BaseMessage],
        stop: list[str] | None = None,
        run_manager: CallbackManagerForLLMRun | None = None,
        **kwargs: Any,
    ) -> Iterator[ChatGenerationChunk]:
        payload = self._payload(
            messages,
            tools=kwargs.get("tools"),
            tool_choice=kwargs.get("tool_choice"),
            max_tokens=kwargs.get("max_tokens"),
            stream=True,
        )
        tool_state: dict[int, dict[str, Any]] = {}
        emitted_tools: set[int] = set()
        reasoning_items: list[dict[str, Any]] = []
        with httpx.Client(timeout=self.timeout) as client:
            with client.stream(
                "POST", _responses_url(self.base_url), headers=self._headers(), json=payload
            ) as response:
                if response.status_code >= 400:
                    response.read()
                    raise self._error(response)
                for line in response.iter_lines():
                    if not line or not line.startswith("data:"):
                        continue
                    raw = line[5:].strip()
                    if not raw or raw == "[DONE]":
                        continue
                    try:
                        event = json.loads(raw)
                    except ValueError:
                        continue
                    kind = event.get("type")
                    if kind == "response.output_text.delta":
                        text = str(event.get("delta") or "")
                        if text:
                            yield ChatGenerationChunk(message=AIMessageChunk(content=text))
                    elif kind == "response.reasoning_summary_text.delta":
                        thought = str(event.get("delta") or "")
                        if thought:
                            yield ChatGenerationChunk(
                                message=AIMessageChunk(
                                    content="",
                                    additional_kwargs={"reasoning_content": thought},
                                )
                            )
                    elif kind == "response.output_item.added":
                        item = event.get("item") or {}
                        if item.get("type") == "function_call":
                            index = int(event.get("output_index") or 0)
                            tool_state[index] = {
                                "id": str(item.get("call_id") or item.get("id") or ""),
                                "name": str(item.get("name") or ""),
                                "args": "",
                                "index": index,
                            }
                    elif kind == "response.function_call_arguments.delta":
                        index = int(event.get("output_index") or 0)
                        state = tool_state.get(index)
                        if state is not None:
                            state["args"] += str(event.get("delta") or "")
                    elif kind == "response.function_call_arguments.done":
                        index = int(event.get("output_index") or 0)
                        state = tool_state.get(index)
                        if state is not None and index not in emitted_tools:
                            emitted_tools.add(index)
                            yield ChatGenerationChunk(
                                message=AIMessageChunk(
                                    content="",
                                    tool_call_chunks=[
                                        {
                                            "name": state["name"],
                                            "args": state["args"],
                                            "id": state["id"],
                                            "index": state["index"],
                                        }
                                    ],
                                )
                            )
                    elif kind == "response.output_item.done":
                        item = event.get("item") or {}
                        if item.get("type") == "function_call":
                            index = int(event.get("output_index") or 0)
                            state = tool_state.get(index)
                            if state is not None:
                                # Some providers send the complete arguments only on
                                # this event and omit the per-delta stream.
                                if not state["args"] and item.get("arguments"):
                                    state["args"] = str(item.get("arguments"))
                                if not state["id"] and item.get("call_id"):
                                    state["id"] = str(item.get("call_id"))
                                if not state["name"] and item.get("name"):
                                    state["name"] = str(item.get("name"))
                            if state is not None and index not in emitted_tools:
                                emitted_tools.add(index)
                                yield ChatGenerationChunk(
                                    message=AIMessageChunk(
                                        content="",
                                        tool_call_chunks=[
                                            {
                                                "name": state["name"],
                                                "args": state["args"],
                                                "id": state["id"],
                                                "index": state["index"],
                                            }
                                        ],
                                    )
                                )
                        elif item.get("type") == "reasoning":
                            reasoning_items.append(item)
                    elif kind in {"response.completed", "response.incomplete"}:
                        result = event.get("response") or {}
                        usage = result.get("usage") or {}
                        metadata = self._usage(usage) if usage else {}
                        for item in result.get("output") or []:
                            if isinstance(item, dict) and item.get("type") == "reasoning":
                                if item not in reasoning_items:
                                    reasoning_items.append(item)
                        extra: dict[str, Any] = {}
                        if reasoning_items and self.reasoning_effort != "none":
                            extra["responses_items"] = reasoning_items
                        chunk_payload: dict[str, Any] = {
                            "content": "",
                            "additional_kwargs": extra,
                        }
                        if metadata:
                            chunk_payload["usage_metadata"] = metadata
                        yield ChatGenerationChunk(message=AIMessageChunk(**chunk_payload))
                    elif kind in {"response.failed", "error"}:
                        detail = event.get("response") or event
                        error = detail.get("error") if isinstance(detail, dict) else None
                        message = ""
                        if isinstance(error, dict):
                            message = str(error.get("message") or "")
                        raise RuntimeError(
                            f"Responses API error: {message or detail.get('message') or kind}"
                        )
