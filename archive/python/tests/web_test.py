"""API tests for the web workspace backend (using FastAPI TestClient, no real model calls)."""

import json
import shutil
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch
from uuid import uuid4

import httpx
from fastapi.testclient import TestClient
from langchain.agents import create_agent
from langchain_core.language_models.fake_chat_models import FakeMessagesListChatModel
from langchain_core.messages import AIMessage, AIMessageChunk, HumanMessage, SystemMessage, ToolMessage

from agents.agent import build_middleware
from agents.anthropic_messages import ChatAnthropicMessages
from agents.context import SessionMeta
from config.settings import settings
from web.server import create_app


def make_tempdir(prefix: str = "web_") -> Path:
    """Temporary directory inside the project (the system temp directory is unwritable in the sandbox)."""
    root = Path(__file__).resolve().parents[1] / ".tmp" / "tests"
    root.mkdir(parents=True, exist_ok=True)
    path = root / f"{prefix}{uuid4().hex[:12]}"
    path.mkdir()
    return path


class StubAgent:
    def invoke(self, payload):
        messages = list(payload["messages"])
        return {"messages": [*messages, AIMessage(content="这是回答")]}


class StubStreamAgent:
    def stream(self, payload, stream_mode=None):
        messages = list(payload["messages"])
        yield ("messages", (AIMessageChunk(content="你"), None))
        yield ("messages", (AIMessageChunk(content="好"), None))
        yield ("values", {"messages": [*messages, AIMessage(content="你好")]})


class StubCacheStreamAgent:
    """Streams one answer whose provider usage reports a prompt-cache hit."""

    def stream(self, payload, stream_mode=None):
        messages = list(payload["messages"])
        ai = AIMessage(
            content="好了",
            usage_metadata={
                "input_tokens": 1000,
                "output_tokens": 20,
                "total_tokens": 1020,
                "input_token_details": {"cache_read": 900},
            },
        )
        yield ("values", {"messages": [*messages, ai]})


class StubThoughtStreamAgent:
    emits_thought_events = True

    def stream(self, payload, stream_mode=None):
        messages = list(payload["messages"])
        yield (
            "thought",
            {"id": "reasoning-1", "text": "先检查", "append": True},
        )
        yield (
            "thought",
            {"id": "reasoning-1", "text": "项目结构。", "append": True},
        )
        yield ("messages", (AIMessageChunk(content="完成"), None))
        yield ("values", {"messages": [*messages, AIMessage(content="完成")]})


def stub_factory(model_cfg, enabled_tools, workspace, **kwargs):
    return StubStreamAgent(), None


class WebWorkspaceTest(unittest.TestCase):
    def setUp(self):
        self.tmp = make_tempdir()
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        self.env = patch.dict("os.environ", {"DEEPSEEK_API_KEY": "", "MODEL_NAME": ""})
        self.env.start()
        self.addCleanup(self.env.stop)
        self.app = create_app(
            data_dir=self.tmp / "data",
            memory_dir=self.tmp / "memory",
            runtime_factory=stub_factory,
        )
        self.client = TestClient(self.app)

    # ---- 基础 ----
    def test_root_returns_api_info(self):
        """After frontend/backend separation, / only reports the API location and no longer returns an HTML page."""
        response = self.client.get("/")
        self.assertEqual(response.status_code, 200)
        payload = response.json()
        self.assertEqual(payload["name"], "ALEMBIC API")
        self.assertEqual(payload["api"], "/api")
        self.assertIn("frontend", payload)
        self.assertEqual(self.client.get("/static/app.js").status_code, 404)

    def test_cors_preflight_allows_frontend_origin(self):
        response = self.client.options(
            "/api/chat",
            headers={
                "Origin": "http://127.0.0.1:5173",
                "Access-Control-Request-Method": "POST",
                "Access-Control-Request-Headers": "content-type",
            },
        )
        self.assertEqual(response.status_code, 200)
        self.assertEqual(
            response.headers["access-control-allow-origin"], "http://127.0.0.1:5173"
        )

    def test_bootstrap_contains_defaults(self):
        from tools.registry import TOOL_SPECS

        data = self.client.get("/api/bootstrap").json()
        # 新设备不再自动生成默认供应商/工作区：等初始化向导与用户选择
        self.assertEqual(data["providers"], [])
        self.assertEqual(data["active_provider_id"], "")
        self.assertEqual(data["active_model_id"], "")
        self.assertIsNone(data["active_model"])
        self.assertTrue(data["needs_setup"])
        # 期望值从注册表派生：新增工具不需要改这条断言
        self.assertEqual({tool["name"] for tool in data["tools"]}, set(TOOL_SPECS))
        self.assertEqual(data["workspaces"], [])
        self.assertEqual(data["active_workspace_id"], "")

    def test_first_run_is_true_only_until_the_config_file_exists(self):
        # 第一次关闭前没有任何配置文件：初始化向导应当出现
        self.assertTrue(self.client.get("/api/bootstrap").json()["first_run"])
        # bootstrap 会把默认配置落盘，此后即使还没有可用供应商，也不再算首次启动
        self.assertTrue((self.tmp / "data" / "models.json").exists())
        data = self.client.get("/api/bootstrap").json()
        self.assertFalse(data["first_run"])
        self.assertTrue(data["needs_setup"])

    def test_tools_enabled_by_default(self):
        data = self.client.get("/api/bootstrap").json()
        states = {tool["name"]: tool["enabled"] for tool in data["tools"]}
        # 审批机制上线后，命令执行默认开启（执行前仍需确认）
        self.assertTrue(states["run_command"])
        from tools.registry import LEGACY_TOOL_GROUPS
        for group, members in LEGACY_TOOL_GROUPS.items():
            self.assertNotIn(group, states)
            for name in members:
                self.assertTrue(states[name], name)
        # 实时天气需要用户自己的凭据与 API Host，不再默认开启
        self.assertFalse(states["get_weather"])
        for name in ("read_document", "fetch_url", "todo_write", "ask_user_question",
                     "start_process", "stop_process", "list_processes", "read_process_logs", "wait_process"):
            self.assertTrue(states[name], name)

    def create_provider(self) -> dict:
        """Prepares a usable provider for chat tests that need a model."""
        return self.client.post("/api/providers", json={
            "provider": "openai",
            "name": "测试供应商",
            "base_url": "https://example.test/v1",
            "api_key": "sk-test-1234",
            "models": [
                {"model": "gpt-test", "name": "GPT Test", "thinking": "high"},
            ],
        }).json()["provider"]

    def create_workspace(self) -> dict:
        """Prepares a directory for chat tests that need a workspace."""
        return self.client.post("/api/workspaces", json={"path": str(self.tmp)}).json()["workspace"]

    def test_needs_setup_turns_false_after_provider_is_saved(self):
        self.assertTrue(self.client.get("/api/bootstrap").json()["needs_setup"])
        self.create_provider()
        data = self.client.get("/api/bootstrap").json()
        self.assertFalse(data["needs_setup"])
        # 保存供应商之后不再是首次启动，向导不会再弹出来
        self.assertFalse(data["first_run"])
        self.assertTrue(data["active_provider_id"])
        self.assertTrue(data["active_model_id"])

    def test_bootstrap_persists_new_tool_entries(self):
        """After upgrading to a new version, data/tools.json should gain new entries without losing old config."""
        self.client.put("/api/tools/get_weather", json={"config": {"QWEATHER_PROJECT_ID": "keep-me"}})
        self.client.get("/api/bootstrap")

        saved = json.loads((self.tmp / "data" / "tools.json").read_text(encoding="utf-8"))
        self.assertIn("read_file", saved["tools"])
        self.assertNotIn("file_read", saved["tools"])
        self.assertTrue(saved["tools"]["run_command"]["enabled"])
        self.assertEqual(saved.get("version"), 4)
        self.assertEqual(saved["tools"]["get_weather"]["config"]["QWEATHER_PROJECT_ID"], "keep-me")

    # ---- 供应商与模型 ----
    def test_provider_crud_models_and_key_masking(self):
        created = self.client.post("/api/providers", json={
            "provider": "openai",
            "name": "OpenAI 兼容",
            "base_url": "https://example.com/v1",
            "api_key": "sk-test-1234",
            "models": [
                {
                    "model": "gpt-test",
                    "name": "GPT Test",
                    "thinking": "high",
                    "thinking_levels": ["none", "high"],
                    "temperature": 0.3,
                },
            ],
        }).json()["provider"]
        self.assertTrue(created["api_key_set"])
        self.assertEqual(created["api_key_hint"], "••••1234")
        self.assertNotIn("api_key", created)
        self.assertEqual(len(created["models"]), 1)
        self.assertEqual(created["models"][0]["thinking"], "high")
        self.assertEqual(created["models"][0]["thinking_levels"], ["none", "high"])

        providers = self.client.get("/api/providers").json()["providers"]
        self.assertIn("gpt-test", [item["model"] for item in providers[0]["models"]])

        # 更新时不传 key，旧 key 应保留；模型列表整体更新
        updated = self.client.post("/api/providers", json={
            "id": created["id"],
            "provider": "openai",
            "name": "改名",
            "base_url": "https://example.com/v1",
            "models": [
                {"id": created["models"][0]["id"], "model": "gpt-test", "name": "GPT Test"},
                {"model": "gpt-2", "name": "GPT 2", "thinking": "max"},
            ],
        }).json()["provider"]
        self.assertEqual(updated["name"], "改名")
        self.assertTrue(updated["api_key_set"])
        self.assertEqual([item["model"] for item in updated["models"]], ["gpt-test", "gpt-2"])

        second = next(item for item in updated["models"] if item["model"] == "gpt-2")
        activated = self.client.post(
            f"/api/providers/{created['id']}/activate",
            json={"model_id": second["id"]},
        ).json()
        self.assertEqual(activated["active_model_id"], second["id"])
        self.assertEqual(activated["active_model"]["thinking"], "max")

        changed = self.client.patch(
            f"/api/providers/{created['id']}/models/{second['id']}/thinking",
            json={"thinking": "low"},
        ).json()
        self.assertEqual(changed["active_model"]["thinking"], "low")
        self.assertEqual(changed["active_model"]["thinking_levels"], ["low", "high", "max"])

        self.client.delete(f"/api/providers/{created['id']}")
        self.assertEqual(self.client.get("/api/providers").json()["providers"], [])

    def test_provider_requires_base_url_key_and_models(self):
        self.assertEqual(self.client.post("/api/providers", json={
            "provider": "custom", "base_url": "", "api_key": "sk-test",
            "models": [{"model": "m"}],
        }).status_code, 400)
        self.assertEqual(self.client.post("/api/providers", json={
            "provider": "custom", "base_url": "https://example.test/v1", "models": [{"model": "m"}],
        }).status_code, 400)
        self.assertEqual(self.client.post("/api/providers", json={
            "provider": "custom", "base_url": "https://example.test/v1",
            "api_key": "sk-test", "models": [{"model": ""}],
        }).status_code, 400)

    # ---- 工具 ----
    def test_tool_toggle_and_config(self):
        data = self.client.put("/api/tools/get_weather", json={
            "enabled": False,
            "config": {"QWEATHER_PROJECT_ID": "proj-123"},
        }).json()
        weather = next(tool for tool in data["tools"] if tool["name"] == "get_weather")
        self.assertFalse(weather["enabled"])
        project = next(field for field in weather["fields"] if field["key"] == "QWEATHER_PROJECT_ID")
        self.assertEqual(project["value"], "proj-123")

    def test_clear_secret_requires_explicit_request(self):
        """Empty means "keep unchanged", so clearing a secret requires an explicit clear request."""
        self.client.put("/api/tools/get_weather", json={"config": {"QWEATHER_KEY_ID": "test-key-id"}})
        self.client.put("/api/tools/get_weather", json={"clear": ["QWEATHER_KEY_ID"]})

        weather = next(
            tool for tool in self.client.get("/api/tools").json()["tools"]
            if tool["name"] == "get_weather"
        )
        fields = {field["key"]: field for field in weather["fields"]}
        self.assertFalse(fields["QWEATHER_KEY_ID"]["value_set"])
        self.assertEqual(self.app.state.tools.state()["get_weather"]["config"]["QWEATHER_KEY_ID"], "")

    def test_clear_ignores_unknown_keys(self):
        self.client.put("/api/tools/get_weather", json={"config": {"QWEATHER_KEY_ID": "keep"}})
        self.client.put("/api/tools/get_weather", json={"clear": ["NOT_A_FIELD"]})
        self.assertEqual(
            self.app.state.tools.state()["get_weather"]["config"]["QWEATHER_KEY_ID"], "keep"
        )

    def test_unknown_tool_returns_404(self):
        self.assertEqual(self.client.put("/api/tools/nope", json={"enabled": True}).status_code, 404)

    def test_secret_fields_are_masked_and_empty_save_keeps_value(self):
        pem = "-----BEGIN PRIVATE KEY-----\nABC\n-----END PRIVATE KEY-----"
        self.client.put("/api/tools/get_weather", json={
            "config": {"QWEATHER_KEY_ID": "test-key-id", "QWEATHER_PRIVATE_KEY": pem},
        })

        weather = next(
            tool for tool in self.client.get("/api/tools").json()["tools"]
            if tool["name"] == "get_weather"
        )
        fields = {field["key"]: field for field in weather["fields"]}

        # 密钥不回显，只给掩码提示
        self.assertEqual(fields["QWEATHER_KEY_ID"]["value"], "")
        self.assertTrue(fields["QWEATHER_KEY_ID"]["value_set"])
        self.assertEqual(fields["QWEATHER_KEY_ID"]["hint"], "••••y-id")
        self.assertNotIn("PRIVATE KEY", json.dumps(weather, ensure_ascii=False))

        # 前端留空再保存（或回传掩码）不能把真实密钥清空
        self.client.put("/api/tools/get_weather", json={
            "config": {"QWEATHER_KEY_ID": "", "QWEATHER_PRIVATE_KEY": "••••"},
        })
        stored = self.app.state.tools.state()["get_weather"]["config"]
        self.assertEqual(stored["QWEATHER_KEY_ID"], "test-key-id")
        self.assertEqual(stored["QWEATHER_PRIVATE_KEY"], pem)

    # ---- 工作区 ----
    def test_workspace_add_rename_delete_and_browse(self):
        target = self.tmp / "project"
        (target / "sub" / "deep").mkdir(parents=True)

        created = self.client.post("/api/workspaces", json={"path": str(target)})
        self.assertEqual(created.status_code, 200)
        workspace = created.json()["workspace"]
        self.assertEqual(Path(workspace["path"]), target.resolve())
        self.assertEqual(workspace["name"], "project")
        self.assertEqual(created.json()["active_id"], workspace["id"])

        # 重复添加 / 不存在的目录
        self.assertEqual(self.client.post("/api/workspaces", json={"path": str(target)}).status_code, 400)
        self.assertEqual(self.client.post("/api/workspaces", json={"path": "Z:/nope"}).status_code, 400)

        listing = self.client.get("/api/workspaces/browse", params={"path": str(target)}).json()
        self.assertEqual([item["name"] for item in listing["dirs"]], ["sub"])

        renamed = self.client.patch(f"/api/workspaces/{workspace['id']}", json={"name": "我的项目"})
        self.assertEqual(renamed.status_code, 200)
        names = {item["id"]: item["name"] for item in renamed.json()["workspaces"]}
        self.assertEqual(names[workspace["id"]], "我的项目")

        deleted = self.client.delete(f"/api/workspaces/{workspace['id']}").json()
        self.assertNotIn(workspace["id"], [item["id"] for item in deleted["workspaces"]])

    def test_workspace_file_browser_api(self):
        self.create_workspace()
        (self.tmp / "README.md").write_text("# 标题\n\n正文", encoding="utf-8")
        (self.tmp / "binary.png").write_bytes(b"\x89PNG\r\n\x1a\n\x00\x00")

        listing = self.client.get("/api/workspace/files")
        self.assertEqual(listing.status_code, 200)
        paths = {item["path"] for item in listing.json()["entries"]}
        self.assertIn("README.md", paths)

        preview = self.client.get("/api/workspace/file", params={"path": "README.md"})
        self.assertEqual(preview.status_code, 200)
        self.assertEqual(preview.json()["kind"], "markdown")
        self.assertIn("# 标题", preview.json()["content"])

        image = self.client.get("/api/workspace/file", params={"path": "binary.png"})
        self.assertEqual(image.status_code, 200)
        self.assertTrue(image.json()["supported"])
        self.assertEqual(image.json()["kind"], "image")
        self.assertTrue(image.json()["content"].startswith("data:image/png;base64,"))

    def test_delete_workspace_removes_its_sessions(self):
        from agents.context import SessionMeta

        workspace = self.client.post("/api/workspaces", json={"path": str(self.tmp)}).json()["workspace"]
        store = self.app.state.sessions
        store.save(
            "on-workspace",
            [HumanMessage(content="你好")],
            SessionMeta("on-workspace", workspace_id=workspace["id"]),
        )
        self.assertTrue(store.path("on-workspace").exists())

        result = self.client.delete(f"/api/workspaces/{workspace['id']}").json()
        self.assertEqual(result["removed_sessions"], 1)
        self.assertFalse(store.path("on-workspace").exists())

    def test_bootstrap_restores_workspace_after_config_reset(self):
        """重置配置只删配置，会话还在：再启动时按会话记录的工作区路径把工作区补回来。"""
        from agents.context import SessionMeta

        workspace = self.client.post(
            "/api/workspaces", json={"path": str(self.tmp)}
        ).json()["workspace"]
        self.app.state.sessions.save(
            "chat-kept",
            [HumanMessage(content="你好")],
            SessionMeta(
                "chat-kept",
                workspace_id=workspace["id"],
                workspace_path=str(self.tmp),
            ),
        )
        # 模拟 scripts/reset-config.ps1：配置目录里的工作区文件没了，会话文件还在
        (self.tmp / "data" / "workspace.json").unlink()

        restarted = TestClient(create_app(
            data_dir=self.tmp / "data",
            memory_dir=self.tmp / "memory",
            runtime_factory=stub_factory,
        ))
        data = restarted.get("/api/bootstrap").json()
        self.assertEqual([item["id"] for item in data["workspaces"]], [workspace["id"]])
        self.assertEqual(data["workspaces"][0]["path"], str(self.tmp))
        self.assertEqual([item["id"] for item in data["sessions"]], ["chat-kept"])

    def test_restore_repoints_session_to_the_workspace_that_owns_its_path(self):
        """重置后又重新添加了同一个目录：旧会话直接并到新工作区，而不是再造一个。"""
        from agents.context import SessionMeta
        from web.server import _restore_workspaces_from_sessions

        workspace = self.client.post(
            "/api/workspaces", json={"path": str(self.tmp)}
        ).json()["workspace"]
        store = self.app.state.sessions
        store.save(
            "chat-old",
            [HumanMessage(content="你好")],
            SessionMeta("chat-old", workspace_id="ws-gone", workspace_path=str(self.tmp)),
        )

        recovered = _restore_workspaces_from_sessions(store, self.app.state.workspaces)

        self.assertEqual(recovered, 1)
        _messages, meta = store.load("chat-old")
        self.assertEqual(meta.workspace_id, workspace["id"])
        # 不会因为同一目录再多出一个工作区
        self.assertEqual(
            [item["id"] for item in self.client.get("/api/bootstrap").json()["workspaces"]],
            [workspace["id"]],
        )

    def test_restore_keeps_the_current_active_workspace(self):
        """恢复工作区只补列表，不该把用户当前选中的工作区改掉。"""
        from agents.context import SessionMeta
        from web.server import _restore_workspaces_from_sessions

        keep = self.tmp / "keep"
        keep.mkdir()
        first = self.client.post(
            "/api/workspaces", json={"path": str(keep)}
        ).json()["workspace"]
        orphan_dir = self.tmp / "orphan"
        orphan_dir.mkdir()
        store = self.app.state.sessions
        store.save(
            "chat-orphan",
            [HumanMessage(content="你好")],
            SessionMeta(
                "chat-orphan",
                workspace_id="ws-orphan",
                workspace_path=str(orphan_dir),
            ),
        )

        _restore_workspaces_from_sessions(store, self.app.state.workspaces)

        data = self.client.get("/api/bootstrap").json()
        self.assertEqual(len(data["workspaces"]), 2)
        self.assertEqual(data["active_workspace_id"], first["id"])

    def test_restore_skips_sessions_without_a_usable_path(self):
        from agents.context import SessionMeta
        from config.store import WorkspaceStore
        from web.server import _restore_workspaces_from_sessions

        store = self.app.state.sessions
        store.save(
            "chat-lost",
            [HumanMessage(content="你好")],
            SessionMeta("chat-lost", workspace_id="ws-gone", workspace_path=""),
        )
        store.save(
            "chat-missing-dir",
            [HumanMessage(content="你好")],
            SessionMeta(
                "chat-missing-dir",
                workspace_id="ws-gone-2",
                workspace_path=str(self.tmp / "no-such-dir"),
            ),
        )
        workspaces = WorkspaceStore(self.tmp / "data" / "restore.json")
        self.assertEqual(_restore_workspaces_from_sessions(store, workspaces), 0)
        self.assertEqual(workspaces.list(), [])

    # ---- 会话与对话 ----
    def test_chat_stream_events_and_history(self):
        self.create_provider()
        self.create_workspace()
        session = self.client.post("/api/sessions", json={}).json()["session"]
        payload = {"session_id": session["id"], "message": "你好"}

        events = []
        with self.client.stream("POST", "/api/chat", json=payload) as response:
            self.assertEqual(response.status_code, 200)
            buffer = ""
            for chunk in response.iter_text():
                buffer += chunk
                while "\n\n" in buffer:
                    raw, buffer = buffer.split("\n\n", 1)
                    event, data = "message", ""
                    for line in raw.splitlines():
                        if line.startswith("event:"):
                            event = line[6:].strip()
                        elif line.startswith("data:"):
                            data += line[5:].strip()
                    if data:
                        events.append((event, json.loads(data)))

        kinds = [kind for kind, _ in events]
        self.assertIn("meta", kinds)
        self.assertIn("delta", kinds)
        self.assertIn("done", kinds)
        done = dict(events)["done"]
        self.assertEqual(done["text"], "你好")

        sessions = self.client.get("/api/sessions").json()["sessions"]
        self.assertEqual(sessions[0]["id"], session["id"])
        self.assertEqual(sessions[0]["turns"], 1)
        self.assertEqual(sessions[0]["title"], "你好")

        history = self.client.get(f"/api/sessions/{session['id']}/messages").json()
        roles = [item["role"] for item in history["messages"]]
        self.assertEqual(roles, ["user", "assistant"])
        self.assertEqual(history["messages"][1]["content"], "你好")

    def test_chat_done_event_carries_cache_usage(self):
        """缓存读数要能到前端：done 事件带本轮 + 会话累计，历史接口带会话累计。"""
        self.create_provider()
        self.create_workspace()
        original = self.app.state.runtime_factory
        self.app.state.runtime_factory = lambda *args, **kwargs: (StubCacheStreamAgent(), None)
        try:
            session = self.client.post("/api/sessions", json={}).json()["session"]
            events = []
            with self.client.stream(
                "POST", "/api/chat",
                json={"session_id": session["id"], "message": "你好"},
            ) as response:
                buffer = ""
                for chunk in response.iter_text():
                    buffer += chunk
                    while "\n\n" in buffer:
                        raw, buffer = buffer.split("\n\n", 1)
                        event, data = "message", ""
                        for line in raw.splitlines():
                            if line.startswith("event:"):
                                event = line[6:].strip()
                            elif line.startswith("data:"):
                                data += line[5:].strip()
                        if data:
                            events.append((event, json.loads(data)))
            history = self.client.get(f"/api/sessions/{session['id']}/messages").json()
        finally:
            self.app.state.runtime_factory = original

        done = dict(events)["done"]
        self.assertEqual(done["usage"]["cache_read_tokens"], 900)
        self.assertEqual(done["usage"]["prompt_tokens"], 1000)
        self.assertAlmostEqual(done["usage"]["hit_rate"], 0.9)
        self.assertEqual(done["session_usage"]["cache_read_tokens"], 900)
        self.assertEqual(done["session_usage"]["requests"], 1)
        self.assertGreater(done["context_window"], 0)
        self.assertEqual(done["branch_through"], len(history["messages"]))
        self.assertEqual(history["usage"]["cache_read_tokens"], 900)
        self.assertEqual(history["context_window"], done["context_window"])

    def test_branch_at_reply_rebuilds_context_from_visible_prefix(self):
        store = self.app.state.sessions
        visible = [
            HumanMessage("第一问"),
            AIMessage("", tool_calls=[{"id": "call-1", "name": "read_file", "args": {}}]),
            ToolMessage("工具结果", tool_call_id="call-1"),
            AIMessage("第一答"),
            HumanMessage("后续问题"),
            AIMessage("后续回答"),
        ]
        meta = SessionMeta(
            "original", title="测试", workspace_id="workspace", turns=2,
            compactions=1, last_compaction_turn=1,
            compaction_log=[{"after_message": 5, "summary": "后续压缩"}],
        )
        store.save("original", [SystemMessage("包含后续信息的摘要"), *visible[4:]], meta, visible)

        response = self.client.post("/api/sessions/original/branch", json={"through_message": 4})
        self.assertEqual(response.status_code, 200, response.text)
        branch_id = response.json()["session"]["id"]
        messages, branch = store.load(branch_id)
        self.assertEqual(messages, visible[:4])
        self.assertEqual(store.load_display(branch_id), visible[:4])
        self.assertEqual(branch.workspace_id, "workspace")
        self.assertEqual(branch.turns, 1)
        self.assertEqual(branch.compactions, 0)
        self.assertEqual(branch.compaction_log, [])
        self.assertEqual(store.load_display("original"), visible)

    def test_branch_rejects_invalid_reply_and_keeps_full_copy_compatible(self):
        store = self.app.state.sessions
        messages = [HumanMessage("问题"), AIMessage("回答")]
        store.save("original", messages, SessionMeta("original", turns=1))

        for cutoff in (0, 1, 3, 1.5, True):
            with self.subTest(cutoff=cutoff):
                response = self.client.post("/api/sessions/original/branch", json={"through_message": cutoff})
                self.assertEqual(response.status_code, 422, response.text)
        self.assertEqual(len(store.list_sessions()), 1)
        response = self.client.post("/api/sessions/original/branch")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(store.load_display(response.json()["session"]["id"]), messages)

    def test_failed_stream_recovers_from_saved_tool_results_without_tools(self):
        self.create_provider()
        workspace = self.create_workspace()
        calls = []
        prompts = []

        class InterruptedAgent:
            def stream(self, payload, stream_mode=None):
                history = payload["messages"]
                call = AIMessage("", tool_calls=[{"id": "write-1", "name": "write_file", "args": {}}])
                result = ToolMessage("文件已保存", tool_call_id="write-1", name="write_file")
                yield ("values", {"messages": [*history, call, result]})
                yield ("messages", (AIMessageChunk(content="已完成第一步"), None))
                raise RuntimeError("upstream raw diagnostic")

        class RecoveryAgent:
            def stream(self, payload, stream_mode=None):
                history = payload["messages"]
                prompts.extend(history)
                yield ("values", {"messages": [*history, AIMessage("恢复后的回复")]})

        def factory(_model, enabled_tools, _workspace, **_kwargs):
            calls.append(set(enabled_tools))
            return (InterruptedAgent() if len(calls) == 1 else RecoveryAgent()), None

        self.app.state.runtime_factory = factory
        session_id = "recovery-demo"
        path = f"/api/sessions/{session_id}/messages"

        def events(response):
            self.assertEqual(response.status_code, 200, response.text)
            return {
                frame.splitlines()[0].removeprefix("event: "):
                json.loads(frame.splitlines()[1].removeprefix("data: "))
                for frame in response.text.strip().split("\n\n")
            }

        failed = events(self.client.post("/api/chat", json={
            "session_id": session_id, "workspace_id": workspace["id"], "message": "生成文件",
        }))["done"]
        self.assertTrue(failed["error"])
        self.assertEqual(failed["text"], "已完成第一步")
        self.assertNotIn("upstream raw diagnostic", str(failed))
        saved = self.client.get(path).json()["messages"]
        self.assertEqual(saved[-2]["content"], "文件已保存")
        self.assertEqual(saved[-1]["content"], "已完成第一步")
        self.assertEqual(saved[-1]["recovery_id"], failed["recovery_id"])
        self.assertEqual(saved[-1]["error"], failed["error"])

        recovery = {"session_id": session_id, "workspace_id": workspace["id"], "recovery_id": failed["recovery_id"]}
        resumed = events(self.client.post("/api/chat", json=recovery))["done"]
        self.assertEqual(resumed["text"], "恢复后的回复")
        self.assertEqual(calls[1], set())
        self.assertEqual(sum(isinstance(item, ToolMessage) for item in prompts), 1)
        self.assertEqual(sum(item.type == "human" and item.content.startswith("生成文件") for item in prompts), 1)
        saved = self.client.get(path).json()["messages"]
        self.assertTrue(saved[-2]["internal"])
        self.assertTrue(saved[-2]["recovery"])
        stale = self.client.post("/api/chat", json=recovery)
        self.assertEqual(stale.status_code, 409)

    def test_failure_before_first_token_saves_request_without_fake_reply(self):
        self.create_provider()
        workspace = self.create_workspace()

        class FailingAgent:
            def invoke(self, _payload):
                raise TimeoutError("raw upstream error must stay out of the reply")

        self.app.state.runtime_factory = lambda *args, **kwargs: (FailingAgent(), None)
        response = self.client.post("/api/chat", json={
            "session_id": "timeout-demo", "workspace_id": workspace["id"], "message": "检查项目",
        })
        frames = [item.splitlines() for item in response.text.strip().split("\n\n")]
        done = next(json.loads(lines[1][6:]) for lines in frames if lines[0] == "event: done")
        self.assertEqual(done["text"], "")
        self.assertEqual(done["error"], "模型响应超时。")
        history = self.client.get("/api/sessions/timeout-demo/messages").json()["messages"]
        self.assertEqual([item["role"] for item in history], ["user"])
        self.assertEqual(history[0]["content"], "检查项目")
        self.assertEqual(history[0]["recovery_id"], done["recovery_id"])

    def test_model_retry_reports_authentication_and_timeout_outside_reply(self):
        self.create_provider()
        workspace = self.create_workspace()
        authentication = ChatAnthropicMessages._error(httpx.Response(
            401, json={"error": {"message": "无效的令牌 (request id: private-diagnostic)"}},
        ))

        def factory(*args, **kwargs):
            middleware = build_middleware()
            middleware[0].initial_delay = 0
            return create_agent(FakeMessagesListChatModel(responses=[]), middleware=middleware), None

        self.app.state.runtime_factory = factory
        scenarios = (
            ("auth-error", authentication, "API 密钥无效", 1),
            ("timeout-error", httpx.ReadTimeout("private-diagnostic"), "模型响应超时", 2),
        )
        for session_id, exception, expected, attempts in scenarios:
            with self.subTest(session_id=session_id), patch.object(settings, "model_max_retries", 1):
                with patch.object(FakeMessagesListChatModel, "_generate", side_effect=exception) as generate:
                    response = self.client.post("/api/chat", json={
                        "session_id": session_id, "workspace_id": workspace["id"], "message": "检查项目",
                    })
                self.assertEqual(response.status_code, 200, response.text)
                frames = [item.splitlines() for item in response.text.strip().split("\n\n")]
                done = next(json.loads(lines[1][6:]) for lines in frames if lines[0] == "event: done")
                self.assertEqual(done["text"], "")
                self.assertIn(expected, done["error"])
                self.assertNotIn("private-diagnostic", response.text)
                self.assertNotIn("Model call failed", response.text)
                self.assertEqual(generate.call_count, attempts)

    def test_chat_stream_finishes_before_a_slow_title_request(self):
        """The title request runs after the turn is durable and the SSE stream is closed."""
        self.create_provider()
        self.create_workspace()
        entered = threading.Event()
        release = threading.Event()

        class TitleModel:
            def invoke(self, prompt):
                entered.set()
                release.wait(5)
                return AIMessage(content="延迟标题")

        class SlowSummarizer:
            replays_prefix = True

            def __init__(self) -> None:
                self.model = TitleModel()

        original = self.app.state.runtime_factory
        self.app.state.runtime_factory = lambda *args, **kwargs: (
            StubCacheStreamAgent(),
            SlowSummarizer(),
        )
        try:
            session = self.client.post("/api/sessions", json={}).json()["session"]
            started = time.monotonic()
            events: list[tuple[str, dict]] = []
            with self.client.stream(
                "POST",
                "/api/chat",
                json={"session_id": session["id"], "message": "你好"},
            ) as response:
                buffer = ""
                for chunk in response.iter_text():
                    buffer += chunk
                    while "\n\n" in buffer:
                        raw, buffer = buffer.split("\n\n", 1)
                        event, data = "message", ""
                        for line in raw.splitlines():
                            if line.startswith("event:"):
                                event = line[6:].strip()
                            elif line.startswith("data:"):
                                data += line[5:].strip()
                        if data:
                            events.append((event, json.loads(data)))
            elapsed = time.monotonic() - started

            self.assertIn("done", [kind for kind, _ in events])
            self.assertLess(elapsed, 3)
            self.assertTrue(entered.wait(2))
            history = self.client.get(
                f"/api/sessions/{session['id']}/messages"
            ).json()
            self.assertEqual(
                [item["role"] for item in history["messages"]],
                ["user", "assistant"],
            )

            release.set()
            deadline = time.monotonic() + 3
            title = ""
            while time.monotonic() < deadline:
                listed = self.client.get("/api/sessions").json()["sessions"]
                row = next(
                    (item for item in listed if item["id"] == session["id"]), None
                )
                if row is not None:
                    title = row["title"]
                    if title == "延迟标题":
                        break
                time.sleep(0.05)
            self.assertEqual(title, "延迟标题")
        finally:
            release.set()
            self.app.state.runtime_factory = original

    def test_chat_stream_exposes_thought_as_sse_event(self):
        """Thought content needed for work steps must arrive at the frontend as a standalone SSE event."""
        app = create_app(
            data_dir=self.tmp / "thought-data",
            memory_dir=self.tmp / "thought-memory",
            runtime_factory=lambda *args, **kwargs: (StubThoughtStreamAgent(), None),
        )
        client = TestClient(app)
        client.post("/api/providers", json={
            "provider": "openai",
            "name": "测试供应商",
            "base_url": "https://example.test/v1",
            "api_key": "sk-test-1234",
            "models": [{"model": "gpt-test", "thinking": "high"}],
        })
        client.post("/api/workspaces", json={"path": str(self.tmp)})

        with client.stream("POST", "/api/chat", json={"message": "检查项目"}) as response:
            body = "".join(response.iter_text())

        self.assertIn("event: thought", body)
        self.assertIn(
            json.dumps(
                {"id": "reasoning-1", "text": "先检查", "append": True},
                ensure_ascii=False,
            ),
            body,
        )
        self.assertIn(
            json.dumps(
                {"id": "reasoning-1", "text": "项目结构。", "append": True},
                ensure_ascii=False,
            ),
            body,
        )
        self.assertIn("event: done", body)

    def test_chat_accepts_null_session_id(self):
        """Sending a message directly in a workspace should create a session automatically rather than requiring a new-session click first."""
        self.create_provider()
        workspace = self.create_workspace()
        events: list[tuple[str, dict]] = []
        with self.client.stream("POST", "/api/chat", json={
            "session_id": None,
            "message": "你好",
        }) as response:
            self.assertEqual(response.status_code, 200)
            buffer = ""
            for chunk in response.iter_text():
                buffer += chunk
                while "\n\n" in buffer:
                    raw, buffer = buffer.split("\n\n", 1)
                    event, data = "message", ""
                    for line in raw.splitlines():
                        if line.startswith("event:"):
                            event = line[6:].strip()
                        elif line.startswith("data:"):
                            data += line[5:].strip()
                    if data:
                        events.append((event, json.loads(data)))
        kinds = [kind for kind, _ in events]
        self.assertIn("meta", kinds)
        self.assertIn("done", kinds)
        session_id = dict(events)["meta"]["session_id"]
        self.assertTrue(session_id)
        self.assertNotEqual(session_id, "default")
        listed = self.client.get("/api/sessions").json()["sessions"]
        created = next(item for item in listed if item["id"] == session_id)
        self.assertEqual(created["workspace_id"], workspace["id"])

    def test_chat_rejects_empty_message(self):
        session = self.client.post("/api/sessions", json={}).json()["session"]
        response = self.client.post("/api/chat", json={"session_id": session["id"], "message": " "})
        self.assertEqual(response.status_code, 400)

    def test_delete_session(self):
        session = self.client.post("/api/sessions", json={}).json()["session"]
        self.client.delete(f"/api/sessions/{session['id']}")
        self.assertEqual(self.client.get("/api/sessions").json()["sessions"], [])

    def test_chat_binds_session_to_workspace(self):
        self.create_provider()
        workspace = self.create_workspace()
        workspace_id = workspace["id"]
        session = self.client.post("/api/sessions", json={"workspace_id": workspace_id}).json()["session"]
        self.assertEqual(session["workspace_id"], workspace_id)

        with self.client.stream("POST", "/api/chat", json={
            "session_id": session["id"],
            "message": "你好",
            "workspace_id": workspace_id,
        }) as response:
            for _ in response.iter_text():
                pass

        listed = self.client.get("/api/sessions").json()["sessions"]
        self.assertEqual(listed[0]["workspace_id"], workspace_id)

    # ---- 从上游获取模型 ID ----
    def test_fetch_returns_upstream_models_without_writing(self):
        class FakeResponse:
            def raise_for_status(self):
                return None

            @staticmethod
            def json():
                return {"data": [{"id": "m-a"}, {"id": "m-b"}]}

        class FakeClient:
            def __init__(self, *args, **kwargs):
                pass

            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            @staticmethod
            def get(url, headers=None):
                return FakeResponse()

        provider = self.create_provider()
        body = {
            "provider_id": provider["id"],
            "base_url": "https://example.test/v1",
            "api_key": "",
            "provider": "openai",
        }
        with patch("web.server.httpx.Client", FakeClient):
            data = self.client.post("/api/providers/fetch", json=body).json()
        self.assertEqual(data["models"], ["m-a", "m-b"])
        # 获取只是返回候选列表，不写库
        providers = self.client.get("/api/providers").json()["providers"]
        self.assertEqual(len(providers), 1)
        self.assertEqual([item["model"] for item in providers[0]["models"]], ["gpt-test"])


class UpstreamMetadataTest(unittest.TestCase):
    def test_openrouter_style_metadata_is_extracted(self):
        from web.server import _upstream_model_metadata

        meta = _upstream_model_metadata({
            "id": "vendor/model",
            "context_length": 200000,
            "architecture": {"input_modalities": ["text", "image"]},
            "top_provider": {"max_completion_tokens": 64000},
            "supported_parameters": ["reasoning", "tools"],
        })
        self.assertEqual(meta["context_length"], 200000)
        self.assertEqual(meta["max_output_tokens"], 64000)
        self.assertTrue(meta["supports_images"])
        self.assertTrue(meta["supports_reasoning"])

    def test_plain_models_response_has_no_metadata(self):
        from web.server import _upstream_model_metadata

        self.assertEqual(_upstream_model_metadata({"id": "plain-model"}), {})


class CreateChatModelTest(unittest.TestCase):
    def test_thinking_level_maps_to_reasoning_effort(self):
        from config.store import ModelConfig
        from web.runtime import create_chat_model

        cfg = ModelConfig(
            id="m",
            name="m",
            provider="openai",
            model="gpt-test",
            base_url="https://example.test/v1",
            api_key="sk-test",
            thinking="high",
        )
        model = create_chat_model(cfg)
        self.assertEqual(model.reasoning_effort, "high")

        cfg.thinking = "none"
        self.assertIsNone(create_chat_model(cfg).reasoning_effort)

        cfg.thinking = "high"
        cfg.supports_reasoning = False
        self.assertIsNone(create_chat_model(cfg).reasoning_effort)

        cfg.supports_reasoning = True
        cfg.max_output_tokens = 4096
        self.assertEqual(create_chat_model(cfg).max_tokens, 4096)

    def test_streamed_usage_is_normalized(self):
        from config.store import ModelConfig
        from web.runtime import create_chat_model

        model = create_chat_model(
            ModelConfig(
                id="m",
                name="m",
                provider="siliconflow",
                model="Qwen/Qwen3.5-4B",
                base_url="https://api.siliconflow.cn/v1",
                api_key="sk-test",
            )
        )
        self.assertTrue(getattr(model, "_alembic_usage_stabilized", False))


if __name__ == "__main__":
    unittest.main()
