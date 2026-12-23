#[path = "mcp.rs"]
pub(crate) mod client;
use super::*;
use axum::{http::Method, routing::put};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Read,
    path::{Path as FsPath, PathBuf},
};

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/api/extensions", get(snapshot))
        .route("/api/extensions/pick-directory", post(pick_directory))
        .route("/api/extensions/refresh", post(snapshot))
        .route("/api/extensions/directories", put(save_dirs))
        .route("/api/extensions/skills/{id}", axum::routing::patch(toggle))
        .route("/api/extensions/mcp/{id}", put(mcp).delete(mcp))
}
async fn pick_directory() -> Data {
    #[cfg(windows)]
    {
        let path = tokio::task::spawn_blocking(|| {
            rfd::FileDialog::new()
                .set_title("选择插件目录")
                .pick_folder()
        })
        .await
        .map_err(|_| BAD)?;
        Ok(Json(
            json!({"cancelled":path.is_none(),"path":path.unwrap_or_default()}),
        ))
    }
    #[cfg(not(windows))]
    {
        Err(Code::NOT_IMPLEMENTED)
    }
}
const FIELDS: [&str; 3] = ["tools", "mcp", "skills"];
fn config(db: &Store) -> Result<File> {
    let mut file = db.config("extensions")?;
    for field in ["directories", "mcp", "skills"] {
        if file.value.get(field).is_none() {
            file.value[field] = json!({})
        }
        if !file.value[field].is_object() {
            return Err(BAD);
        }
    }
    for kind in FIELDS {
        if file.value["directories"].get(kind).is_none() {
            file.value["directories"][kind] = json!([db.home.join("extensions").join(kind)])
        }
    }
    Ok(file)
}
pub(crate) fn regular(path: &FsPath) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.is_dir() || meta.is_file()
}
pub(crate) fn text(path: &FsPath) -> Option<String> {
    if !regular(path) || !path.is_file() {
        return None;
    }
    let mut body = String::new();
    fs::File::open(path)
        .ok()?
        .take(1048577)
        .read_to_string(&mut body)
        .ok()?;
    (body.len() <= 1048576).then_some(body)
}
fn identity(path: &FsPath) -> String {
    let value = path.to_string_lossy();
    if cfg!(windows) {
        value.trim_start_matches(r"\\?\").to_lowercase()
    } else {
        value.into_owned()
    }
}
fn manifest(dir: &FsPath, source: &str, cfg: &V) -> Option<V> {
    let body = text(&dir.join("SKILL.md"))?;
    let mut lines = body.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let mut head = String::new();
    loop {
        let row = lines.next()?;
        if row.trim() == "---" {
            break;
        }
        head.push_str(row);
        head.push('\n');
        if head.len() > 65536 {
            return None;
        }
    }
    let meta: V = serde_yaml_ng::from_str(&head).ok()?;
    let name = meta["name"].as_str()?;
    if dir.file_name()?.to_str() != Some(name)
        || name.to_lowercase() != name
        || name.contains("--")
        || name.starts_with('-')
        || name.ends_with('-')
        || name.chars().count() > 64
        || !name.chars().all(|c| c.is_alphanumeric() || c == '-')
    {
        return None;
    }
    let desc = meta["description"].as_str()?;
    if desc.trim().is_empty() || desc.chars().count() > 1024 {
        return None;
    }
    let id = format!("skill-{:x}", Sha256::digest(identity(dir)));
    let enabled = cfg["skills"].get(&id).is_none_or(|v| v == true);
    Some(
        json!({"id":id,"name":name,"description":desc,"path":dir,"source":source,"enabled":enabled,"license":meta["license"],"compatibility":meta["compatibility"]}),
    )
}
pub(crate) fn discover(db: &Store) -> Result<V> {
    let cfg = config(db)?.value;
    let mut skills = vec![];
    let mut errors = vec![];
    let mut visited = HashSet::new();
    let mut pending = list(&cfg["directories"]["skills"])
        .iter()
        .map(|p| (PathBuf::from(string(p)), "plugin"))
        .collect::<Vec<_>>();
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        let bundled = parent.join("extensions/builtin/skills");
        if bundled.is_dir() {
            pending.push((bundled, "builtin"))
        } else if parent.parent().and_then(FsPath::file_name)
            == Some(std::ffi::OsStr::new("target"))
        {
            let development = parent.join("../../../../extensions/builtin/skills");
            if development.is_dir() {
                pending.push((development, "builtin"))
            }
        }
    }
    while let Some((path, source)) = pending.pop() {
        if visited.len() >= 10000 {
            errors.push(json!({"path":path,"message":"目录数量超限"}));
            break;
        }
        if !path.is_absolute() || !regular(&path) || !path.is_dir() {
            continue;
        }
        let Ok(dir) = path.canonicalize() else {
            continue;
        };
        if !visited.insert(dir.clone()) {
            continue;
        }
        if dir.join("SKILL.md").exists() {
            if let Some(skill) = manifest(&dir, source, &cfg) {
                skills.push(skill)
            } else {
                errors.push(json!({"path":path,"message":"技能清单无效"}))
            }
            continue;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for e in entries.take(10000).flatten() {
                if pending.len() + visited.len() >= 10000 {
                    break;
                }
                if e.file_type().is_ok_and(|t| t.is_dir()) && regular(&e.path()) {
                    pending.push((e.path(), source))
                }
            }
        }
    }
    skills.sort_by_key(|x| string(&x["id"]).to_owned());
    let mut definitions = BTreeMap::new();
    for root in list(&cfg["directories"]["mcp"]) {
        let path = FsPath::new(string(root));
        if !path.is_absolute() || !regular(path) {
            continue;
        }
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.take(1000).flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let raw = text(&path)
                    .and_then(|b| serde_json::from_str::<V>(&b).ok())
                    .unwrap_or_default();
                let Some(items) = raw["mcpServers"].as_object() else {
                    errors.push(json!({"path":path,"message":"MCP 清单无效"}));
                    continue;
                };
                for (id, server) in items {
                    definitions
                        .entry(id.clone())
                        .or_insert_with(|| server.clone());
                }
            }
        }
    }
    for (id, patch) in cfg["mcp"].as_object().ok_or(BAD)? {
        let row = definitions.entry(id.clone()).or_insert(json!({}));
        if let (Some(map), Some(values)) = (row.as_object_mut(), patch.as_object()) {
            map.extend(values.clone())
        }
    }
    let mut servers = vec![];
    for (id, server) in definitions {
        if !server.is_object() || server["deleted"] == true {
            continue;
        }
        let mut public = pick(&server, "name transport command timeout");
        public["id"] = json!(id);
        public["source"] = json!("plugin");
        if public["name"].is_null() {
            public["name"] = json!(id)
        }
        if public["transport"].is_null() {
            public["transport"] = json!("stdio")
        }
        if let Ok(mut url) = reqwest::Url::parse(string(&server["url"])) {
            url.set_query(None);
            url.set_fragment(None);
            let _ = url.set_password(None);
            let _ = url.set_username("");
            public["url"] = json!(url.as_str())
        }
        public["enabled"] = json!(cfg["mcp"][&id]["enabled"] == true);
        public["status"] = json!(if public["enabled"] == true {
            if client::validate(&cfg["mcp"][&id]).is_ok() {
                "configured"
            } else {
                "unavailable"
            }
        } else {
            "disabled"
        });
        servers.push(public)
    }
    Ok(json!({"skills":skills,"mcp":servers,"directories":cfg["directories"],"errors":errors}))
}
async fn snapshot(State(s): State<App>) -> Data {
    tokio::task::spawn_blocking(move || discover(&s.db))
        .await
        .map_err(|_| BAD)?
        .map(Json)
}
async fn save_dirs(State(s): State<App>, Json(body): Json<V>) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    let mut f = config(&s.db)?;
    for kind in FIELDS {
        let dirs = body[kind].as_array().ok_or(INVALID)?;
        if dirs.len() > 100
            || dirs
                .iter()
                .any(|v| !FsPath::new(string(v)).is_absolute() || string(v).contains('\0'))
        {
            return Err(INVALID);
        }
        f.value["directories"][kind] = json!(dirs)
    }
    f.save()?;
    discover(&s.db).map(Json)
}
async fn toggle(State(s): State<App>, Path(id): Path<String>, Json(body): Json<V>) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    if !list(&discover(&s.db)?["skills"])
        .iter()
        .any(|x| x["id"] == id)
    {
        return Err(Code::NOT_FOUND);
    }
    let mut f = config(&s.db)?;
    f.value["skills"][id] = json!(body["enabled"].as_bool().ok_or(INVALID)?);
    f.save()?;
    discover(&s.db).map(Json)
}
async fn mcp(
    State(s): State<App>,
    Path(id): Path<String>,
    method: Method,
    body: axum::body::Bytes,
) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(INVALID);
    }
    let mut f = config(&s.db)?;
    if method == Method::DELETE {
        f.value["mcp"][id] = json!({"deleted":true})
    } else {
        let patch: V = serde_json::from_slice(&body).map_err(|_| INVALID)?;
        if !patch.is_object() || patch.get("enabled").is_some_and(|x| !x.is_boolean()) {
            return Err(INVALID);
        }
        let mut saved = f.value["mcp"].get(&id).cloned().unwrap_or(json!({}));
        let values = pick(
            &patch,
            "name transport command args url env headers timeout oauth",
        );
        saved
            .as_object_mut()
            .ok_or(BAD)?
            .extend(values.as_object().ok_or(INVALID)?.clone());
        saved["enabled"] = json!(patch["enabled"] == true);
        saved["deleted"] = json!(false);
        if saved["enabled"] == true {
            client::validate(&saved)?;
        }
        f.value["mcp"][id] = saved;
    }
    f.save()?;
    discover(&s.db).map(Json)
}
pub(crate) fn read(db: &Store, args: &V, resource: bool) -> crate::Result<String> {
    let unavailable =
        || crate::ToolError::new("skill_unavailable", "Skill or resource unavailable.");
    let snapshot = discover(db).map_err(|_| unavailable())?;
    let id = args["skill"].as_str().ok_or_else(unavailable)?;
    let mut matches = list(&snapshot["skills"])
        .iter()
        .filter(|s| s["enabled"] == true && (s["id"] == id || s["name"] == id));
    let skill = matches.next().ok_or_else(unavailable)?;
    if matches.next().is_some() {
        return Err(unavailable());
    }
    let root = PathBuf::from(string(&skill["path"]));
    let path = if resource {
        args["path"].as_str().ok_or_else(unavailable)?
    } else {
        "SKILL.md"
    };
    let mut target = root.clone();
    for c in FsPath::new(path).components() {
        match c {
            std::path::Component::CurDir => continue,
            std::path::Component::Normal(p) => {
                let name = p.to_str().ok_or_else(unavailable)?;
                if name.contains([':', '\\'])
                    || name.ends_with([' ', '.'])
                    || name.starts_with('.')
                    || name.to_ascii_lowercase().ends_with(".key")
                {
                    return Err(unavailable());
                }
                target.push(p);
                if !regular(&target) {
                    return Err(unavailable());
                }
            }
            _ => return Err(unavailable()),
        }
    }
    if !target.canonicalize().is_ok_and(|p| p.starts_with(&root)) {
        return Err(unavailable());
    }
    if target.is_dir() {
        let mut names = fs::read_dir(target)
            .map_err(|_| unavailable())?
            .take(1000)
            .flatten()
            .filter(|e| regular(&e.path()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        names.sort();
        return Ok(names.join("\n"));
    }
    text(&target).ok_or_else(unavailable)
}
