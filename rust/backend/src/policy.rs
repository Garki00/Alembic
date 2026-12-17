use crate::store::{BAD, Result};
use Decision::*;
use serde_json::Value as V;
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};
use tokio::sync::oneshot;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    Deny,
    Ask,
    ExplicitAsk,
    Allow,
}
impl Decision {
    pub fn prompt(self, enabled: bool, remembered: bool) -> Self {
        // 显式询问不能被旧会话授权跳过，关闭人工通道时也不能自动放行。
        match self {
            Self::ExplicitAsk if !enabled => Deny,
            Ask if remembered || !enabled => Allow,
            d => d,
        }
    }
}

fn matches(pattern: &str, value: &str) -> bool {
    let normalize = |s: &str| {
        if cfg!(windows) {
            s.replace('\\', "/").to_lowercase()
        } else {
            s.to_owned()
        }
    };
    let p = normalize(pattern);
    let v = normalize(value);
    if let Some(prefix) = p.strip_suffix(":*") {
        return v == prefix
            || v.starts_with(&format!("{prefix}\t"))
            || v.starts_with(&format!("{prefix} "));
    }
    let re = p
        .split('*')
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(".*");
    regex::Regex::new(&format!("(?s)^{re}$")).is_ok_and(|r| r.is_match(&v))
}
pub fn decide(
    policies: &[V; 2],
    name: &str,
    subjects: &[&str],
    mode: &str,
    read: bool,
) -> Result<Decision> {
    if !matches!(mode, "plan" | "build" | "edit" | "yolo") {
        return Err(BAD);
    }
    let mut ask = false;
    let mut allow = false;
    for (project, p) in policies.iter().enumerate() {
        let rules = p.get("rules").unwrap_or(p);
        if !rules.is_object() {
            return Err(BAD);
        }
        for k in ["deny", "ask", "allow"] {
            if let Some(rows) = rules.get(k) {
                for row in rows.as_array().ok_or(BAD)? {
                    let tool = row["tool"].as_str().ok_or(BAD)?.trim();
                    let pattern = match row.get("content") {
                        None | Some(V::Null) => "",
                        Some(x) => x.as_str().ok_or(BAD)?.trim(),
                    };
                    if tool.is_empty() || pattern.len() > 2048 {
                        return Err(BAD);
                    }
                    let alias = matches!(tool, "write_file" | "edit_file")
                        && matches!(name, "write_file" | "edit_file");
                    if tool != "*" && !alias && !tool.eq_ignore_ascii_case(name) {
                        continue;
                    }
                    let matched = |s: &&str| pattern.is_empty() || matches(pattern, s);
                    match k {
                        "deny" if subjects.iter().any(matched) => return Ok(Deny),
                        "ask" if subjects.iter().any(matched) => ask = true,
                        "allow" if project == 0 && subjects.iter().all(matched) => allow = true,
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(if mode == "plan" && !read {
        Deny
    } else if ask || name == "sandbox_access" {
        ExplicitAsk
    } else if read
        || allow
        || mode == "yolo"
        || (mode == "edit" && crate::tools::edit_permission(name))
        || (mode == "edit"
            && matches!(name, "run_command" | "start_process")
            && subjects.len() == 1
            && crate::sandbox::validate(subjects[0]).is_ok()
            && crate::sandbox::elevated(subjects[0]).is_none())
    {
        Allow
    } else {
        Ask
    })
}

#[derive(Default)]
pub struct Approvals {
    pending: Mutex<HashMap<String, oneshot::Sender<&'static str>>>,
    grants: Mutex<HashMap<String, HashSet<String>>>,
}
pub struct Guard<'a>(&'a Approvals, String);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.0.pending.lock() {
            map.remove(&self.1);
        }
    }
}
impl Approvals {
    pub fn begin(&self) -> (String, oneshot::Receiver<&'static str>, Guard<'_>) {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id.clone(), tx);
        (id.clone(), rx, Guard(self, id))
    }
    pub fn resolve(&self, id: &str, choice: &str) -> bool {
        let value = match choice {
            "once" => "once",
            "always" => "always",
            _ => "deny",
        };
        self.pending
            .lock()
            .unwrap()
            .remove(id)
            .is_some_and(|tx| tx.send(value).is_ok())
    }
    pub fn has(&self, s: &str, key: &str) -> bool {
        self.grants
            .lock()
            .unwrap()
            .get(s)
            .is_some_and(|set| set.contains(key))
    }
    pub fn grant(&self, s: &str, key: String) {
        self.grants
            .lock()
            .unwrap()
            .entry(s.into())
            .or_default()
            .insert(key);
    }
    pub fn list(&self, s: &str) -> Vec<V> {
        self.grants.lock().unwrap().get(s).into_iter().flatten().filter_map(|k|serde_json::from_str::<V>(k).ok()).map(|v|serde_json::json!({"tool":v[1],"target":crate::store::list(&v[2]).iter().map(crate::store::string).collect::<Vec<_>>().join(" → ")})).collect()
    }
    pub fn clear(&self, s: &str) -> usize {
        self.grants.lock().unwrap().remove(s).map_or(0, |x| x.len())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn write_alias() {
        let p = [
            json!({"deny":[{"tool":"edit_file","content":"private/*"}]}),
            json!({}),
        ];
        assert_eq!(
            decide(&p, "write_file", &["private/file"], "yolo", false).unwrap(),
            Deny
        );
        assert!(!matches("private:*", "private/file"));
    }
    #[test]
    fn priority() {
        let r = json!({"rules":{"ask":[{"tool":"write_file","content":"docs/*"}],"deny":[{"tool":"*","content":"docs/private"}],"allow":[{"tool":"*"}]}});
        for (mode, path, want) in [
            ("yolo", "docs/private", Deny),
            ("edit", "docs/public", ExplicitAsk),
            ("plan", "a", Deny),
            ("build", "a", Allow),
        ] {
            assert_eq!(
                decide(&[r.clone(), json!({})], "write_file", &[path], mode, false).unwrap(),
                want
            )
        }
        assert_eq!(
            decide(&[json!({}), r], "write_file", &["a"], "build", false).unwrap(),
            Ask
        );
        assert!(
            decide(
                &[json!({"ask":true}), json!({})],
                "read_file",
                &["a"],
                "build",
                true
            )
            .is_err()
        );
    }
    #[tokio::test]
    async fn closed() {
        let a = Approvals::default();
        let (id, receiver, _guard) = a.begin();
        assert!(a.resolve(&id, "invalid"));
        assert_eq!(receiver.await.unwrap(), "deny");
        assert!(!a.resolve(&id, "always"));
        let (id, _, guard) = a.begin();
        drop(guard);
        assert!(!a.resolve(&id, "once"));
    }
    #[test]
    fn command_and_session_boundaries() {
        let p = [json!({}), json!({})];
        for (tool, subject, mode, want) in [
            ("run_command", "echo ready", "edit", Allow),
            ("start_process", "echo ready", "edit", Allow),
            ("run_command", "npm publish", "edit", Ask),
            ("run_command", "npm publish", "yolo", Allow),
            ("run_command", "echo ready", "plan", Deny),
            ("sandbox_access", "path", "yolo", ExplicitAsk),
        ] {
            assert_eq!(decide(&p, tool, &[subject], mode, false).unwrap(), want);
        }
        assert_eq!(ExplicitAsk.prompt(false, true), Deny);
        assert_eq!(ExplicitAsk.prompt(true, true), ExplicitAsk);
        assert_eq!(Ask.prompt(false, false), Allow);
        assert_eq!(Ask.prompt(true, true), Allow);
        assert_eq!(Deny.prompt(false, true), Deny);
        assert!(decide(&p, "run_command", &["echo"], "invalid", false).is_err());
    }
}
