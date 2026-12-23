use crate::{tools, workspace};
use axum::http::StatusCode as Code;
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};
pub type Result<T> = std::result::Result<T, Code>;
pub fn sandbox_status() -> V {
    use crate::sandbox::Sandbox;
    #[cfg(windows)]
    if alembic_windows_sandbox::available() {
        return json!({"ready":true,"backend":"windows_acl","platform":"win32","enforcement":"partial","detail":"受限令牌可用，启动命令时校验工作区权限。","reasons":[]});
    }
    crate::sandbox::Unavailable.status()
}
pub const BAD: Code = Code::INTERNAL_SERVER_ERROR;
pub const INVALID: Code = Code::UNPROCESSABLE_ENTITY;
pub fn string(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn list(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
pub fn pick(v: &V, keys: &str) -> V {
    V::Object(
        keys.split_whitespace()
            .filter_map(|k| v.get(k).map(|x| (k.to_owned(), x.clone())))
            .collect(),
    )
}
fn io_error(e: std::io::Error) -> Code {
    eprintln!("数据写入失败：{:?}", e.kind());
    BAD
}
fn bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(m) if m.is_file() => fs::read(path).map(Some).map_err(|_| BAD),
        Err(e) => Err(io_error(e)),
        _ => Err(BAD),
    }
}
pub struct File {
    path: PathBuf,
    original: Option<Vec<u8>>,
    pub value: V,
}
impl File {
    pub fn load(path: PathBuf, default: V) -> Result<Self> {
        let original = bytes(&path)?;
        let value = match &original {
            Some(b) => serde_json::from_slice(b.strip_prefix(&[239, 187, 191]).unwrap_or(b))
                .map_err(|_| BAD)?,
            None => default,
        };
        if !value.is_object() {
            return Err(BAD);
        }
        Ok(Self {
            path,
            original,
            value,
        })
    }
    pub fn stage_remove(&self) -> Result<Option<Staged>> {
        if self.original.is_none() {
            return Ok(None);
        }
        if bytes(&self.path)? != self.original {
            return Err(Code::CONFLICT);
        }
        let temporary = self
            .path
            .with_extension(format!("{}.pending", uuid::Uuid::new_v4()));
        fs::rename(&self.path, &temporary).map_err(io_error)?;
        Ok(Some(Staged {
            path: self.path.clone(),
            temporary,
            committed: false,
        }))
    }
    pub fn remove_if_present(self) -> Result<()> {
        if self.original.is_some() {
            self.remove()
        } else {
            Ok(())
        }
    }
    pub fn remove(self) -> Result<()> {
        if self.original.is_none() || bytes(&self.path)? != self.original {
            return Err(Code::CONFLICT);
        }
        fs::remove_file(self.path).map_err(io_error)
    }
    pub fn save(&self) -> Result<()> {
        let folder = self.path.parent().ok_or(BAD)?;
        fs::create_dir_all(folder).map_err(io_error)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(io_error)?;
        serde_json::to_writer(&mut temp, &self.value).map_err(|_| BAD)?;
        temp.flush()
            .and_then(|_| temp.as_file().sync_all())
            .map_err(io_error)?;
        // 不能只比较修改时间和长度，外部编辑可能等长且发生在同一时钟刻度。
        if bytes(&self.path)? != self.original {
            return Err(Code::CONFLICT);
        }
        if self.original.is_none() {
            temp.persist_noclobber(&self.path)
                .map_err(|_| Code::CONFLICT)?;
        } else {
            temp.persist(&self.path).map_err(|_| BAD)?;
        }
        Ok(())
    }
}
pub struct Store {
    pub(crate) home: PathBuf,
    role: Option<String>,
    automation: bool,
}
impl Store {
    pub fn new() -> Result<Self> {
        Ok(Self {
            role: None,
            automation: false,
            home: workspace::app_home().map_err(|_| BAD)?,
        })
    }
    fn path(&self, key: &str, default: PathBuf) -> Result<PathBuf> {
        let raw = env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or(default);
        let path = workspace::resolve(raw).map_err(|_| BAD)?;
        if !path.starts_with(&self.home) || path == self.home {
            return Err(BAD);
        }
        Ok(path)
    }
    fn memory(&self) -> Result<PathBuf> {
        let dir = self.path("MEMORY_DIR", self.home.join("memory"))?;
        if self.automation {
            Self::child(dir.join("automations"))
        } else if let Some(id) = &self.role {
            Self::child(dir.join("roles").join(id))
        } else {
            Ok(dir)
        }
    }
    pub(crate) fn automation_store(&self) -> Self {
        Self {
            home: self.home.clone(),
            role: None,
            automation: true,
        }
    }
    pub(crate) fn automation_path(&self, name: &str) -> Result<PathBuf> {
        let dir = self.path("DATA_DIR", self.home.join("data"))?;
        fs::create_dir_all(&dir).map_err(io_error)?;
        Self::child(dir.join(name))
    }
    fn child(dir: PathBuf) -> Result<PathBuf> {
        if workspace::resolve(dir.clone()).map_err(|_| BAD)? != dir {
            return Err(BAD);
        }
        Ok(dir)
    }
    pub fn role(&self, id: &str) -> Result<(Self, V)> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(INVALID);
        }
        let state = self.config("roles")?.value;
        let role = list(&state["roles"])
            .iter()
            .find(|x| x["id"] == id)
            .ok_or(Code::NOT_FOUND)?;
        Ok((
            Self {
                home: self.home.clone(),
                role: Some(id.into()),
                automation: false,
            },
            role.clone(),
        ))
    }
    pub fn todos(&self, id: &str) -> Result<File> {
        self.session(id, false)?;
        File::load(
            Self::child(self.memory()?.join("todos"))?.join(format!("{id}.json")),
            json!({"session_id":id,"items":[]}),
        )
    }
    pub fn config(&self, name: &str) -> Result<File> {
        let dir = self.path("DATA_DIR", self.home.join("data"))?;
        let path = self.path(
            &format!("{}_FILE", name.to_uppercase()),
            dir.join(format!("{name}.json")),
        )?;
        File::load(path, json!({}))
    }
    pub fn child_session(&self, parent: &str, id: &str, workspace: &V) -> Result<File> {
        if parent.is_empty()
            || parent.starts_with('.')
            || !parent
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || uuid::Uuid::parse_str(id).is_err()
        {
            return Err(INVALID);
        }
        let dir = Self::child(self.memory()?.join("subagents").join(parent))?;
        let file = File::load(
            dir.join(format!("{id}.json")),
            json!({"session_id":id,"workspace_id":workspace,"parent_session_id":parent,"turns":0,"messages":[],"display_messages":[],"usage":{}}),
        )?;
        if file.value["session_id"] != id
            || file.value["parent_session_id"] != parent
            || !file.value["messages"].is_array()
            || !file.value["display_messages"].is_array()
            || (!workspace.is_null() && file.value["workspace_id"] != *workspace)
        {
            return Err(BAD);
        }
        Ok(file)
    }
    pub fn session(&self, id: &str, create: bool) -> Result<File> {
        if id.is_empty()
            || id.len() > 128
            || id.starts_with('.')
            || id.ends_with('.')
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        {
            return Err(INVALID);
        }
        let mut f = File::load(self.memory()?.join(format!("{id}.json")), json!({}))?;
        if create {
            if f.original.is_some() {
                return Err(Code::CONFLICT);
            }
            let now = chrono::Utc::now().to_rfc3339();
            f.value = json!({"session_id":id,"created_at":now,"updated_at":now,"messages":[],"display_messages":[],"turns":0,"compactions":0,"compaction_log":[],"title":"","workspace_id":"","usage":{}});
        } else {
            if f.original.is_none() {
                return Err(Code::NOT_FOUND);
            }
            let s = &mut f.value;
            if s["session_id"] != id || !s["messages"].is_array() {
                return Err(BAD);
            }
            if s["display_messages"].is_null() {
                s["display_messages"] = s["messages"].clone()
            }
            if !s["display_messages"].is_array() {
                return Err(BAD);
            }
        }
        Ok(f)
    }
    pub fn sessions(&self, filter: Option<&str>) -> Result<Vec<V>> {
        let mut rows = vec![];
        let dir = match fs::read_dir(self.memory()?) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(rows),
            Err(_) => return Err(BAD),
        };
        for entry in dir {
            let path = entry.map_err(|_| BAD)?.path();
            if let Some(id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".json"))
            {
                if let Ok(f) = self.session(id, false) {
                    if filter.is_none_or(|w| w.is_empty() || f.value["workspace_id"] == w) {
                        rows.push(summary(&f.value))
                    }
                } else {
                    eprintln!("已跳过无法读取的会话记录。")
                }
            }
        }
        rows.sort_by(|a, b| {
            (&b["pinned"].as_bool(), string(&b["updated_at"]))
                .cmp(&(&a["pinned"].as_bool(), string(&a["updated_at"])))
        });
        Ok(rows)
    }
    pub fn workspace(&self, id: &str) -> Result<PathBuf> {
        let w = self.config("workspace")?.value;
        list(&w["workspaces"])
            .iter()
            .find(|x| x["id"] == id && !string(&x["path"]).is_empty())
            .map(|x| PathBuf::from(string(&x["path"])))
            .ok_or(Code::NOT_FOUND)
    }
    pub fn policies(&self, path: Option<&Path>) -> Result<[V; 2]> {
        let user = self.config("permissions")?.value;
        let mut project = json!({});
        if let Some(root) = path {
            let file = root.join(".alembic/permissions.json");
            if workspace::resolve(file.clone()).map_err(|_| BAD)?
                != workspace::resolve(root.into())
                    .map_err(|_| BAD)?
                    .join(".alembic/permissions.json")
            {
                return Err(BAD);
            }
            project = File::load(file, json!({}))?.value;
        }
        let policies = [user, project];
        crate::policy::decide(&policies, "*", &["."], "build", true)?;
        Ok(policies)
    }
    pub fn enabled(&self, path: Option<&Path>) -> Result<Vec<V>> {
        let settings = self.config("tools")?.value;
        let policies = self.policies(path)?;
        let mut out = vec![];
        if settings.get("tools").is_some_and(|v| !v.is_object()) {
            return Err(BAD);
        }
        let sandbox_ready = sandbox_status()["ready"] == true;
        for t in list(&tools::http_catalog()) {
            let name = string(&t["name"]);
            if (t["exec"] == true || t["process"] == true) && !sandbox_ready {
                continue;
            }
            let enabled = match settings["tools"].get(tools::entry(t)).or_else(|| {
                if t["name"] == "generate_image"
                    || t["network"] == true
                    || t["name"] == "read_document"
                    || t["scope"].is_string()
                    || t["exec"] == true
                    || t["process"] == true
                {
                    return None;
                }
                settings["tools"].get(if tools::is_write(name) {
                    "file_write"
                } else {
                    "file_read"
                })
            }) {
                None => t["default_enabled"] != false,
                Some(entry) => entry["enabled"].as_bool().ok_or(BAD)?,
            };
            if enabled
                && crate::policy::decide(&policies, name, &[""], "build", true)?
                    != crate::policy::Decision::Deny
            {
                out.push(t.clone())
            }
        }
        Ok(out)
    }
    pub fn bootstrap(&self) -> Result<V> {
        let models = self.config("models")?;
        let mut out = providers(&models.value)?;
        let w = self.config("workspace")?.value;
        let mut prefs = json!({"theme":"light","permission_mode":"build","terminal":"powershell","transcript_view":"standard","collapse_timing":"completion","link_target":"sidebar","developer_tools":false,"compact_keep_first_turn":false,"subagent_models":{},"custom_system_prompt":""});
        let saved = self.config("preferences")?.value;
        for (k, v) in prefs.as_object_mut().unwrap() {
            if let Some(x) = saved.get(k) {
                *v = x.clone()
            }
        }
        let active = list(&w["workspaces"])
            .iter()
            .find(|item| item["id"] == w["active_id"])
            .and_then(|item| item["path"].as_str())
            .map(Path::new);
        let enabled = self.enabled(active)?;
        let config = self.config("tools")?.value;
        let tools:Vec<_>=list(&tools::http_catalog()).iter().filter(|t|t["name"]!="send_message").map(|t|{
 let n=&t["name"];let entry=tools::entry(t);json!({"name":entry,"label":t["label"].as_str().unwrap_or(entry),"description":t["description"],"enabled":enabled.contains(t),"default_enabled":t["default_enabled"]!=false,"capability":tools::capability(t),"risk":if t["exec"]==true{"exec"}else if t["read_only"]==true{"read"}else{"write"},"fields":tools::fields(t,&config["tools"][entry]["config"]),"timeout":t["timeout"],"defer":t["defer"]==true,"tool_names":if n=="praise_subagent"{json!([])}else if n=="agent"{json!(["agent","send_message"])}else{json!([n])}})
 }).collect();
        out["first_run"] = json!(models.original.is_none());
        out["needs_setup"] = json!(out["active_model"].is_null());
        out["workspaces"] = json!(
            list(&w["workspaces"])
                .iter()
                .map(|x| pick(x, "id name path created_at"))
                .collect::<Vec<_>>()
        );
        out["active_workspace_id"] = json!(string(&w["active_id"]));
        out["preferences"] = prefs;
        out["tools"] = json!(tools);
        out["terminals"] = crate::sandbox::terminals();
        out["sandbox"] = sandbox_status();
        out["sessions"] = json!(self.sessions(None)?);
        Ok(out)
    }
}
pub fn selected(m: &V) -> Result<(&V, &V)> {
    let p = list(&m["providers"])
        .iter()
        .find(|p| p["id"] == m["active_provider_id"] && p["id"].is_string())
        .ok_or(INVALID)?;
    let model = list(&p["models"])
        .iter()
        .find(|x| {
            x["id"] == m["active_model_id"]
                && x["id"].is_string()
                && matches!(string(&x["kind"]), "" | "chat")
                && !string(&x["model"]).is_empty()
        })
        .ok_or(INVALID)?;
    Ok((p, model))
}
pub fn providers(m: &V) -> Result<V> {
    if m.get("providers").is_some_and(|v| !v.is_array()) {
        return Err(BAD);
    }
    let mut out = json!({"providers":[],"active_provider_id":m["active_provider_id"],"active_model_id":m["active_model_id"],"active_model":null});
    for p in list(&m["providers"]) {
        let mut public = pick(p, "id name provider base_url api_mode updated_at");
        let set = !string(&p["api_key"]).is_empty();
        public["api_key_set"] = json!(set);
        public["api_key_hint"] = json!(if set { "••••" } else { "" });
        public["models"] = json!([]);
        for x in p["models"].as_array().ok_or(BAD)? {
            let mut model = pick(
                x,
                "id model name kind thinking thinking_levels temperature supports_reasoning supports_images context_length max_output_tokens",
            );
            if model["thinking_levels"].is_null() {
                model["thinking_levels"] = json!(["none"])
            }
            if model["thinking"].is_null() {
                model["thinking"] = json!("none")
            }
            if model["kind"].is_null() {
                model["kind"] = json!("chat")
            }
            public["models"].as_array_mut().unwrap().push(model.clone());
            if selected(m).is_ok_and(|(a, b)| a == p && b == x) {
                model["provider_id"] = p["id"].clone();
                model["provider_name"] = p["name"].clone();
                for k in [
                    "base_url",
                    "provider",
                    "api_mode",
                    "api_key_set",
                    "api_key_hint",
                ] {
                    model[k] = public[k].clone()
                }
                out["active_model"] = model;
            }
        }
        out["providers"].as_array_mut().unwrap().push(public);
    }
    Ok(out)
}
pub fn summary(s: &V) -> V {
    let mut out = pick(s, "updated_at workspace_id");
    out["id"] = s["session_id"].clone();
    out["title"] = json!(if string(&s["title"]).is_empty() {
        "新对话"
    } else {
        string(&s["title"])
    });
    for k in ["pinned", "archived"] {
        out[k] = json!(s[k].as_bool().unwrap_or(false))
    }
    for k in ["turns", "compactions"] {
        out[k] = json!(s[k].as_u64().unwrap_or(0))
    }
    out["messages"] = json!(list(&s["display_messages"]).len());
    out
}
pub fn visible(m: &V) -> V {
    let d = &m["data"];
    let kw = &d["additional_kwargs"];
    let role = match string(&m["type"]) {
        "ai" => "assistant",
        "human" => "user",
        x => x,
    };
    let mut v = json!({"role":role,"content":d["content"]});
    for (k, to) in [
        ("alembic_images", "images"),
        ("alembic_stopped", "stopped"),
        ("alembic_internal", "internal"),
        ("alembic_error", "error"),
        ("alembic_time", "time"),
        ("reasoning_content", "reasoning"),
        ("alembic_recovery", "recovery"),
        ("alembic_recovery_id", "recovery_id"),
    ] {
        if let Some(x) = kw.get(k) {
            v[to] = x.clone()
        }
    }
    if role == "tool" {
        v["tool_name"] = d["name"].clone();
        v["tool_call_id"] = d["tool_call_id"].clone()
    }
    if !list(&d["tool_calls"]).is_empty() {
        v["tool_calls"] = d["tool_calls"].clone()
    }
    v
}
pub struct Staged {
    path: PathBuf,
    temporary: PathBuf,
    committed: bool,
}
impl Staged {
    pub fn commit(mut self) {
        self.committed = true;
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        // 配置提交失败时先恢复原会话。若外部程序已创建同名文件，保留暂存副本。
        if !self.committed && fs::hard_link(&self.temporary, &self.path).is_err() {
            eprintln!("恢复会话失败，已保留暂存副本。");
            return;
        }
        if fs::remove_file(&self.temporary).is_err() {
            eprintln!("暂存文件清理失败。")
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_write_on_conflict_or_failure() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let p = dir.path().join("file");
        fs::write(&p, "{}").unwrap();
        let file = File::load(p.clone(), V::Null).unwrap();
        fs::write(&p, "[]").unwrap();
        assert_eq!(file.save(), Err(Code::CONFLICT));
        assert_eq!(fs::read(&p).unwrap(), b"[]");
        let f = File::load(p.join("child"), json!({}));
        assert!(f.is_err() || f.unwrap().save().is_err());
    }
}
