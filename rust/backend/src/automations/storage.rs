use super::*;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::path::Path;

pub(super) fn now() -> f64 {
    chrono::Utc::now().timestamp_micros() as f64 / 1e6
}
fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
pub(super) fn sql(e: rusqlite::Error) -> Code {
    eprintln!("自动化数据库操作失败：{e}");
    BAD
}
pub(super) fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open(path).map_err(sql)?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS tasks (
 id TEXT PRIMARY KEY, config TEXT NOT NULL, status TEXT NOT NULL,
 next_at REAL, last_at REAL, created_at REAL NOT NULL,
 manual INTEGER NOT NULL DEFAULT 0, session_id TEXT);
 CREATE TABLE IF NOT EXISTS runs (
 id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
 session_id TEXT NOT NULL, started_at REAL NOT NULL, finished_at REAL,
 status TEXT NOT NULL, output TEXT NOT NULL DEFAULT '', error TEXT NOT NULL DEFAULT '');
 CREATE INDEX IF NOT EXISTS runs_by_task ON runs(task_id,started_at DESC);",
    )
    .map_err(sql)?;
    db.execute("UPDATE runs SET status='failed',finished_at=?,error='应用已退出，执行中断' WHERE status='running'",[now()]).map_err(sql)?;
    Ok(db)
}
fn view(row: &rusqlite::Row) -> rusqlite::Result<V> {
    let raw: String = row.get("config")?;
    let mut c = serde_json::from_str(&raw)
        .ok()
        .and_then(|v| normalize(v).ok())
        .ok_or(rusqlite::Error::InvalidQuery)?;
    for k in ["id", "status"] {
        c[k] = json!(row.get::<_, String>(k)?)
    }
    for k in ["created_at", "next_at", "last_at"] {
        c[k] = json!(row.get::<_, Option<f64>>(k)?)
    }
    c["queued"] = json!(row.get::<_, bool>("manual")?);
    Ok(c)
}
pub(super) fn tasks(db: &Connection) -> Result<V> {
    let mut q=db.prepare("SELECT *,EXISTS(SELECT 1 FROM runs WHERE task_id=tasks.id AND status='running') AS running FROM tasks ORDER BY last_at DESC,created_at DESC,id").map_err(sql)?;
    let rows = q
        .query_map([], |r| {
            let mut v = view(r)?;
            v["running"] = json!(r.get::<_, bool>("running")?);
            Ok(v)
        })
        .map_err(sql)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sql)?;
    Ok(json!({"tasks":rows}))
}
fn task(db: &Connection, key: &str) -> Result<V> {
    db.query_row("SELECT * FROM tasks WHERE id=?", [key], view)
        .optional()
        .map_err(sql)?
        .ok_or(Code::NOT_FOUND)
}
pub(super) fn detail(db: &Connection, key: &str) -> Result<V> {
    let mut v = task(db, key)?;
    let mut q=db.prepare("SELECT id,session_id,started_at,finished_at,status FROM runs WHERE task_id=? ORDER BY started_at DESC,rowid DESC").map_err(sql)?;
    v["runs"]=V::Array(q.query_map([key],|r|Ok(json!({"id":r.get::<_,String>(0)?,"session_id":r.get::<_,String>(1)?,"started_at":r.get::<_,f64>(2)?,"finished_at":r.get::<_,Option<f64>>(3)?,"status":r.get::<_,String>(4)?}))).map_err(sql)?.collect::<rusqlite::Result<_>>().map_err(sql)?);
    Ok(v)
}
pub(super) fn output(db: &Connection, key: &str, run: &str) -> Result<V> {
    db.query_row(
        "SELECT output,error FROM runs WHERE task_id=? AND id=?",
        [key, run],
        |r| Ok(json!({"output":r.get::<_,String>(0)?,"error":r.get::<_,String>(1)?})),
    )
    .optional()
    .map_err(sql)?
    .ok_or(Code::NOT_FOUND)
}
pub(super) fn save(db: &Connection, c: V, key: Option<String>, at: f64) -> Result<V> {
    let s = Schedule::parse(&c)?;
    let next = || s.next(at).ok_or(Code::BAD_REQUEST);
    let key = if let Some(k) = key {
        let old = task(db, &k)?;
        let mut status = string(&old["status"]);
        let mut due = old["next_at"].as_f64();
        if Schedule::parse(&old)? != s
            // DateTime 按 UTC 时刻比较，同一时刻换时区也会改变下一次本地执行时间。
            || ["timezone","time_of_day", "weekdays", "month_day"]
                .iter()
                .any(|f| old[f] != c[f])
        {
            let t = next()?;
            if status != "paused" {
                status = "enabled";
                due = Some(t)
            }
        }
        db.execute("UPDATE tasks SET config=?,status=?,next_at=?,session_id=CASE WHEN ? THEN session_id END WHERE id=?",params![c.to_string(),status,due,old["workspace_id"]==c["workspace_id"],k]).map_err(sql)?;
        k
    } else {
        let k = id();
        db.execute(
            "INSERT INTO tasks(id,config,status,next_at,created_at) VALUES(?,?,'enabled',?,?)",
            params![k, c.to_string(), next()?, at],
        )
        .map_err(sql)?;
        k
    };
    task(db, &key)
}
pub(super) fn pause(db: &Connection, k: &str, paused: bool) -> Result<()> {
    let t = task(db, k)?;
    if t["status"] == "ended" {
        return Err(Code::CONFLICT);
    }
    if (t["status"] == "paused") != paused {
        let next = if paused {
            None
        } else {
            Schedule::parse(&t)?.next(now())
        };
        let status = if paused {
            "paused"
        } else if next.is_some() {
            "enabled"
        } else {
            "ended"
        };
        db.execute(
            "UPDATE tasks SET status=?,next_at=? WHERE id=?",
            params![status, next, k],
        )
        .map_err(sql)?;
    }
    Ok(())
}
pub(super) fn idle(db: &Connection, k: &str) -> Result<()> {
    task(db, k)?;
    if db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE task_id=? AND status='running')",
            [k],
            |r| r.get::<_, bool>(0),
        )
        .map_err(sql)?
    {
        return Err(Code::CONFLICT);
    }
    Ok(())
}
pub(super) struct Job {
    pub id: String,
    pub session: String,
    pub config: V,
}
pub(super) fn claim(db: &mut Connection, at: f64) -> Result<Option<Job>> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql)?;
    let Some((c, session)) = tx
        .query_row(
            "SELECT * FROM tasks WHERE (manual=1 OR (status='enabled' AND next_at<=?))
 AND NOT EXISTS(SELECT 1 FROM runs WHERE task_id=tasks.id AND status='running')
 ORDER BY manual DESC,next_at,created_at LIMIT 1",
            [at],
            |r| Ok((view(r)?, r.get::<_, Option<String>>("session_id")?)),
        )
        .optional()
        .map_err(sql)?
    else {
        return Ok(None);
    };
    let session = session
        .filter(|_| c["new_conversation"] != true)
        .unwrap_or_else(|| format!("automation-{}", id()));
    let mut next = c["next_at"].as_f64();
    let mut status = string(&c["status"]);
    if next.is_some_and(|x| x <= at) {
        next = Schedule::parse(&c)?.next(at);
        if next.is_none() {
            status = "ended"
        }
    }
    let key = string(&c["id"]);
    let id = id();
    tx.execute(
        "UPDATE tasks SET manual=0,next_at=?,status=?,last_at=?,session_id=? WHERE id=?",
        params![next, status, at, session, key],
    )
    .map_err(sql)?;
    tx.execute(
        "INSERT INTO runs(id,task_id,session_id,started_at,status) VALUES(?,?,?,?,'running')",
        params![id, key, session, at],
    )
    .map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(Some(Job {
        id,
        session,
        config: c,
    }))
}
pub(super) fn finish(db: &Connection, id: &str, text: &str, error: &str) -> Result<()> {
    db.execute(
        "UPDATE runs SET status=?,output=?,error=?,finished_at=? WHERE id=? AND status='running'",
        params![
            if error.is_empty() {
                "completed"
            } else {
                "failed"
            },
            text,
            error,
            now(),
            id
        ],
    )
    .map_err(sql)?;
    Ok(())
}
