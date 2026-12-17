use crate::{chat, store::*};
#[path = "automations/mod.rs"]
mod automations;
#[path = "extensions.rs"]
pub(crate) mod extensions;
#[path = "settings_api.rs"]
mod settings_api;
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, Request, State},
    http::{HeaderMap, StatusCode as Code},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{KeepAlive, Sse},
    },
    routing::{get, post},
};
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    convert::Infallible,
    env,
    sync::{Arc, Mutex},
};
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;
pub(crate) type ReceiptMap =
    Mutex<HashMap<(String, std::path::PathBuf), crate::workspace::Receipts>>;
pub(crate) struct Server {
    pub db: Store,
    pub agents: chat::subagents::Manager,
    pub processes: crate::processes::Processes,
    pub questions: crate::questions::Questions,
    pub approvals: crate::policy::Approvals,
    pub receipts: ReceiptMap,
    pub client: reqwest::Client,
    running: Mutex<HashMap<String, CancellationToken>>,
    selection: Mutex<()>,
    token: String,
}
type App = Arc<Server>;
type Data = Result<Json<V>>;
fn authorized(h: &HeaderMap, key: &str) -> bool {
    if let Some(v) = h.get("authorization") {
        return v.to_str().ok().and_then(|s| s.strip_prefix("Bearer ")) == Some(key);
    }
    h.get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .any(|p| p.trim().strip_prefix("sa_token=") == Some(key))
}
async fn auth(State(s): State<App>, req: Request, next: Next) -> Response {
    if !authorized(req.headers(), &s.token) {
        return (
            Code::UNAUTHORIZED,
            Json(json!({"detail":"需要有效的访问令牌"})),
        )
            .into_response();
    }
    let mut response = next.run(req).await;
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        let detail = match status {
            Code::CONFLICT => "会话正在生成或文件已被修改",
            Code::NOT_FOUND => "资源不存在",
            Code::UNPROCESSABLE_ENTITY => "参数无效或当前后端不支持该模型协议或功能",
            Code::FORBIDDEN => "工作区或工具访问被拒绝",
            _ => "请求失败，请检查配置与数据目录",
        };
        *response.body_mut() = Body::from(json!({"detail":detail}).to_string());
        response.headers_mut().remove("content-length");
        response
            .headers_mut()
            .insert("content-type", "application/json".parse().unwrap());
    }
    response
}
#[tokio::main]
pub async fn serve() -> std::io::Result<()> {
    let invalid = || std::io::Error::other("配置错误");
    let token = env::var("ALEMBIC_TOKEN").map_err(|_| invalid())?;
    if token.trim().is_empty() {
        return Err(invalid());
    }
    let port: u16 = env::var("WEB_PORT")
        .unwrap_or_else(|_| "8000".into())
        .parse()
        .map_err(|_| invalid())?;
    let server = Arc::new(Server {
        questions: Default::default(),
        approvals: Default::default(),
        receipts: Default::default(),
        agents: Default::default(),
        processes: Default::default(),
        db: Store::new().map_err(|_| invalid())?,
        client: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| invalid())?,
        running: Mutex::default(),
        selection: Mutex::default(),
        token,
    });
    let socket = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let router = settings_api::routes()
        .merge(automations::routes(server.clone()).map_err(|_| invalid())?)
        .merge(extensions::routes())
        .route(
            "/api/bootstrap",
            get(|State(s): State<App>| async move { s.db.bootstrap().map(Json) }),
        )
        .route(
            "/api/workspaces",
            get(|State(s): State<App>| async move {
                let b = s.db.bootstrap()?;
                Ok::<_, Code>(Json(
                    json!({"workspaces":b["workspaces"],"active_id":b["active_workspace_id"]}),
                ))
            }),
        )
        .route("/api/workspaces/{id}/activate", post(workspace))
        .route(
            "/api/providers",
            get(|State(s): State<App>| async move {
                providers(&s.db.config("models")?.value).map(Json)
            }),
        )
        .route("/api/providers/{id}/activate", post(model))
        .route("/api/sessions", get(sessions).post(create))
        .route(
            "/api/sessions/{id}",
            axum::routing::patch(patch_session).delete(remove_session),
        )
        .route("/api/sessions/{id}/branch", post(branch))
        .route("/api/sessions/{id}/messages", get(history))
        .route("/api/sessions/{id}/compact", post(compact))
        .route("/api/workspace/files", get(preview))
        .route("/api/workspace/file", get(preview))
        .route(
            "/api/sessions/{id}/todos",
            get(|State(s): State<App>, Path(id): Path<String>| async move {
                s.db.todos(&id).map(|f| Json(f.value))
            }),
        )
        .route("/api/role-chat", post(start_role))
        .route("/api/roles/{role}/sessions", get(role_sessions))
        .route(
            "/api/roles/{role}/sessions/{id}/messages",
            get(role_history),
        )
        .route(
            "/api/roles/{role}/sessions/{id}",
            axum::routing::patch(role_patch).delete(role_delete),
        )
        .route("/api/sessions/{id}/cancel", post(cancel))
        .route(
            "/api/sessions/{id}/attachments",
            post(upload).layer(axum::extract::DefaultBodyLimit::max(20 * 1024 * 1024)),
        )
        .route(
            "/api/sandbox/status",
            get(|| async { Json(crate::store::sandbox_status()) }),
        )
        .route("/api/chat", post(start))
        .route("/api/questions/{id}", post(answer))
        .route("/api/approvals/{id}", post(resolve))
        .route("/api/approvals", get(grants).delete(clear))
        .route("/api/processes/events", get(process_events))
        .route("/api/processes/{id}", get(process_detail))
        .route("/api/processes/{id}/stop", post(stop_process))
        .route("/api/subagents/events", get(agent_events))
        .route(
            "/api/processes",
            get(|State(s): State<App>| async move { Json(s.processes.list(None)) }),
        )
        .route(
            "/api/subagents",
            get(|State(s): State<App>| async move { Json(s.agents.list()) }),
        )
        .route("/api/subagents/{id}", get(agent_detail))
        .route("/api/subagents/{id}/stop", post(stop_agent))
        .route("/",get(|| async {Json(json!({"name":"ALEMBIC API","version":env!("CARGO_PKG_VERSION"),"api":"/api","health":"/api/health","frontend":env::var("FRONTEND_URL").unwrap_or_else(|_|"http://127.0.0.1:5173".into())}))}))
        .layer(middleware::from_fn_with_state(server.clone(), auth))
        .route("/api/health", get(|State(s):State<App>| async move {
            let model=s.db.config("models").ok().map(|f|f.value["active_model_id"].clone());
            Json(json!({"ok":true,"model":model,"time":chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,true)}))
        }))
        .with_state(server);
    println!("http://{}", socket.local_addr()?);
    axum::serve(socket, router).await
}
async fn agent_detail(State(s): State<App>, Path(id): Path<String>) -> Data {
    let mut info = s.agents.get(&id, false).ok_or(Code::NOT_FOUND)?;
    let f =
        s.db.child_session(string(&info["session_id"]), &id, &V::Null)?;
    info["messages"] = json!(
        list(&f.value["display_messages"])
            .iter()
            .map(visible)
            .collect::<Vec<_>>()
    );
    Ok(Json(json!({"subagent":info})))
}
async fn stop_agent(State(s): State<App>, Path(id): Path<String>) -> Data {
    let info = s.agents.get(&id, true).ok_or(Code::NOT_FOUND)?;
    Ok(Json(json!({"ok":true,"subagent":info})))
}
async fn workspace(State(s): State<App>, Path(id): Path<String>) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    let mut w = s.db.config("workspace")?;
    if !list(&w.value["workspaces"]).iter().any(|x| x["id"] == id) {
        return Err(Code::NOT_FOUND);
    }
    w.value["active_id"] = json!(id);
    w.save()?;
    Ok(Json(json!({"ok":true,"active_id":id})))
}
async fn model(State(s): State<App>, Path(id): Path<String>, Json(body): Json<V>) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    let mut m = s.db.config("models")?;
    m.value["active_provider_id"] = json!(id);
    m.value["active_model_id"] = body["model_id"].clone();
    selected(&m.value)?;
    let mut out = providers(&m.value)?;
    out["ok"] = json!(true);
    m.save()?;
    Ok(Json(out))
}
async fn sessions(State(s): State<App>, Query(q): Query<HashMap<String, String>>) -> Data {
    Ok(Json(
        json!({"sessions":s.db.sessions(q.get("workspace_id").map(String::as_str))?}),
    ))
}
async fn create(State(s): State<App>, Json(body): Json<V>) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    let mut id = string(&body["id"]).to_owned();
    if id.is_empty() {
        id = uuid::Uuid::new_v4().to_string()
    }
    let w = string(&body["workspace_id"]);
    if !w.is_empty() {
        s.db.workspace(w)?;
    }
    let mut f = s.db.session(&id, true)?;
    f.value["workspace_id"] = json!(w);
    f.save()?;
    Ok(Json(json!({"session":summary(&f.value)})))
}
async fn history(State(s): State<App>, Path(id): Path<String>) -> Data {
    let f = s.db.session(&id, false)?;
    let mut out = summary(&f.value);
    out["session_id"] = json!(id);
    out["messages"] = json!(
        list(&f.value["display_messages"])
            .iter()
            .map(visible)
            .collect::<Vec<_>>()
    );
    out["usage"] = f.value["usage"].clone();
    out["tokens"] = json!(chat::estimate(list(&f.value["messages"])));
    out["token_source"] = json!("estimate");
    out["compaction_log"] = json!(list(&f.value["compaction_log"]));
    let models = s.db.config("models")?;
    if let Ok((_, m)) = selected(&models.value) {
        out["context_window"] = m["context_length"].clone();
        out["max_tokens"] = m["context_length"].clone()
    }
    Ok(Json(out))
}
async fn cancel(
    State(s): State<App>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Data {
    let running = s.running.lock().map_err(|_| BAD)?;
    let token = running.get(&id);
    if let Some(t) = token {
        t.cancel()
    }
    Ok(Json(
        json!({"ok":true,"cancelled":token.is_some(),"stopped_processes":if q.get("background").is_some_and(|x|x=="0"||x=="false"){0}else{s.agents.cancel(&id);s.processes.stop_session(&id)}}),
    ))
}
async fn start(State(s): State<App>, Json(body): Json<V>) -> Result<Response> {
    run_turn(s, body, None)
}
async fn start_role(State(s): State<App>, Json(body): Json<V>) -> Result<Response> {
    let id = string(&body["role_id"]).to_string();
    let mut input = pick(&body, "session_id message");
    if string(&input["session_id"]).is_empty() {
        input["session_id"] = json!(format!("role-{}", uuid::Uuid::new_v4()))
    }
    run_turn(s, input, Some(id))
}
fn run_turn(s: App, body: V, role: Option<String>) -> Result<Response> {
    let sid = string(&body["session_id"]);
    let id = role
        .as_ref()
        .map_or_else(|| sid.to_owned(), |r| format!("{r}/{sid}"));
    let cancel = CancellationToken::new();
    let (tx, rx) = tokio::sync::mpsc::channel(64);
    let (file, turn) = {
        let mut running = s.running.lock().map_err(|_| BAD)?;
        if running.contains_key(&id) {
            return Err(Code::CONFLICT);
        }
        let (file, turn) = if let Some(r) = role {
            let (db, role) = s.db.role(&r)?;
            let file = match db.session(sid, false) {
                Err(Code::NOT_FOUND) => db.session(sid, true)?,
                other => other?,
            };
            let mut turn = chat::Turn::new(&db, &file.value, &body)?;
            turn.for_role(&role);
            (file, turn)
        } else {
            let file = s.db.session(&id, false)?;
            let mut input = body.clone();
            let internal = body["internal"] == true;
            if internal {
                if !string(&body["message"]).is_empty() || !list(&body["attachments"]).is_empty() {
                    return Err(INVALID);
                }
                input = json!({"message":s.agents.notification(&id,string(&body["subagent_id"])).or_else(||s.processes.continuation(&id,string(&body["process_id"]))).ok_or(INVALID)?})
            }
            let mut turn = chat::Turn::new(&s.db, &file.value, &input)?;
            if internal {
                turn.mark_internal()
            }
            (file, turn)
        };
        running.insert(id.clone(), cancel.clone());
        (file, turn)
    };
    tokio::spawn(async move {
        let (kind, data) = turn.run(&s, file, &tx, cancel).await;
        if let Ok(mut running) = s.running.lock() {
            running.remove(&id);
        }
        let _ = tx.send(Ok(chat::event(kind, data))).await;
    });
    Ok(Sse::new(ReceiverStream::new(rx))
        .keep_alive(KeepAlive::default())
        .into_response())
}
async fn resolve(
    State(s): State<App>,
    Path(id): Path<String>,
    body: std::result::Result<Json<V>, axum::extract::rejection::JsonRejection>,
) -> Data {
    let choice = body.as_ref().ok().map_or("", |b| string(&b["decision"]));
    if !s.approvals.resolve(&id, choice) {
        return Err(Code::NOT_FOUND);
    }
    if !matches!(choice, "once" | "always" | "deny") {
        return Err(INVALID);
    }
    Ok(Json(json!({"ok":true})))
}
async fn clear(State(s): State<App>, Query(q): Query<HashMap<String, String>>) -> Data {
    let id = q.get("session_id").ok_or(INVALID)?;
    Ok(Json(json!({"cleared":s.approvals.clear(id)})))
}
async fn patch_session(State(s): State<App>, Path(id): Path<String>, Json(input): Json<V>) -> Data {
    let active = s.running.lock().map_err(|_| BAD)?;
    if active.contains_key(&id) {
        return Err(Code::CONFLICT);
    }
    let mut f = s.db.session(&id, false)?;
    for field in ["pinned", "archived"] {
        if let Some(v) = input.get(field) {
            f.value[field] = json!(v.as_bool().ok_or(INVALID)?)
        }
    }
    if let Some(v) = input.get("title") {
        f.value["title"] = json!(
            v.as_str()
                .ok_or(INVALID)?
                .trim()
                .chars()
                .take(80)
                .collect::<String>()
        )
    }
    f.save()?;
    Ok(Json(json!({"session":summary(&f.value)})))
}
async fn remove_session(State(s): State<App>, Path(id): Path<String>) -> Data {
    let active = s.running.lock().map_err(|_| BAD)?;
    if active.contains_key(&id) {
        return Err(Code::CONFLICT);
    }
    if let Ok(todos) = s.db.todos(&id) {
        todos.remove_if_present()?
    }
    s.db.session(&id, false)?.remove()?;
    s.agents.cancel(&id);
    s.processes.stop_session(&id);
    s.approvals.clear(&id);
    s.receipts
        .lock()
        .map_err(|_| BAD)?
        .retain(|(sid, _), _| sid != &id);
    Ok(Json(json!({"ok":true})))
}
async fn branch(State(s): State<App>, Path(id): Path<String>, body: Option<Json<V>>) -> Data {
    let _guard = s.selection.lock().map_err(|_| BAD)?;
    let mut value = s.db.session(&id, false)?.value;
    if let Some(v) = body.as_ref().and_then(|b| b.get("through_message")) {
        let end = v.as_u64().ok_or(INVALID)? as usize;
        let visible = list(&value["display_messages"]);
        let prefix = visible.get(..end).ok_or(INVALID)?;
        let last = prefix.last().ok_or(INVALID)?;
        if last["type"] != "ai" || !list(&last["data"]["tool_calls"]).is_empty() {
            return Err(INVALID);
        }
        // 旧摘要可能包含分支位置以后的信息，截断时从展示历史重新构建上下文。
        if end < visible.len() {
            let turns = prefix.iter().filter(|m| m["type"] == "human").count();
            value["messages"] = json!(prefix);
            value["display_messages"] = value["messages"].clone();
            value["message_count"] = json!(end);
            value["turns"] = json!(turns);
            for k in ["compactions", "last_compaction_turn"] {
                value[k] = json!(0)
            }
            value["compaction_log"] = json!([]);
            value["usage"] = json!({});
            value["context_anchor"] = json!({});
        }
    }
    let new_id = uuid::Uuid::new_v4().to_string();
    let mut file = s.db.session(&new_id, true)?;
    for key in ["session_id", "created_at", "updated_at"] {
        value[key] = file.value[key].clone()
    }
    let base = string(&value["title"]);
    let existing = s.db.sessions(value["workspace_id"].as_str())?;
    let title = (1..)
        .map(|i| format!("{base}({i})"))
        .find(|title| !existing.iter().any(|r| r["title"] == *title))
        .ok_or(BAD)?;
    value["title"] = json!(title);
    value["pinned"] = json!(false);
    value["archived"] = json!(false);
    file.value = value;
    file.save()?;
    Ok(Json(json!({"session":summary(&file.value)})))
}
async fn role_sessions(State(s): State<App>, Path(r): Path<String>) -> Data {
    let (db, _) = s.db.role(&r)?;
    Ok(Json(json!({"sessions":db.sessions(None)?})))
}
async fn role_history(State(s): State<App>, Path((r, id)): Path<(String, String)>) -> Data {
    let f = s.db.role(&r)?.0.session(&id, false)?;
    Ok(Json(
        json!({"session_id":id,"turns":f.value["turns"],"messages":list(&f.value["display_messages"]).iter().map(visible).collect::<Vec<_>>()}),
    ))
}
async fn role_patch(
    State(s): State<App>,
    Path((r, id)): Path<(String, String)>,
    Json(body): Json<V>,
) -> Data {
    let running = s.running.lock().map_err(|_| BAD)?;
    if running.contains_key(&format!("{r}/{id}")) {
        return Err(Code::CONFLICT);
    }
    let mut f = s.db.role(&r)?.0.session(&id, false)?;
    if let Some(title) = body["title"].as_str() {
        f.value["title"] = json!(title.trim().chars().take(80).collect::<String>())
    }
    if let Some(pinned) = body["pinned"].as_bool() {
        f.value["pinned"] = json!(pinned)
    }
    f.save()?;
    Ok(Json(json!({"session":summary(&f.value)})))
}
async fn role_delete(State(s): State<App>, Path((r, id)): Path<(String, String)>) -> Data {
    let running = s.running.lock().map_err(|_| BAD)?;
    if running.contains_key(&format!("{r}/{id}")) {
        return Err(Code::CONFLICT);
    }
    s.db.role(&r)?.0.session(&id, false)?.remove()?;
    Ok(Json(json!({"ok":true})))
}
async fn upload(
    State(s): State<App>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    data: axum::body::Bytes,
) -> Data {
    let f = s.db.session(&id, false)?;
    let w = string(&f.value["workspace_id"]);
    if w.is_empty() || q.get("workspace_id").is_some_and(|x| x != w) {
        return Err(Code::FORBIDDEN);
    }
    let ws = crate::Workspace::open(s.db.workspace(w)?).map_err(|_| Code::FORBIDDEN)?;
    ws.upload(
        &id,
        q.get("filename").map_or("attachment", String::as_str),
        &data,
    )
    .map(Json)
    .map_err(|_| INVALID)
}
async fn compact(State(s): State<App>, Path(id): Path<String>) -> Data {
    let token = CancellationToken::new();
    {
        let mut running = s.running.lock().map_err(|_| BAD)?;
        if running.contains_key(&id) {
            return Err(Code::CONFLICT);
        }
        running.insert(id.clone(), token.clone());
    }
    struct Reservation(App, String);
    impl Drop for Reservation {
        fn drop(&mut self) {
            if let Ok(mut active) = self.0.running.lock() {
                active.remove(&self.1);
            }
        }
    }
    let _reservation = Reservation(s.clone(), id.clone());
    let mut f = s.db.session(&id, false)?;
    chat::compact(&s, &mut f, token).await.map(Json)
}
async fn preview(
    State(s): State<App>,
    uri: axum::extract::OriginalUri,
    Query(q): Query<HashMap<String, String>>,
) -> Data {
    use std::io::Read;
    let cfg = s.db.config("workspace")?.value;
    let id = q
        .get("workspace_id")
        .map_or_else(|| string(&cfg["active_id"]), String::as_str);
    let ws = crate::Workspace::open(s.db.workspace(id)?).map_err(|_| Code::FORBIDDEN)?;
    let entry = ws
        .resolve(q.get("path").map_or(".", String::as_str))
        .map_err(|_| Code::FORBIDDEN)?;
    if uri.path().ends_with("/files") {
        let mut children = ws.children(&entry).map_err(|_| INVALID)?;
        children.retain(|c| {
            !matches!(
                c.name().as_str(),
                ".git" | "node_modules" | ".venv" | "__pycache__" | ".tmp" | ".idea" | ".alembic"
            )
        });
        children.sort_by_key(|c| (!c.metadata.is_dir(), c.name().to_lowercase()));
        let entries=children.iter().take(500).map(|c|{
 let dir=c.metadata.is_dir();
 let time=c.metadata.modified().ok().map(|v|chrono::DateTime::<chrono::Local>::from(v.into_std()).to_rfc3339());
 json!({"name":c.name(),"path":c.display(),"type":if dir{"dir"}else{"file"},"size":if dir{0}else{c.metadata.len()},"mtime":time})
 }).collect::<Vec<_>>();
        return Ok(Json(
            json!({"entries":entries,"path":entry.display(),"truncated":children.len()>500}),
        ));
    }
    let mut out = json!({"name":entry.name(),"path":entry.display(),"size":entry.metadata.len(),"supported":true,"truncated":false});
    if let Ok(url) = ws.image_url(&entry) {
        out["kind"] = json!("image");
        out["content"] = json!(url);
        out["data_url"] = out["content"].clone();
    } else {
        let mut bytes = vec![];
        ws.file(&entry)
            .map_err(|_| INVALID)?
            .take(1600001)
            .read_to_end(&mut bytes)
            .map_err(|_| BAD)?;
        if bytes.contains(&0) {
            out["supported"] = json!(false)
        } else {
            let text = String::from_utf8_lossy(&bytes);
            out["kind"] = json!(if entry.name().ends_with(".md") {
                "markdown"
            } else {
                "text"
            });
            out["truncated"] = json!(text.chars().nth(400000).is_some());
            out["content"] = json!(text.chars().take(400000).collect::<String>());
        }
    }
    Ok(Json(out))
}
async fn answer(State(s): State<App>, Path(id): Path<String>, Json(body): Json<V>) -> Data {
    let late = s
        .questions
        .answer(&id, string(&body["answer"]).to_string())
        .ok_or(Code::NOT_FOUND)?;
    Ok(Json(json!({"ok":true,"late":late})))
}
async fn grants(State(s): State<App>, Query(q): Query<HashMap<String, String>>) -> Data {
    let sid = q.get("session_id").map_or("default", String::as_str);
    Ok(Json(
        json!({"session_id":sid,"items":s.approvals.list(sid)}),
    ))
}
async fn process_detail(
    State(s): State<App>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Data {
    s.processes
        .detail(
            &id,
            q.get("tail").and_then(|x| x.parse().ok()).unwrap_or(400),
            false,
        )
        .map(Json)
        .ok_or(Code::NOT_FOUND)
}
async fn stop_process(State(s): State<App>, Path(id): Path<String>) -> Data {
    s.processes
        .detail(&id, 0, true)
        .map(Json)
        .ok_or(Code::NOT_FOUND)
}
async fn process_events(State(s): State<App>) -> impl IntoResponse {
    Sse::new(hub(s.processes.events.subscribe())).keep_alive(KeepAlive::default())
}
async fn agent_events(State(s): State<App>) -> impl IntoResponse {
    use futures_util::StreamExt;
    let approvals =
        ReceiverStream::new(s.agents.subscribe_approvals()).map(|v| Ok(chat::event("approval", v)));
    Sse::new(futures_util::stream::select(
        hub(s.agents.events.subscribe()),
        approvals,
    ))
    .keep_alive(KeepAlive::default())
}
fn hub(
    rx: tokio::sync::broadcast::Receiver<(&'static str, V)>,
) -> impl futures_util::Stream<Item = std::result::Result<axum::response::sse::Event, Infallible>> {
    futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok((kind, data)) => {
                    return Some((Ok::<_, Infallible>(chat::event(kind, data)), rx));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        }
    })
}
