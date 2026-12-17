#![forbid(unsafe_code)]

mod tools;
mod workspace;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use workspace::Workspace;

#[derive(Debug, Serialize)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
}

impl ToolError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

type Result<T> = std::result::Result<T, ToolError>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    name: String,
    arguments: Value,
}

fn dispatch(ws: &Workspace, method: &str, params: Value) -> Result<Value> {
    match method {
        "tools/list" if params.is_null() || params == json!({}) => Ok(tools::catalog()),
        "tools/call" => {
            let Call { name, arguments } = serde_json::from_value(params)
                .map_err(|_| ToolError::new("bad_request", "Expected name and arguments."))?;
            tools::call(ws, &name, arguments).map(Value::String)
        }
        "tools/list" => Err(ToolError::new(
            "bad_request",
            "tools/list takes no arguments.",
        )),
        _ => Err(ToolError::new("unknown_method", "Unknown method.")),
    }
}

/// Handle one request without transport or global session state.
pub fn reply(ws: &Workspace, bytes: &[u8]) -> Value {
    let Ok(Request { id, method, params }) = serde_json::from_slice(bytes) else {
        return json!({"id":null,"error":ToolError::new("bad_request","Expected a JSON request with id and method.")});
    };
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return json!({"id":null,"error":ToolError::new("bad_request","Expected a string or integer id.")});
    }
    match dispatch(ws, &method, params) {
        Ok(result) => json!({"id":id,"result":result}),
        Err(error) => json!({"id":id,"error":error}),
    }
}
mod chat;
pub mod http;
pub mod migration;
mod policy;
mod processes;
mod protocol;
mod questions;
pub mod sandbox;
mod store;
