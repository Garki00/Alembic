# tools/questions.py
"""Question tool and terminal question channel.

Use a question when information is needed to continue; the answer is free text or
one of the offered options, unlike an approval whose answer is once / always / deny.
The tool waits synchronously on the tool thread; the web UI delivers events and
answers through the ``web.questions`` relay, while the CLI reads terminal input.

Two channel modes share the tool:

- ``blocking`` (default): the wait has no deadline; the tool returns when the user
  answers or the conversation is interrupted.
- ``timed``: the foreground wait has a default deadline (``QUESTION_TIMEOUT``) that
  the model may override per call, and ``-1`` waits indefinitely. When the deadline
  expires the call returns a pending notice, the question stays answerable, and a
  late answer arrives as a new user message.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Callable
from uuid import uuid4

from langchain.tools import tool

from config.settings import settings
from tools.context import ToolContext
from tools.errors import tool_error
from tools.spec import ToolSpec

MAX_OPTIONS = 6


class QuestionCancelled(Exception):
    """The user interrupted the answer (terminal EOF / Ctrl-C, or the web stream closed)."""


class PendingAnswer:
    """Marker returned by a timed channel when the wait expired but a late answer is still possible."""


#: Returned by an asker whose foreground wait expired while the question stays answerable.
QUESTION_PENDING = PendingAnswer()


@dataclass(frozen=True)
class Question:
    """One pending question, directly serializable to an SSE event."""

    id: str
    question: str
    options: tuple[str, ...] = ()
    allow_free_text: bool = True
    session_id: str = "default"
    #: Foreground wait in seconds; ``None`` waits indefinitely.
    timeout: float | None = None

    def as_event(self) -> dict:
        return {
            "id": self.id,
            "question": self.question,
            "options": list(self.options),
            "allow_free_text": self.allow_free_text,
            "timed": self.timeout is not None,
        }


#: Question channel: returns the user's answer, ``None`` when no answer will arrive
#: (blocking timeout / stream closed), or :data:`QUESTION_PENDING` when a timed wait
#: expired but the question remains answerable.
Asker = Callable[[Question], "str | None | PendingAnswer"]


def console_asker(question: Question) -> str | None:
    """Ask on the command line: print the question and options, then read one input line."""
    print("\n[需要你的输入]")
    print(question.question)
    for index, option in enumerate(question.options, 1):
        print(f"  {index}. {option}")
    prompt = "选择序号或直接输入回答："
    try:
        raw = input(prompt).strip()
    except (EOFError, KeyboardInterrupt) as exc:
        raise QuestionCancelled("The user interrupted the answer.") from exc

    if raw and raw.isdigit() and question.options:
        index = int(raw)
        if 1 <= index <= len(question.options):
            return question.options[index - 1]
    return raw


def _clean_options(options: list[str] | tuple[str, ...]) -> tuple[str, ...]:
    cleaned: list[str] = []
    seen: set[str] = set()
    for item in options or ():
        text = str(item).strip()
        if not text or text in seen:
            continue
        cleaned.append(text)
        seen.add(text)
    return tuple(cleaned)


def _resolve_timeout(value: int) -> float | None:
    """Turn the model-facing timeout into seconds; ``-1`` means no deadline."""
    return None if value == -1 else float(value)


def _pending_notice(question_id: str) -> str:
    """Model-facing result of a timed wait that expired while the question stays open."""
    return (
        "No answer arrived before the timeout for question "
        f"{question_id}. The question remains pending and the user can still answer; "
        "that reply will arrive as a new user message. Continue with independent work "
        "and do not treat this as permission."
    )


def _ask(
    ctx: ToolContext,
    *,
    question: str,
    options: list[str] | None,
    allow_free_text: bool,
    timeout: float | None,
) -> str:
    """Validate one question, wait on the channel, and render the model-facing result."""
    text = (question or "").strip()
    if not text:
        return tool_error("empty_question", "question must not be empty.")
    if ctx.asker is None:
        return tool_error(
            "no_ask_channel",
            "No question channel is available, so the tool cannot wait for the user's answer.",
            hint=(
                "Continue with the information you have; if something truly cannot be "
                "decided, state in your reply what the user needs to provide."
            ),
        )

    cleaned = _clean_options(options or ())
    if len(cleaned) > MAX_OPTIONS:
        return tool_error(
            "too_many_options",
            f"At most {MAX_OPTIONS} options are allowed; {len(cleaned)} were provided.",
            hint=(
                "Merge or remove options and ask again; do not assume the user can see "
                "truncated options."
            ),
        )
    if not cleaned and not allow_free_text:
        return tool_error(
            "no_options",
            "When allow_free_text=False, at least one option is required.",
        )

    request = Question(
        id=f"q-{uuid4().hex[:10]}",
        question=text,
        options=cleaned,
        allow_free_text=bool(allow_free_text),
        session_id=ctx.session_id,
        timeout=timeout,
    )
    try:
        answer = ctx.asker(request)
    except QuestionCancelled:
        return tool_error(
            "question_cancelled",
            "The conversation was interrupted while waiting, and the user did not answer.",
            hint=(
                "Do not repeat the same question verbatim; continue with read-only work, "
                "or leave the question in your reply."
            ),
        )
    except Exception as exc:  # a channel failure must not break the whole turn
        return tool_error("question_failed", f"Question channel failed: {exc}.")

    if answer is QUESTION_PENDING:
        return _pending_notice(request.id)
    if answer is None:
        return tool_error(
            "question_timeout",
            "Timed out waiting for the user to answer; no answer was received.",
            hint=(
                "Do not retry verbatim; proceed with the most reasonable assumption and "
                "state it in your reply."
            ),
        )
    answer = str(answer).strip()
    return f"User answer: {answer}" if answer else "User answer: (empty)"


def build_question_tools(ctx: ToolContext) -> list:
    """Build the question tool in the mode selected by ``QUESTION_MODE``."""
    if (settings.question_mode or "blocking").strip().lower() == "timed":
        default_timeout = int(settings.question_timeout)
        default_text = "no deadline" if default_timeout == -1 else f"{default_timeout} seconds"
        timed_description = (
            "Ask the user a question and wait for the answer; use it for information that "
            "cannot be confirmed from the workspace. A timeout does not skip the question: "
            "the call returns a pending notice, the user can still answer, and that answer "
            "arrives as a new user message. "
            f"The configured default wait is {default_text}; -1 waits indefinitely."
        )

        @tool("ask_user_question", description=timed_description)
        def ask_user_question(
            question: str,
            options: list[str] = [],
            allow_free_text: bool = True,
            timeout: int | None = None,
        ) -> str:
            """Ask the user a question and wait for the answer.

            Args:
                question: The question to ask the user; keep it to one clear sentence.
                options: Optional choices (at most 6) the user can click, and free text is allowed as well.
                allow_free_text: Whether the user may type text outside the options.
                timeout: Wait seconds for the answer. Omit to use the configured default;
                    pass -1 to wait indefinitely.

            Returns:
                The user's answer, a pending notice after the deadline, or an ``Error:``
                string for invalid input, cancellation, or a missing channel.
            """
            value = default_timeout if timeout is None else timeout
            if not isinstance(value, int) or value == 0 or value < -1:
                return tool_error(
                    "bad_question_timeout",
                    "timeout must be -1 or a positive integer number of seconds.",
                )
            return _ask(
                ctx,
                question=question,
                options=options,
                allow_free_text=allow_free_text,
                timeout=_resolve_timeout(value),
            )

        return [ask_user_question]

    @tool
    def ask_user_question(
        question: str,
        options: list[str] = [],
        allow_free_text: bool = True,
    ) -> str:
        """Ask the user a question and wait for the answer; use it for information that cannot be confirmed from the workspace.

        Use it only when a user decision is genuinely required: the goal is
        ambiguous, there is a choice between approaches, or a parameter is missing
        that only the user knows. Do not use it to confirm facts you can look up.

        Args:
            question: The question to ask the user; keep it to one clear sentence.
            options: Optional choices (at most 6) the user can click, and free text is allowed as well.
            allow_free_text: Whether the user may type text outside the options.

        Returns:
            The user's answer as text; returns ``Error:`` when the conversation is
            interrupted or when no question channel is available.
        """
        return _ask(
            ctx,
            question=question,
            options=options,
            allow_free_text=allow_free_text,
            timeout=None,
        )

    return [ask_user_question]


TOOL_ENTRIES: tuple[ToolSpec, ...] = (
    ToolSpec(
        name="ask_user_question",
        label="向用户提问",
        description="向用户提问并等待回答",
        tool_names=("ask_user_question",),
        builder=lambda _config, ctx: build_question_tools(ctx),
        capability={
            "read_only": True,
            "side_effect_scope": "session",
            "risk_level": "low",
            "permission_name": "session",
        },
    ),
)
