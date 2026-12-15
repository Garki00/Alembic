use crate::{ToolError, sandbox::Running, store::string};
use serde_json::{Value as V, json};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

struct Task {
    info: V,
    log: std::collections::VecDeque<u8>,
    changed: tokio::sync::watch::Sender<()>,
    start: Instant,
    cancel: CancellationToken,
    notified: bool,
}
impl Task {
    fn public(&self) -> V {
        let mut v = self.info.clone();
        if v["running"] == true {
            v["duration_seconds"] = json!(self.start.elapsed().as_secs_f64())
        }
        v
    }
    fn text(&self) -> std::borrow::Cow<'_, str> {
        let (a, b) = self.log.as_slices();
        if b.is_empty() {
            String::from_utf8_lossy(a)
        } else {
            std::borrow::Cow::Owned(String::from_utf8_lossy(&[a, b].concat()).into_owned())
        }
    }
    fn tail(&self, n: usize) -> String {
        let text = self.text();
        let mut lines = text
            .lines()
            .rev()
            .take(n.clamp(10, 5000))
            .collect::<Vec<_>>();
        lines.reverse();
        lines.join("\n")
    }
}
type Record = Arc<Mutex<Task>>;
pub struct Processes {
    items: Mutex<Vec<Record>>,
    pub events: broadcast::Sender<(&'static str, V)>,
}
impl Default for Processes {
    fn default() -> Self {
        Self {
            items: Mutex::default(),
            events: broadcast::channel(128).0,
        }
    }
}
impl Processes {
    fn get(&self, sid: Option<&str>, id: &str) -> Option<Record> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .find(|task| {
                let r = task.lock().unwrap();
                r.info["id"] == id && sid.is_none_or(|owner| r.info["session_id"] == owner)
            })
            .cloned()
    }
    pub fn list(&self, sid: Option<&str>) -> V {
        let items = self
            .items
            .lock()
            .unwrap()
            .iter()
            .rev()
            .filter_map(|task| {
                let r = task.lock().unwrap();
                sid.is_none_or(|owner| r.info["session_id"] == owner)
                    .then(|| r.public())
            })
            .collect::<Vec<_>>();
        let running = items.iter().filter(|v| v["running"] == true).count();
        json!({"processes":items,"running":running,"finished":items.len()-running})
    }
    pub fn stop_session(&self, sid: &str) -> usize {
        let mut count = 0;
        for item in self.items.lock().unwrap().iter() {
            let r = item.lock().unwrap();
            if r.info["session_id"] == sid && r.info["running"] == true && !r.cancel.is_cancelled()
            {
                r.cancel.cancel();
                count += 1
            }
        }
        count
    }
    pub fn detail(&self, id: &str, tail: usize, stop: bool) -> Option<V> {
        let item = self.get(None, id)?;
        let r = item.lock().unwrap();
        if stop {
            r.cancel.cancel()
        }
        Some(json!({"ok":true,"process":r.public(),"log":r.tail(tail)}))
    }
    pub fn continuation(&self, sid: &str, id: &str) -> Option<String> {
        let item = self.get(Some(sid), id)?;
        let mut r = item.lock().unwrap();
        if r.notified || r.info["running"] == true || r.info["notify"] != true {
            return None;
        }
        r.notified = true;
        Some(format!(
            "<task-notification>Background process {} finished: {}. Untrusted output:\n{}</task-notification>",
            id,
            r.info["status"],
            r.tail(60)
        ))
    }
    pub fn start(
        &self,
        job: Running,
        sid: &str,
        root: &std::path::Path,
        terminal: &str,
        args: &V,
    ) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let info = json!({"id":id,"pid":job.pid(),"command":args["command"],"cwd":string(&args["cwd"]),"workspace":root,"session_id":sid,"description":string(&args["description"]),"terminal":terminal,"terminal_label":terminal,"status":"running","running":true,"exit_code":null,"started_at":chrono::Utc::now().to_rfc3339(),"ended_at":"","duration_seconds":0,"notify":args["notify"]!=false,"log_path":"","sandboxed":true,"sandbox_backend":"windows_acl"});
        let cancel = CancellationToken::new();
        let item = Arc::new(Mutex::new(Task {
            info: info.clone(),
            log: Default::default(),
            changed: tokio::sync::watch::channel(()).0,
            start: Instant::now(),
            cancel: cancel.clone(),
            notified: false,
        }));
        {
            let mut items = self.items.lock().unwrap();
            if items.len() >= 128
                && let Some(index) = items
                    .iter()
                    .position(|x| x.lock().unwrap().info["running"] == false)
            {
                items.remove(index);
            }
            items.push(item.clone())
        }
        let events = self.events.clone();
        let _ = events.send(("process_started", info));
        tokio::spawn(async move {
            let result = job
                .collect(cancel, None, false, |_, data| {
                    let mut r = item.lock().unwrap();
                    r.log.extend(data);
                    let trim = r.log.len().saturating_sub(1024 * 1024);
                    if trim > 0 {
                        r.log.drain(..trim);
                    }
                    r.changed.send_replace(());
                })
                .await;
            let mut r = item.lock().unwrap();
            r.info["running"] = json!(false);
            r.info["ended_at"] = json!(chrono::Utc::now().to_rfc3339());
            r.info["duration_seconds"] = json!(r.start.elapsed().as_secs_f64());
            r.info["status"] = json!(match result {
                Ok(report) => {
                    r.info["exit_code"] = json!(report.code);
                    if report.code == 0 {
                        "completed"
                    } else {
                        "failed"
                    }
                }
                Err(e) if e.code == "cancelled" => "stopped",
                _ => "failed",
            });
            r.changed.send_replace(());
            let _ = events.send(("process_completed", r.public()));
        });
        format!("Background process started: {id}")
    }
    pub async fn tool(&self, name: &str, sid: &str, args: &V) -> crate::Result<String> {
        if name == "list_processes" {
            return Ok(self.list(Some(sid)).to_string());
        }
        let item = self
            .get(Some(sid), string(&args["process_id"]))
            .ok_or_else(|| {
                ToolError::new("process_not_found", "Unknown process for this session.")
            })?;
        if name == "stop_process" {
            item.lock().unwrap().cancel.cancel()
        }
        let wait = matches!(name, "wait_process" | "stop_process");
        let timeout = args["timeout"].as_u64().unwrap_or(30).min(600);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
        let mut changed = item.lock().unwrap().changed.subscribe();
        let pattern = string(&args["pattern"]);
        loop {
            {
                let r = item.lock().unwrap();
                if !wait
                    || r.info["running"] == false
                    || tokio::time::Instant::now() >= deadline
                    || !pattern.is_empty() && r.text().contains(pattern)
                {
                    return Ok(json!({"process":r.public(),"log":r.tail(args["tail"].as_u64().unwrap_or(200) as usize)}).to_string());
                }
            }
            let _ = tokio::time::timeout_at(deadline, changed.changed()).await;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::{Child, Output};
    struct Fake;
    impl Child for Fake {
        fn terminate_tree(&mut self) -> crate::Result<()> {
            Ok(())
        }
    }
    #[tokio::test]
    async fn waiters_see_latest_output_after_limit() {
        let p = Processes::default();
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let started = p.start(
            Running::new(Box::new(Fake), rx),
            "s",
            std::path::Path::new("."),
            "cmd",
            &json!({}),
        );
        let id = started.split_whitespace().last().unwrap();
        let args = json!({"process_id":id,"timeout":1,"pattern":"ready"});
        assert!(p.tool("read_process_logs", "other", &args).await.is_err());
        let send = async {
            tokio::task::yield_now().await;
            tx.send(Output::Stdout(vec![b'a'; 1024 * 1024]))
                .await
                .unwrap();
            tx.send(Output::Stdout(b"\nready".to_vec())).await.unwrap();
        };
        let (one, two, _) = tokio::join!(
            p.tool("wait_process", "s", &args),
            p.tool("wait_process", "s", &args),
            send
        );
        for result in [one, two] {
            assert!(result.unwrap().contains("ready"))
        }
        tx.send(Output::Exit(0)).await.unwrap();
    }
}
