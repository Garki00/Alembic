"""Persistent local automation schedules and execution history."""

from __future__ import annotations

import calendar
import logging
import sqlite3
import threading
import time
from contextlib import contextmanager
from dataclasses import dataclass
from datetime import datetime, time as wall_time, timedelta
from pathlib import Path
from typing import Annotated, Callable, Literal
from uuid import uuid4
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from fastapi import APIRouter, HTTPException
from pydantic import AwareDatetime, BaseModel, ConfigDict, Field, field_validator

log = logging.getLogger(__name__)


class AutomationConfig(BaseModel):
    model_config = ConfigDict(str_strip_whitespace=True)

    name: str = Field(min_length=1, max_length=160)
    prompt: str = Field(min_length=1, max_length=100_000)
    new_conversation: bool = False
    workspace_id: str = ""
    provider_id: str = Field(min_length=1)
    model_id: str = Field(min_length=1)
    thinking: str = "none"
    schedule: Literal["once", "monthly", "weekly", "weekdays", "daily", "hours", "minutes"]
    start_at: AwareDatetime
    timezone: str
    interval: int = Field(default=1, ge=1, le=10080)
    time_of_day: str | None = Field(default=None, pattern=r"^(?:[01][0-9]|2[0-3]):[0-5][0-9]$")
    month_day: int | None = Field(default=None, ge=1, le=31)
    weekdays: list[Annotated[int, Field(ge=1, le=7)]] | None = Field(default=None, min_length=1, max_length=7)

    @field_validator("weekdays")
    @classmethod
    def normalize_weekdays(cls, value: list[int] | None) -> list[int] | None:
        return sorted(set(value)) if value is not None else None

    @field_validator("timezone")
    @classmethod
    def validate_timezone(cls, value: str) -> str:
        try:
            ZoneInfo(value)
        except (ValueError, ZoneInfoNotFoundError) as exc:
            raise ValueError("无效的时区") from exc
        return value


def next_execution(config: AutomationConfig, after: float) -> float | None:
    """Return the first anchored occurrence strictly after the given instant."""
    start = config.start_at.timestamp()
    cadence = config.schedule
    if cadence == "once":
        return start if start > after else None
    if cadence in ("hours", "minutes"):
        seconds = config.interval * (3600 if cadence == "hours" else 60)
        return start + max(0, (after - start) // seconds + 1) * seconds

    zone = ZoneInfo(config.timezone)
    anchor = config.start_at.astimezone(zone)
    date = datetime.fromtimestamp(max(after, start), zone).date()
    clock = wall_time.fromisoformat(config.time_of_day) if config.time_of_day else anchor.timetz()

    def timestamp(day):
        return datetime.combine(day, clock, tzinfo=zone).timestamp()

    def eligible(candidate: float) -> bool:
        return candidate >= start and candidate > after

    # 旧任务未保存独立的日历选项，需要继续用原首次执行时间推导日期与时刻。
    if cadence == "monthly":
        requested_day = config.month_day or anchor.day
        candidate = timestamp(date.replace(day=min(requested_day, calendar.monthrange(date.year, date.month)[1])))
        if eligible(candidate):
            return candidate
        year, month = (date.year + 1, 1) if date.month == 12 else (date.year, date.month + 1)
        return timestamp(date.replace(year=year, month=month, day=min(requested_day, calendar.monthrange(year, month)[1])))

    allowed_days = range(1, 6) if cadence == "weekdays" else (
        config.weekdays or [anchor.isoweekday()] if cadence == "weekly" else range(1, 8)
    )
    while True:
        candidate = timestamp(date)
        if date.isoweekday() in allowed_days and eligible(candidate):
            return candidate
        date += timedelta(days=1)


@dataclass(frozen=True)
class AutomationJob:
    id: str
    task_id: str
    session_id: str
    config: AutomationConfig


class AutomationStore:
    def __init__(self, path: Path) -> None:
        self.path = path
        self._initialized = False
        self._init_lock = threading.Lock()

    def _initialize(self, db: sqlite3.Connection) -> None:
        if self._initialized:
            return
        with self._init_lock:
            if self._initialized:
                return
            db.executescript("""
                CREATE TABLE IF NOT EXISTS tasks (
                    id TEXT PRIMARY KEY, config TEXT NOT NULL, status TEXT NOT NULL,
                    next_at REAL, last_at REAL, created_at REAL NOT NULL,
                    manual INTEGER NOT NULL DEFAULT 0, session_id TEXT
                );
                CREATE TABLE IF NOT EXISTS runs (
                    id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                    session_id TEXT NOT NULL, started_at REAL NOT NULL, finished_at REAL,
                    status TEXT NOT NULL, output TEXT NOT NULL DEFAULT '', error TEXT NOT NULL DEFAULT ''
                );
                CREATE INDEX IF NOT EXISTS runs_by_task ON runs(task_id, started_at DESC);
            """)

            self._initialized = True

    @contextmanager
    def connect(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        db = sqlite3.connect(self.path)
        db.row_factory = sqlite3.Row
        try:
            db.execute("PRAGMA foreign_keys = ON")
            self._initialize(db)
            with db:
                yield db
        finally:
            db.close()

    @staticmethod
    def _task(db, key: str):
        task = db.execute("SELECT * FROM tasks WHERE id = ?", (key,)).fetchone()
        if task is None:
            raise HTTPException(404, "自动化任务不存在")
        return task

    @staticmethod
    def _view(task):
        return {
            **AutomationConfig.model_validate_json(task["config"]).model_dump(mode="json"),
            **{key: task[key] for key in ("id", "status", "next_at", "last_at", "created_at")},
            "queued": bool(task["manual"]),
        }

    def list(self):
        with self.connect() as db:
            rows = db.execute("""
                SELECT tasks.*, EXISTS (
                    SELECT 1 FROM runs WHERE task_id = tasks.id AND status = 'running'
                ) AS running FROM tasks ORDER BY last_at DESC, created_at DESC, id
            """)
            return [{**self._view(row), "running": bool(row["running"])} for row in rows]

    def detail(self, key: str):
        with self.connect() as db:
            task = self._view(self._task(db, key))
            task["runs"] = [dict(row) for row in db.execute(
                """SELECT id, session_id, started_at, finished_at, status
                   FROM runs WHERE task_id = ? ORDER BY started_at DESC, rowid DESC""", (key,)
            )]
            return task

    def result(self, key: str, run_id: str):
        with self.connect() as db:
            row = db.execute("SELECT output, error FROM runs WHERE task_id=? AND id=?", (key, run_id)).fetchone()
            if row is None:
                raise HTTPException(404, "执行记录不存在")
            return dict(row)

    def save(self, config: AutomationConfig, key: str | None, now: float):
        with self.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            if key is None:
                key = uuid4().hex
                next_at = next_execution(config, now)
                if next_at is None:
                    raise HTTPException(400, "首次执行时间必须晚于当前时间")
                db.execute(
                    "INSERT INTO tasks(id, config, status, next_at, created_at) VALUES (?, ?, 'enabled', ?, ?)",
                    (key, config.model_dump_json(), next_at, now),
                )
            else:
                current = self._task(db, key)
                previous = AutomationConfig.model_validate_json(current["config"])
                schedule_fields = {"schedule", "start_at", "timezone", "interval", "time_of_day", "month_day", "weekdays"}
                changed = previous.model_dump(include=schedule_fields) != config.model_dump(include=schedule_fields)
                status, next_at = current["status"], current["next_at"]
                if changed:
                    next_at = next_execution(config, now)
                    if next_at is None:
                        raise HTTPException(400, "首次执行时间必须晚于当前时间")
                    if status == "paused":
                        next_at = None
                    else:
                        status = "enabled"
                session_id = current["session_id"] if previous.workspace_id == config.workspace_id else None
                db.execute("UPDATE tasks SET config=?, status=?, next_at=?, session_id=? WHERE id=?",
                           (config.model_dump_json(), status, next_at, session_id, key))
            return self._view(self._task(db, key))

    def pause(self, key: str, paused: bool, now: float):
        with self.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            task = self._task(db, key)
            if task["status"] == "ended":
                raise HTTPException(409, "该计划已结束，请编辑执行时间")
            if (task["status"] == "paused") == paused:
                return
            config = AutomationConfig.model_validate_json(task["config"])
            next_at = None if paused else next_execution(config, now)
            status = "paused" if paused else "enabled" if next_at is not None else "ended"
            db.execute("UPDATE tasks SET status=?, next_at=? WHERE id=?", (status, next_at, key))

    def request_run(self, key: str):
        with self.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            self._task(db, key)
            if db.execute("SELECT 1 FROM runs WHERE task_id=? AND status='running'", (key,)).fetchone():
                raise HTTPException(409, "任务正在执行")
            db.execute("UPDATE tasks SET manual = 1 WHERE id = ?", (key,))

    def delete(self, key: str):
        with self.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            self._task(db, key)
            if db.execute("SELECT 1 FROM runs WHERE task_id=? AND status='running'", (key,)).fetchone():
                raise HTTPException(409, "任务正在执行，结束后可删除")
            session_ids = [row[0] for row in db.execute(
                "SELECT DISTINCT session_id FROM runs WHERE task_id = ?", (key,)
            )]
            db.execute("DELETE FROM tasks WHERE id = ?", (key,))
            return session_ids

    def claim(self, now: float) -> AutomationJob | None:
        with self.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            task = db.execute("""
                SELECT * FROM tasks
                WHERE (manual = 1 OR (status = 'enabled' AND next_at <= ?))
                    AND NOT EXISTS (SELECT 1 FROM runs WHERE task_id = tasks.id AND status = 'running')
                ORDER BY manual DESC, next_at, created_at LIMIT 1
            """, (now,)).fetchone()
            if task is None:
                return None
            config = AutomationConfig.model_validate_json(task["config"])
            session_id = task["session_id"]
            if config.new_conversation or not session_id:
                session_id = "automation-" + uuid4().hex
            job = AutomationJob(uuid4().hex, task["id"], session_id, config)
            due = task["next_at"] is not None and task["next_at"] <= now
            next_at = next_execution(config, now) if due else task["next_at"]
            status = "ended" if due and next_at is None else task["status"]
            db.execute("UPDATE tasks SET manual=0, next_at=?, status=?, last_at=?, session_id=? WHERE id=?",
                       (next_at, status, now, session_id, job.task_id))
            db.execute("INSERT INTO runs(id, task_id, session_id, started_at, status) VALUES (?, ?, ?, ?, 'running')",
                       (job.id, job.task_id, session_id, now))
            return job

    def finish(self, job: AutomationJob, output: str, error: str, now: float):
        with self.connect() as db:
            db.execute("UPDATE runs SET status=?, output=?, error=?, finished_at=? WHERE id=? AND status='running'",
                       ("failed" if error else "completed", output, error, now, job.id))

    def recover(self):
        with self.connect() as db:
            db.execute("""UPDATE runs SET status='failed', finished_at=?, error='应用已退出，执行中断'
                          WHERE status='running'""", (time.time(),))


class AutomationScheduler:
    def __init__(self, store: AutomationStore, run: Callable) -> None:
        self.store = store
        self.run = run
        self.stop_event = threading.Event()
        self.wake = threading.Event()
        self.slots = threading.BoundedSemaphore(4)
        self.thread = threading.Thread(target=self._dispatch, name="automation-scheduler", daemon=True)

    def start(self):
        self.store.recover()
        self.thread.start()

    def stop(self):
        self.stop_event.set()
        self.wake.set()
        if self.thread.is_alive():
            self.thread.join(timeout=2)

    def _dispatch(self):
        while not self.stop_event.is_set():
            if self.slots.acquire(blocking=False):
                try:
                    job = self.store.claim(time.time())
                    if job is not None:
                        threading.Thread(target=self._execute, args=(job,), daemon=True, name=job.session_id).start()
                        continue
                except Exception:
                    log.exception("自动化任务调度失败")
                self.slots.release()
            self.wake.wait(1)
            self.wake.clear()

    def _execute(self, job: AutomationJob):
        try:
            try:
                output, error = self.run(job, self.stop_event)
            except HTTPException as exc:
                output, error = "", str(exc.detail)
            except Exception:
                log.exception("自动化任务执行失败：%s", job.task_id)
                output, error = "", "执行失败，请查看应用日志"
            self.store.finish(job, output, error, time.time())
        finally:
            self.slots.release()
            self.wake.set()


class PausePayload(BaseModel):
    paused: bool


def automation_api(
    scheduler: AutomationScheduler, validate: Callable, delete_session: Callable[[str], bool],
) -> APIRouter:
    router = APIRouter(prefix="/api/automations")
    store = scheduler.store

    @router.get("")
    def list_tasks():
        return {"tasks": store.list()}

    @router.get("/{key}")
    def get_task(key: str):
        return store.detail(key)

    @router.get("/{key}/runs/{run_id}")
    def get_run(key: str, run_id: str):
        return store.result(key, run_id)

    @router.post("", status_code=201)
    def create_task(config: AutomationConfig):
        validate(config)
        task = store.save(config, None, time.time())
        scheduler.wake.set()
        return task

    @router.put("/{key}")
    def update_task(key: str, config: AutomationConfig):
        validate(config)
        task = store.save(config, key, time.time())
        scheduler.wake.set()
        return task

    @router.post("/{key}/pause")
    def pause_task(key: str, payload: PausePayload):
        store.pause(key, payload.paused, time.time())
        scheduler.wake.set()
        return {"ok": True}

    @router.post("/{key}/run", status_code=202)
    def run_task(key: str):
        store.request_run(key)
        scheduler.wake.set()
        return {"ok": True}

    @router.delete("/{key}")
    def delete_task(key: str):
        for session_id in store.delete(key):
            delete_session(session_id)
        return {"ok": True}

    return router
