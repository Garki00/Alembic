use super::*;
mod schedule;
mod storage;
#[cfg(test)]
mod tests;
use rusqlite::Connection;
use schedule::{Schedule, normalize};
use storage::*;
use tokio::sync::{Notify, Semaphore};

#[derive(Clone)]
struct Scheduler {
    _lock: Arc<std::fs::File>,
    server: App,
    db: Arc<Mutex<Connection>>,
    wake: Arc<Notify>,
}
impl Scheduler {
    async fn with_db<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = db.lock().map_err(|_| BAD)?;
            f(&mut guard)
        })
        .await
        .map_err(|_| BAD)?
    }
    async fn update<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let result = self
            .with_db(move |db| {
                let tx = db
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(sql)?;
                let result = f(&tx)?;
                tx.commit().map_err(sql)?;
                Ok(result)
            })
            .await?;
        self.wake.notify_one();
        Ok(result)
    }
    fn turn(&self, c: &V, session: &V) -> Result<chat::Turn> {
        chat::Turn::configured(
            &self.server.db,
            session,
            &json!({"message":c["prompt"]}),
            Some(c),
        )
        .map_err(|_| Code::BAD_REQUEST)
    }
    async fn save(&self, body: V, key: Option<String>) -> Data {
        let c = normalize(body)?;
        let session = json!({"workspace_id":c["workspace_id"]});
        self.turn(&c, &session)?;
        self.update(move |db| save(db, c, key, now()))
            .await
            .map(Json)
    }
    async fn execute(&self, job: Job) -> Result<(&'static str, V)> {
        let store = self.server.db.automation_store();
        let file = match store.session(&job.session, false) {
            Ok(f) => f,
            Err(Code::NOT_FOUND) => {
                let mut f = store.session(&job.session, true)?;
                f.value["workspace_id"] = job.config["workspace_id"].clone();
                f
            }
            Err(e) => return Err(e),
        };
        if file.value["workspace_id"] != job.config["workspace_id"] {
            return Err(Code::FORBIDDEN);
        }
        let turn = self.turn(&job.config, &file.value)?;
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        tokio::spawn(async move { while rx.recv().await.is_some() {} });
        Ok(turn
            .run(&self.server, file, &tx, CancellationToken::new())
            .await)
    }
    async fn dispatch(self) {
        let slots = Arc::new(Semaphore::new(4));
        loop {
            let Ok(slot) = slots.clone().acquire_owned().await else {
                return;
            };
            match self.with_db(|db| claim(db, now())).await {
                Ok(Some(job)) => {
                    let scheduler = self.clone();
                    tokio::spawn(async move {
                        let _slot = slot;
                        let id = job.id.clone();
                        let worker = scheduler.clone();
                        let (output, error) =
                            match tokio::spawn(async move { worker.execute(job).await }).await {
                                Ok(Ok(("done", v))) => {
                                    (string(&v["text"]).to_owned(), String::new())
                                }
                                Ok(Ok(("error", v))) => (
                                    string(&v["text"]).to_owned(),
                                    string(&v["message"]).to_owned(),
                                ),
                                _ => (
                                    String::new(),
                                    "自动化任务执行失败，请检查模型与工作区配置".into(),
                                ),
                            };
                        if scheduler
                            .with_db(move |db| finish(db, &id, &output, &error))
                            .await
                            .is_err()
                        {
                            eprintln!("自动化任务结果保存失败")
                        }
                        scheduler.wake.notify_one();
                    });
                    continue;
                }
                Err(_) => eprintln!("自动化任务调度失败"),
                Ok(None) => {}
            }
            drop(slot);
            tokio::select! {_=self.wake.notified()=>{},_=tokio::time::sleep(std::time::Duration::from_secs(1))=>{}}
        }
    }
}
fn acquire(path: &std::path::Path) -> Result<std::fs::File> {
    // 恢复操作会把 running 标记为失败，必须先排除仍在执行的另一调度器。
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_| BAD)?;
    lock.try_lock().map_err(|_| Code::CONFLICT)?;
    Ok(lock)
}
pub(super) fn routes(server: App) -> Result<Router<App>> {
    // 迁移期 Python 仍拥有默认数据目录，启动 Rust 不能恢复或派发其中的任务。
    use crate::workspace::{comparable, default_home};
    let home = comparable(&server.db.home);
    let production = comparable(&default_home().map_err(|_| BAD)?);
    if home.starts_with(&production) || production.starts_with(&home) {
        let disabled = || async { Code::SERVICE_UNAVAILABLE };
        return Ok(Router::new()
            .route("/api/automations", axum::routing::any(disabled))
            .route("/api/automations/{*rest}", axum::routing::any(disabled)));
    }
    let lock = acquire(&server.db.automation_path("automations.lock")?)?;
    let path = server.db.automation_path("automations.sqlite3")?;
    let db = Arc::new(Mutex::new(open(&path)?));
    let state = Scheduler {
        _lock: Arc::new(lock),
        server,
        db,
        wake: Default::default(),
    };
    tokio::spawn(state.clone().dispatch());
    Ok(Router::new()
        .route("/api/automations", get(index).post(create_task))
        .route(
            "/api/automations/{key}",
            get(get_task).put(edit_task).delete(remove),
        )
        .route("/api/automations/{key}/runs/{run}", get(get_run))
        .route("/api/automations/{key}/pause", post(set_paused))
        .route("/api/automations/{key}/run", post(request_run))
        .with_state(state))
}
async fn index(State(s): State<Scheduler>) -> Data {
    s.with_db(|db| tasks(db)).await.map(Json)
}
async fn create_task(State(s): State<Scheduler>, Json(c): Json<V>) -> Result<(Code, Json<V>)> {
    s.save(c, None).await.map(|v| (Code::CREATED, v))
}
async fn get_task(State(s): State<Scheduler>, Path(k): Path<String>) -> Data {
    s.with_db(move |db| detail(db, &k)).await.map(Json)
}
async fn edit_task(State(s): State<Scheduler>, Path(k): Path<String>, Json(c): Json<V>) -> Data {
    s.save(c, Some(k)).await
}
async fn get_run(State(s): State<Scheduler>, Path((k, r)): Path<(String, String)>) -> Data {
    s.with_db(move |db| output(db, &k, &r)).await.map(Json)
}
async fn set_paused(State(s): State<Scheduler>, Path(k): Path<String>, Json(v): Json<V>) -> Data {
    let paused = v["paused"].as_bool().ok_or(INVALID)?;
    s.update(move |db| pause(db, &k, paused)).await?;
    Ok(Json(json!({"ok":true})))
}
async fn request_run(State(s): State<Scheduler>, Path(k): Path<String>) -> Result<(Code, Json<V>)> {
    s.update(move |db| {
        idle(db, &k)?;
        db.execute("UPDATE tasks SET manual=1 WHERE id=?", [k])
            .map_err(sql)?;
        Ok(())
    })
    .await?;
    Ok((Code::ACCEPTED, Json(json!({"ok":true}))))
}
async fn remove(State(s): State<Scheduler>, Path(k): Path<String>) -> Data {
    let store = s.server.db.automation_store();
    let files = s
        .update(move |db| {
            idle(db, &k)?;
            let mut q = db
                .prepare("SELECT DISTINCT session_id FROM runs WHERE task_id=?")
                .map_err(sql)?;
            let mut files = vec![];
            for row in q.query_map([&k], |r| r.get::<_, String>(0)).map_err(sql)? {
                match store.session(&row.map_err(sql)?, false) {
                    Ok(f) => files.push(f.stage_remove()?),
                    Err(Code::NOT_FOUND) => {}
                    Err(e) => return Err(e),
                }
            }
            db.execute("DELETE FROM tasks WHERE id=?", [k])
                .map_err(sql)?;
            Ok(files)
        })
        .await?;
    for file in files.into_iter().flatten() {
        file.commit()
    }
    Ok(Json(json!({"ok":true})))
}
