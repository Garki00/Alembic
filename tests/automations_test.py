import tempfile
import unittest
from datetime import datetime, timezone
from pathlib import Path

from web.automations import AutomationConfig, AutomationStore, next_execution


def stamp(value):
    return datetime.fromisoformat(value).replace(tzinfo=timezone.utc).timestamp()


def config(schedule="once", start="2026-01-31T10:00:00+00:00", **kwargs):
    return AutomationConfig(name="测试", prompt="Summarize.", provider_id="p", model_id="m",
                            schedule=schedule, start_at=start, timezone="UTC", **kwargs)


class AutomationScheduleTest(unittest.TestCase):
    def test_monthly_clamps_using_original_day(self):
        value = config("monthly")
        self.assertEqual(next_execution(value, stamp("2026-01-31T10:00")), stamp("2026-02-28T10:00"))
        self.assertEqual(next_execution(value, stamp("2026-02-28T10:00")), stamp("2026-03-31T10:00"))

    def test_weekday_skips_weekend_and_intervals_skip_missed_slots(self):
        value = config("weekdays", "2026-01-30T10:00:00+00:00")
        self.assertEqual(next_execution(value, stamp("2026-01-30T10:00")), stamp("2026-02-02T10:00"))
        value = config("minutes", interval=15)
        self.assertEqual(next_execution(value, stamp("2026-01-31T11:07")), stamp("2026-01-31T11:15"))

    def test_daily_uses_local_time_across_dst(self):
        value = config("daily", "2026-03-07T14:00:00+00:00").model_copy(
            update={"timezone": "America/New_York"})
        self.assertEqual(next_execution(value, stamp("2026-03-07T14:00")), stamp("2026-03-08T13:00"))


    def test_explicit_weekly_days_and_time(self):
        value = config("weekly", "2026-01-31T10:00:00+00:00", weekdays=[1, 3, 7], time_of_day="09:30")
        self.assertEqual(next_execution(value, stamp("2026-01-31T10:00")), stamp("2026-02-01T09:30"))
        self.assertEqual(next_execution(value, stamp("2026-02-01T09:30")), stamp("2026-02-02T09:30"))
        self.assertEqual(next_execution(value, stamp("2026-02-02T09:30")), stamp("2026-02-04T09:30"))

    def test_explicit_month_day_and_daily_time_are_independent_of_anchor(self):
        monthly = config("monthly", "2026-02-01T10:00:00+00:00", month_day=31, time_of_day="14:30")
        self.assertEqual(next_execution(monthly, stamp("2026-02-01T10:00")), stamp("2026-02-28T14:30"))
        self.assertEqual(next_execution(monthly, stamp("2026-02-28T14:30")), stamp("2026-03-31T14:30"))
        daily = config("daily", "2026-01-31T10:00:00+00:00", time_of_day="09:30")
        self.assertEqual(next_execution(daily, stamp("2026-01-30T08:00")), stamp("2026-02-01T09:30"))

    def test_legacy_weekly_uses_anchor_weekday(self):
        value = config("weekly", "2026-02-02T09:00:00+00:00")
        self.assertEqual(next_execution(value, stamp("2026-02-02T09:00")), stamp("2026-02-09T09:00"))


class AutomationStoreTest(unittest.TestCase):
    def test_manual_pause_claim_and_conversation_routing(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "automations.sqlite3"
            store = AutomationStore(path)
            now = stamp("2026-01-30T10:00")
            task = store.save(config("daily"), None, now)
            key = task["id"]
            store.pause(key, True, now)
            self.assertIsNone(store.claim(now + 172800))
            store.request_run(key)
            job = store.claim(now)
            self.assertIsNone(store.claim(now))
            store.finish(job, "结果", "", now)
            store.request_run(key)
            repeat = store.claim(now)
            self.assertEqual(job.session_id, repeat.session_id)
            store.finish(repeat, "", "错误", now)
            self.assertEqual(AutomationStore(path).result(key, repeat.id)["error"], "错误")
            store.save(config("daily", new_conversation=True), key, now)
            store.request_run(key)
            self.assertNotEqual(store.claim(now).session_id, job.session_id)

    def test_scheduled_once_ends_and_interrupted_run_is_not_replayed(self):
        with tempfile.TemporaryDirectory() as folder:
            store = AutomationStore(Path(folder) / "automations.sqlite3")
            now = stamp("2026-01-31T10:00")
            task = store.save(config(), None, now - 60)
            job = store.claim(now)
            self.assertEqual(job.task_id, task["id"])
            store.recover()
            detail = store.detail(task["id"])
            self.assertEqual(detail["status"], "ended")
            self.assertEqual(detail["runs"][0]["status"], "failed")
            self.assertIsNone(store.claim(now))

class AutomationApiTest(unittest.TestCase):
    def test_manual_run_uses_selected_model_and_reuses_private_conversation(self):
        import time
        from datetime import timedelta

        from fastapi.testclient import TestClient
        from langchain_core.messages import AIMessage
        from web.server import create_app

        received = []

        class Agent:
            def stream(self, payload, **kwargs):
                messages = list(payload["messages"])
                previous = sum(message.type == "human" for message in messages)
                yield "values", {"messages": [*messages, AIMessage(content=f"turn {previous}")]}

        def runtime(model, enabled_tools, workspace, **kwargs):
            received.append((model.model, model.thinking, Path(workspace)))
            return Agent(), None

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            app = create_app(data_dir=root / "data", memory_dir=root / "memory", runtime_factory=runtime, auth_token="")
            with TestClient(app) as client:
                response = client.post("/api/providers", json={
                    "provider": "openai", "name": "离线测试", "base_url": "https://example.test/v1",
                    "api_key": "offline-test", "models": [{"model": "active"}, {"model": "scheduled"}],
                })
                self.assertEqual(response.status_code, 200, response.text)
                provider = response.json()["provider"]
                payload = config("daily").model_dump(mode="json")
                payload.update({
                    "provider_id": provider["id"], "model_id": provider["models"][1]["id"], "thinking": "low",
                    "start_at": (datetime.now(timezone.utc) + timedelta(hours=1)).isoformat(),
                })
                response = client.post("/api/automations", json={**payload, "workspace_id": "missing"})
                self.assertEqual(response.status_code, 400)
                response = client.post("/api/automations", json=payload)
                self.assertEqual(response.status_code, 201, response.text)
                path = "/api/automations/" + response.json()["id"]
                self.assertEqual(client.post(path + "/pause", json={"paused": True}).status_code, 200)

                def execute(count):
                    self.assertEqual(client.post(path + "/run").status_code, 202)
                    deadline = time.monotonic() + 5
                    while time.monotonic() < deadline:
                        task = client.get(path).json()
                        if len(task["runs"]) == count and task["runs"][0]["status"] != "running":
                            self.assertEqual(task["status"], "paused")
                            self.assertEqual(task["runs"][0]["status"], "completed", task)
                            return task["runs"][0]
                        time.sleep(.02)
                    self.fail("Scheduler did not finish the run")

                first, second = execute(1), execute(2)
                self.assertEqual(first["session_id"], second["session_id"])
                self.assertEqual(client.get(f"{path}/runs/{second['id']}").json()["output"], "turn 2")
                self.assertEqual(received, [("scheduled", "low", root / "data" / "automation-workspace")] * 2)
                self.assertEqual(client.get("/api/sessions").json()["sessions"], [])
                self.assertEqual(client.delete(path).status_code, 200)
                self.assertEqual(client.get(path).status_code, 404)
                self.assertFalse((root / "memory" / "automations" / f"{first['session_id']}.json").exists())
