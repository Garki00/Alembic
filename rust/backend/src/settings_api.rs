use super::*;
#[path = "folders.rs"]
mod folders;
use crate::tools;
use axum::{
    extract::OriginalUri,
    http::Method,
    routing::{delete, patch, put},
};
use folders::{browse, pick_workspace};

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/api/tools", get(settings))
        .route("/api/tools/{name}", put(update_tool))
        .route("/api/preferences", get(settings).put(preferences))
        .route("/api/permissions", get(permissions).put(update_rules))
        .route("/api/providers", post(save_provider))
        .route("/api/providers/fetch", post(fetch_models))
        .route("/api/providers/{id}", delete(delete_provider))
        .route(
            "/api/providers/{provider}/models/{model}/thinking",
            patch(thinking),
        )
        .route("/api/workspaces", post(add_workspace))
        .route("/api/workspaces/browse", get(browse))
        .route("/api/workspaces/pick", post(pick_workspace))
        .route(
            "/api/workspaces/{id}",
            patch(rename_workspace).delete(remove_workspace),
        )
        .route("/api/prompts", get(custom).post(custom))
        .route("/api/prompts/{id}", put(custom).delete(custom))
        .route("/api/prompts/select", post(custom))
        .route("/api/roles", get(custom).post(custom))
        .route("/api/roles/{id}", put(custom).delete(custom))
}
fn uid() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn required(v: &V) -> Result<&str> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(INVALID)
}
fn rows<'a>(value: &'a mut V, key: &str) -> Result<&'a mut Vec<V>> {
    if value.get(key).is_none() {
        value[key] = json!([])
    }
    value[key].as_array_mut().ok_or(BAD)
}
async fn settings(State(s): State<App>, uri: OriginalUri) -> Data {
    Ok(Json(pick(
        &s.db.bootstrap()?,
        uri.path().trim_start_matches("/api/"),
    )))
}
async fn update_tool(State(s): State<App>, Path(name): Path<String>, Json(body): Json<V>) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let catalog = tools::http_catalog();
    let tool = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|t| tools::entry(t) == name)
        .ok_or(Code::NOT_FOUND)?;
    let mut f = s.db.config("tools")?;
    let setting = &mut f.value["tools"];
    if !(setting.is_object() || setting.is_null())
        || !(setting[&name].is_null() || setting[&name].is_object())
    {
        return Err(BAD);
    }
    let item = &mut setting[&name];
    let enabled = body
        .get("enabled")
        .map_or_else(
            || {
                item.get("enabled")
                    .map_or(Some(tool["default_enabled"] != false), V::as_bool)
            },
            V::as_bool,
        )
        .ok_or(INVALID)?;
    item["enabled"] = json!(enabled);
    let config = &mut item["config"];
    if !config.is_null() && !config.is_object() {
        return Err(BAD);
    }
    let valid = |key: &str| list(&tool["fields"]).iter().any(|f| f["key"] == key);
    if let Some(keys) = body.get("clear") {
        for key in keys.as_array().ok_or(INVALID)? {
            let k = required(key)?;
            if !valid(k) {
                return Err(INVALID);
            }
            config[k] = json!("");
        }
    }
    if let Some(values) = body.get("config") {
        for (k, v) in values.as_object().ok_or(INVALID)? {
            if !valid(k) {
                return Err(INVALID);
            }
            let value = v.as_str().ok_or(INVALID)?;
            if !value.trim().is_empty() {
                config[k] = v.clone()
            }
        }
    }
    f.save()?;
    Ok(Json(pick(&s.db.bootstrap()?, "tools")))
}
async fn preferences(State(s): State<App>, Json(body): Json<V>) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let mut f = s.db.config("preferences")?;
    let current = s.db.bootstrap()?;
    for (k, v) in body.as_object().ok_or(INVALID)? {
        let default = current["preferences"].get(k).ok_or(INVALID)?;
        if k == "terminal" && !crate::sandbox::TERMINALS.contains(&string(v)) {
            return Err(INVALID);
        }
        if v.is_null() || std::mem::discriminant(default) != std::mem::discriminant(v) {
            return Err(INVALID);
        }
        if k == "permission_mode" && !matches!(string(v), "plan" | "build" | "edit" | "yolo") {
            return Err(INVALID);
        }
        f.value[k] = v.clone();
    }
    f.save()?;
    Ok(Json(pick(&s.db.bootstrap()?, "preferences")))
}
fn normalized(p: &V, project: bool) -> V {
    let r = p.get("rules").unwrap_or(p);
    json!({"version":1,"rules":{"deny":list(&r["deny"]),"ask":list(&r["ask"]),"allow":if project{&[][..]}else{list(&r["allow"])}}})
}
async fn permissions(State(s): State<App>, Query(q): Query<HashMap<String, String>>) -> Data {
    let path = q
        .get("workspace_id")
        .filter(|x| !x.is_empty())
        .map(|id| s.db.workspace(id))
        .transpose()?;
    let [user, project] = s.db.policies(path.as_deref())?;
    Ok(Json(
        json!({"rules":normalized(&user,false),"project_rules":normalized(&project,true)}),
    ))
}
async fn update_rules(State(s): State<App>, Json(body): Json<V>) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let mut f = s.db.config("permissions")?;
    let rules = &body["rules"];
    for k in ["allow", "deny", "ask"] {
        for r in rules[k].as_array().ok_or(INVALID)? {
            required(&r["tool"])?;
            if r.get("content")
                .is_some_and(|v| !v.is_string() || string(v).len() > 2048)
            {
                return Err(INVALID);
            }
        }
    }
    f.value = normalized(rules, false);
    f.save()?;
    Ok(Json(json!({"rules":f.value})))
}
async fn custom(
    State(s): State<App>,
    uri: OriginalUri,
    method: Method,
    Path(args): Path<HashMap<String, String>>,
    body: axum::body::Bytes,
) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let kind = if uri.path().starts_with("/api/prompts") {
        "prompts"
    } else {
        "roles"
    };
    let prompt = kind == "prompts";
    let mut f = s.db.config(kind)?;
    if prompt && f.value.get("selected").is_none() {
        f.value["selected"] = json!("")
    }
    let items = rows(&mut f.value, kind)?;
    if method == Method::GET {
        return Ok(Json(f.value));
    }
    let input: V = if body.is_empty() {
        V::Null
    } else {
        serde_json::from_slice(&body).map_err(|_| INVALID)?
    };
    if uri.path() == "/api/prompts/select" {
        let id = input["id"].as_str().ok_or(INVALID)?;
        if !id.is_empty() && !items.iter().any(|p| p["id"] == id) {
            return Err(Code::NOT_FOUND);
        }
        f.value["selected"] = json!(id);
    } else {
        let id = args.get("id").cloned().unwrap_or_else(uid);
        let pos = items.iter().position(|p| p["id"] == id);
        if method != Method::POST && pos.is_none() {
            return Err(Code::NOT_FOUND);
        }
        if method == Method::DELETE {
            items.remove(pos.ok_or(Code::NOT_FOUND)?);
            if prompt && f.value["selected"] == id {
                f.value["selected"] = json!("")
            }
        } else {
            let mut item = json!({"id":id,"name":required(&input["name"])?,"updated_at":chrono::Utc::now().to_rfc3339()});
            if prompt {
                item["content"] = json!(required(&input["content"])?)
            } else {
                item["description"] = json!(required(&input["description"])?);
                let avatar = string(&input["avatar"]);
                if !avatar.is_empty()
                    && !regex::Regex::new(r"^data:image/(png|jpe?g);base64,[A-Za-z0-9+/]+=*$")
                        .unwrap()
                        .is_match(avatar)
                {
                    return Err(INVALID);
                }
                item["avatar"] = json!(avatar);
                item["attributes"] = json!(
                    list(&input["attributes"])
                        .iter()
                        .map(|a| pick(a, "key value"))
                        .collect::<Vec<_>>()
                )
            }
            if let Some(i) = pos {
                items[i] = item
            } else {
                items.push(item)
            }
        }
    }
    f.save()?;
    Ok(Json(f.value))
}
async fn add_workspace(State(s): State<App>, Json(body): Json<V>) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let path = std::path::PathBuf::from(required(&body["path"])?);
    if !path.is_absolute() {
        return Err(INVALID);
    }
    crate::Workspace::open(path.clone()).map_err(|_| Code::FORBIDDEN)?;
    let mut w = s.db.config("workspace")?;
    let items = rows(&mut w.value, "workspaces")?;
    if items.iter().any(|x| x["path"] == body["path"]) {
        return Err(Code::CONFLICT);
    }
    let entry = json!({"id":uid(),"name":path.file_name().unwrap_or_default().to_string_lossy(),"path":path,"created_at":chrono::Utc::now().to_rfc3339()});
    items.push(entry.clone());
    w.value["active_id"] = entry["id"].clone();
    w.value["version"] = json!(2);
    w.save()?;
    w.value["workspace"] = entry;
    Ok(Json(w.value))
}
async fn rename_workspace(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(body): Json<V>,
) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let mut w = s.db.config("workspace")?;
    let item = rows(&mut w.value, "workspaces")?
        .iter_mut()
        .find(|x| x["id"] == id)
        .ok_or(Code::NOT_FOUND)?;
    item["name"] = json!(required(&body["name"])?);
    let out = item.clone();
    w.save()?;
    w.value["workspace"] = out;
    Ok(Json(w.value))
}
fn refresh(m: &mut V) {
    if selected(m).is_ok() {
        return;
    }
    let next = list(&m["providers"])
        .iter()
        .find_map(|p| {
            list(&p["models"])
                .iter()
                .find(|x| x["kind"] != "image")
                .map(|x| (p["id"].clone(), x["id"].clone()))
        })
        .unwrap_or_default();
    m["active_provider_id"] = next.0;
    m["active_model_id"] = next.1;
}
async fn save_provider(State(s): State<App>, Json(body): Json<V>) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let mut m = s.db.config("models")?;
    let providers_list = rows(&mut m.value, "providers")?;
    let pos = providers_list
        .iter()
        .position(|p| p["id"].is_string() && p["id"] == body["id"]);
    let mut p = pos
        .map(|i| providers_list[i].clone())
        .unwrap_or_else(|| json!({"id":uid()}));
    let base = required(&body["base_url"])?;
    let url = reqwest::Url::parse(base).map_err(|_| INVALID)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.password().is_some()
        || !url.username().is_empty()
        || url.query().is_some()
    {
        return Err(INVALID);
    }
    let key = string(&body["api_key"]).trim();
    if key.is_empty() {
        if pos.is_none() || p["base_url"] != base {
            return Err(INVALID);
        }
    } else {
        p["api_key"] = json!(key)
    }
    // 首次配置与供应商编辑共用可选显示名称，留空时由界面显示供应商模板名称。
    p["name"] = match body.get("name") {
        None => json!(""),
        Some(value) => json!(value.as_str().ok_or(INVALID)?.trim()),
    };
    p["base_url"] = json!(base);
    p["api_mode"] = json!(string(&body["api_mode"]));
    p["provider"] = json!(string(&body["provider"]));
    if !matches!(
        crate::protocol::mode(&p),
        "openai" | "anthropic" | "openai-responses"
    ) {
        return Err(INVALID);
    }
    if body["models"].is_array() {
        let mut models = vec![];
        for row in list(&body["models"]) {
            let mut item = pick(
                row,
                "model name kind thinking thinking_levels temperature supports_reasoning supports_images context_length max_output_tokens",
            );
            let model = required(&row["model"])?;
            if string(&item["name"]).is_empty() {
                item["name"] = json!(model)
            }
            if item["kind"].is_null() {
                item["kind"] = json!("chat")
            }
            if !matches!(string(&item["kind"]), "image" | "chat") {
                return Err(INVALID);
            }
            item["id"] = json!(
                row["id"]
                    .as_str()
                    .filter(|x| !x.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(uid)
            );
            if models.iter().any(|x: &V| x["id"] == item["id"]) {
                return Err(INVALID);
            }
            models.push(item)
        }
        p["models"] = json!(models)
    }
    if list(&p["models"]).is_empty() {
        return Err(INVALID);
    }
    p["updated_at"] = json!(chrono::Utc::now().to_rfc3339());
    let id = p["id"].clone();
    if let Some(i) = pos {
        providers_list[i] = p
    } else {
        providers_list.push(p)
    }
    refresh(&mut m.value);
    let mut out = providers(&m.value)?;
    out["provider"] = list(&out["providers"])
        .iter()
        .find(|p| p["id"] == id)
        .cloned()
        .ok_or(BAD)?;
    m.save()?;
    Ok(Json(out))
}
async fn delete_provider(State(s): State<App>, Path(id): Path<String>) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let mut m = s.db.config("models")?;
    let items = rows(&mut m.value, "providers")?;
    let pos = items
        .iter()
        .position(|p| p["id"] == id)
        .ok_or(Code::NOT_FOUND)?;
    items.remove(pos);
    refresh(&mut m.value);
    let out = providers(&m.value)?;
    m.save()?;
    Ok(Json(out))
}
async fn thinking(
    State(s): State<App>,
    Path((p, m)): Path<(String, String)>,
    Json(body): Json<V>,
) -> Data {
    let _lock = s.selection.lock().map_err(|_| BAD)?;
    let mut f = s.db.config("models")?;
    let provider = rows(&mut f.value, "providers")?
        .iter_mut()
        .find(|x| x["id"] == p)
        .ok_or(Code::NOT_FOUND)?;
    let model = rows(provider, "models")?
        .iter_mut()
        .find(|x| x["id"] == m && x["kind"] != "image")
        .ok_or(Code::NOT_FOUND)?;
    let level = required(&body["thinking"])?;
    if !matches!(level, "none" | "low" | "high" | "max")
        || (!list(&model["thinking_levels"]).is_empty()
            && !list(&model["thinking_levels"]).contains(&body["thinking"]))
    {
        return Err(INVALID);
    }
    model["thinking"] = json!(level);
    let out = providers(&f.value)?;
    f.save()?;
    Ok(Json(out))
}
async fn remove_workspace(State(s): State<App>, Path(id): Path<String>) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    let running = s.running.lock().map_err(|_| BAD)?;
    let mut cfg = s.db.config("workspace")?;
    let list = rows(&mut cfg.value, "workspaces")?;
    let pos = list
        .iter()
        .position(|w| w["id"] == id)
        .ok_or(Code::NOT_FOUND)?;
    list.remove(pos);
    let first = list.first().map(|v| v["id"].clone()).unwrap_or(json!(""));
    if cfg.value["active_id"] == id {
        cfg.value["active_id"] = first
    }
    let sessions = s.db.sessions(Some(&id))?;
    let mut staged = vec![];
    for session in &sessions {
        let sid = required(&session["id"])?;
        if running.contains_key(sid) {
            return Err(Code::CONFLICT);
        }
        let todos = s.db.todos(sid)?;
        let file = s.db.session(sid, false)?;
        if file.value["workspace_id"] != id {
            return Err(Code::CONFLICT);
        }
        staged.extend(todos.stage_remove()?);
        staged.extend(file.stage_remove()?);
    }
    cfg.save()?;
    for f in staged {
        f.commit()
    }
    for session in &sessions {
        let sid = string(&session["id"]);
        s.agents.cancel(sid);
        s.processes.stop_session(sid);
        s.approvals.clear(sid);
        s.receipts
            .lock()
            .map_err(|_| BAD)?
            .retain(|(key, _), _| key != sid);
    }
    Ok(Json(
        json!({"ok":true,"removed_sessions":sessions.len(),"workspaces":cfg.value["workspaces"],"active_id":cfg.value["active_id"]}),
    ))
}
async fn fetch_models(State(s): State<App>, Json(body): Json<V>) -> Data {
    let base = required(&body["base_url"])?.trim_end_matches('/');
    let saved = s.db.config("models")?;
    let mut key = string(&body["api_key"]).trim();
    if key.is_empty() {
        let p = list(&saved.value["providers"])
            .iter()
            .find(|p| p["id"].is_string() && p["id"] == body["provider_id"])
            .ok_or(INVALID)?;
        // 只向凭据对应的原地址发送保存的密钥，防止修改 URL 后泄漏。
        if string(&p["base_url"]).trim_end_matches('/') != base {
            return Err(Code::FORBIDDEN);
        }
        key = required(&p["api_key"])?;
    }
    let mut response = s
        .client
        .get(format!("{base}/models"))
        .bearer_auth(key)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| Code::BAD_GATEWAY)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Code::BAD_GATEWAY)? {
        if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
            return Err(Code::BAD_GATEWAY);
        }
        bytes.extend_from_slice(&chunk)
    }
    let data: V = serde_json::from_slice(&bytes).map_err(|_| Code::BAD_GATEWAY)?;
    let mut ids = std::collections::BTreeSet::new();
    let mut metadata = json!({});
    for item in list(data.get("data").or(data.get("models")).unwrap_or(&data)) {
        let id = string(item.get("id").unwrap_or(item));
        if id.is_empty() || id == key {
            continue;
        }
        ids.insert(id);
        let mut meta = json!({});
        for k in ["context_length", "max_output_tokens"] {
            if item[k].is_u64() {
                meta[k] = item[k].clone()
            }
        }
        for k in ["supports_images", "supports_reasoning"] {
            if item[k].is_boolean() {
                meta[k] = item[k].clone()
            }
        }
        if meta != json!({}) {
            metadata[id] = meta
        }
    }
    Ok(Json(
        json!({"base_url":base,"models":ids,"metadata":metadata}),
    ))
}
