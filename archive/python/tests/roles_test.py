# tests/roles_test.py
"""Role definitions, private role sessions, and the role-play prompt."""

import shutil
import unittest
from pathlib import Path
from unittest.mock import patch
from uuid import uuid4

from fastapi.testclient import TestClient
from langchain_core.messages import AIMessage

from config.roles import RoleStore
from prompts.role import build_role_system_prompt
from web.server import create_app

PNG = (
    "data:image/png;base64,"
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X1ZkAAAAASUVORK5CYII="
)


def make_tempdir(prefix: str = "roles_") -> Path:
    root = Path(__file__).resolve().parents[1] / ".tmp" / "tests"
    root.mkdir(parents=True, exist_ok=True)
    path = root / f"{prefix}{uuid4().hex[:12]}"
    path.mkdir()
    return path


class RoleStoreTest(unittest.TestCase):
    def setUp(self) -> None:
        self.store = RoleStore(make_tempdir() / "roles.json")

    def test_create_update_delete(self) -> None:
        role = self.store.create(
            "艾拉",
            "一位谨慎的档案管理员。",
            [{"key": "职业", "value": "档案管理员"}],
            PNG,
        )
        self.assertEqual(role["name"], "艾拉")
        updated = self.store.update(role["id"], name="艾拉·V")
        self.assertEqual(updated["name"], "艾拉·V")
        self.assertEqual(updated["attributes"][0]["key"], "职业")
        self.store.delete(role["id"])
        self.assertEqual(self.store.state()["roles"], [])

    def test_required_fields_and_avatar_type(self) -> None:
        with self.assertRaises(ValueError):
            self.store.create("", "说明")
        with self.assertRaises(ValueError):
            self.store.create("角色", "   ")
        with self.assertRaises(ValueError):
            self.store.create("角色", "说明", [], "data:image/gif;base64,AAAA")
        with self.assertRaises(KeyError):
            self.store.update("r-missing", name="x")

    def test_role_prompt_contains_character_block(self) -> None:
        role = self.store.create(
            "艾拉",
            "她说话很轻。",
            [{"key": "年龄", "value": "27"}, {"key": "职业", "value": "档案管理员"}],
        )
        prompt = build_role_system_prompt(role)
        self.assertIn("## System Description", prompt)
        self.assertIn("## Output Conventions", prompt)
        self.assertIn("## Character Name", prompt)
        self.assertIn("艾拉", prompt)
        self.assertIn("**年龄**:27", prompt)
        self.assertIn("她说话很轻。", prompt)


class _Agent:
    def stream(self, payload, stream_mode=None):
        messages = list(payload["messages"])
        yield ("messages", (AIMessage(content=""), None))
        yield ("messages", (AIMessage(content="早上好"), None))
        yield ("values", {"messages": [*messages, AIMessage(content="早上好")]})


class RoleApiTest(unittest.TestCase):
    def setUp(self) -> None:
        self.root = make_tempdir()
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        env = patch.dict("os.environ", {"DEEPSEEK_API_KEY": "", "MODEL_NAME": ""})
        env.start()
        self.addCleanup(env.stop)
        self.calls: list[tuple[object, set[str], dict]] = []

        def factory(model_cfg, enabled_tools, workspace, **kwargs):
            self.calls.append((model_cfg, set(enabled_tools), kwargs))
            return _Agent(), None

        app = create_app(
            data_dir=self.root / "data",
            memory_dir=self.root / "memory",
            runtime_factory=factory,
        )
        self.client = TestClient(app)
        self.client.post(
            "/api/providers",
            json={
                "provider": "openai",
                "name": "测试供应商",
                "base_url": "https://example.test/v1",
                "api_key": "sk-test-1234",
                "models": [{"model": "gpt-test", "name": "GPT Test", "thinking": "high"}],
            },
        )

    def test_crud_and_session_isolation(self) -> None:
        created = self.client.post(
            "/api/roles",
            json={"name": "艾拉", "description": "档案管理员", "attributes": [], "avatar": ""},
        )
        self.assertEqual(created.status_code, 200)
        role = created.json()["roles"][0]
        self.assertEqual(self.client.get("/api/roles").json()["roles"][0]["name"], "艾拉")
        self.assertEqual(self.client.get(f"/api/roles/{role['id']}/sessions").json()["sessions"], [])

        with self.client.stream(
            "POST", "/api/role-chat", json={"role_id": role["id"], "message": "早上好"}
        ) as response:
            self.assertEqual(response.status_code, 200)
            body = "".join(response.iter_text())
        self.assertIn("event: meta", body)
        self.assertIn("event: done", body)

        sessions = self.client.get(f"/api/roles/{role['id']}/sessions").json()["sessions"]
        self.assertEqual(len(sessions), 1)
        session_id = sessions[0]["id"]
        history = self.client.get(
            f"/api/roles/{role['id']}/sessions/{session_id}/messages"
        ).json()
        self.assertEqual(history["messages"][0]["content"], "早上好")

        # Role mode passes a stable character prompt, only the time tools, and no thinking.
        model_cfg, enabled, kwargs = self.calls[-1]
        self.assertEqual(enabled, {"get_current_time", "list_timezones"})
        self.assertEqual(getattr(model_cfg, "thinking"), "none")
        self.assertIn("## Character Name", kwargs["role_prompt"])
        self.assertIn("艾拉", kwargs["role_prompt"])

        patched = self.client.patch(
            f"/api/roles/{role['id']}/sessions/{session_id}",
            json={"title": "初次问候", "pinned": True},
        )
        self.assertEqual(patched.status_code, 200)
        listed = self.client.get(f"/api/roles/{role['id']}/sessions").json()["sessions"][0]
        self.assertEqual(listed["title"], "初次问候")
        self.assertTrue(listed["pinned"])

        # Workspace session list must not contain role conversations.
        self.assertEqual(self.client.get("/api/sessions").json()["sessions"], [])

        self.client.delete(f"/api/roles/{role['id']}/sessions/{session_id}")
        self.assertEqual(self.client.get(f"/api/roles/{role['id']}/sessions").json()["sessions"], [])
        self.client.delete(f"/api/roles/{role['id']}")
        self.assertEqual(self.client.get("/api/roles").json()["roles"], [])

    def test_validation_and_missing_role(self) -> None:
        self.assertEqual(
            self.client.post("/api/roles", json={"name": "", "description": "x"}).status_code,
            400,
        )
        self.assertEqual(
            self.client.post("/api/roles", json={"name": "x", "description": ""}).status_code,
            400,
        )
        self.assertEqual(
            self.client.post("/api/role-chat", json={"role_id": "r-missing", "message": "hi"}).status_code,
            404,
        )
        self.assertEqual(self.client.get("/api/roles/r-missing/sessions").status_code, 404)


if __name__ == "__main__":
    unittest.main()
