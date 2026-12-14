mod files;
mod search;
pub(crate) mod session;
mod text;

use crate::{Result, ToolError, Workspace};
use schemars::{JsonSchema, schema_for};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: fn() -> Value,
    run: fn(&Workspace, Value) -> Result<String>,
}

trait ReadTool: DeserializeOwned + JsonSchema {
    const NAME: &'static str;
    const DESCRIPTION: &'static str;
    fn run(self, ws: &Workspace) -> Result<String>;
}

const fn register<T: ReadTool>() -> Tool {
    Tool {
        name: T::NAME,
        description: T::DESCRIPTION,
        schema: || json!(schema_for!(T)),
        run: |ws, args| {
            if !args.is_object() {
                return Err(ToolError::new("bad_arguments", "Expected an object."));
            }
            let input: T = serde_json::from_value(args).map_err(|_| {
                ToolError::new("bad_arguments", "Arguments do not match the tool schema.")
            })?;
            input.run(ws)
        },
    }
}

const TOOLS: &[Tool] = &[
    register::<files::ListDir>(),
    register::<files::ReadFile>(),
    register::<search::SearchFiles>(),
    register::<search::FindFiles>(),
    register::<files::FileStat>(),
];

pub(super) fn catalog() -> Value {
    Value::Array(TOOLS.iter().map(|t|json!({
        "name":t.name,"description":t.description,"read_only":true,"input_schema":(t.schema)()
    })).collect())
}

pub(super) fn call(ws: &Workspace, name: &str, args: Value) -> Result<String> {
    let tool = TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .ok_or_else(|| ToolError::new("unknown_tool", "Tool is not registered."))?;
    (tool.run)(ws, args)
}

fn root() -> String {
    ".".into()
}

fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    for unit in ["KB", "MB", "GB"] {
        value /= 1024.0;
        if value < 1024.0 || unit == "GB" {
            return format!("{value:.1} {unit}");
        }
    }
    unreachable!()
}

fn bounded(lines: Vec<String>) -> String {
    const LIMIT: usize = 32_000;
    let mut out = String::new();
    for line in lines {
        if out.len() + line.len() + 1 > LIMIT {
            out.push_str("\n…Output truncated.");
            break;
        }
        if !out.is_empty() {
            out.push('\n')
        }
        out.push_str(&line);
    }
    out
}

#[test]
fn unique_names() {
    let mut names = std::collections::HashSet::new();
    assert!(TOOLS.iter().all(|t| names.insert(t.name)));
}
const WRITES: &[(&str, &str, &str)] = &[
    (
        "batch_edit",
        "Apply up to 200 exact replacements across at most 50 previously read files.",
        "edits",
    ),
    (
        "apply_patch",
        "Apply a unified diff to previously read existing UTF-8 files.",
        "patch",
    ),
    (
        "write_file",
        "Create or replace a UTF-8 file. Read existing files in full first.",
        "path content",
    ),
    (
        "edit_file",
        "Replace a unique exact string in a previously read file.",
        "path old_string new_string",
    ),
    (
        "make_dir",
        "Create one directory under an existing parent.",
        "path",
    ),
    (
        "delete_file",
        "Remove a previously read regular file.",
        "path",
    ),
    (
        "move_file",
        "Move a previously read file to a new destination.",
        "source destination",
    ),
    (
        "copy_file",
        "Copy a previously read file.",
        "source destination",
    ),
];
pub(crate) fn is_write(n: &str) -> bool {
    WRITES.iter().any(|(name, ..)| *name == n)
}
pub(crate) fn edit_permission(name: &str) -> bool {
    matches!(
        name,
        "write_file" | "edit_file" | "batch_edit" | "apply_patch"
    )
}
pub(crate) fn capability(t: &Value) -> Value {
    let name = t["name"].as_str().unwrap_or_default();
    let read = t["read_only"] == true;
    let session = t["scope"] == "session";
    let destructive = name == "delete_file";
    let level = if destructive {
        "high"
    } else if read || session || name == "make_dir" {
        "low"
    } else {
        "medium"
    };
    let permission = if session {
        "session"
    } else if read {
        "read"
    } else if edit_permission(name) {
        "edit"
    } else {
        "file"
    };
    json!({"entry":name,"read_only":read,"destructive":destructive,
 "side_effect_scope":if session{"session"}else if read{"none"}else{"workspace"},
 "risk_level":level,"needs_approval":!read&&!session,"always_ask":false,"allowed_in_plan_mode":read,"permission_name":permission})
}
pub(crate) fn http_catalog() -> Value {
    let mut result = catalog();
    for (name, desc, fields) in WRITES {
        let mut props = json!({});
        let required = fields.split_whitespace().collect::<Vec<_>>();
        for f in &required {
            props[*f] = json!({"type":"string"})
        }
        match *name {
            "batch_edit" => {
                props["edits"] = json!({"type":"array","maxItems":200,"items":{"type":"object","required":["path","old_string","new_string"],"properties":{"path":{"type":"string"},"old_string":{"type":"string"},"new_string":{"type":"string"},"replace_all":{"type":"boolean"}}}})
            }
            "edit_file" => props["replace_all"] = json!({"type":"boolean"}),
            "copy_file" => props["overwrite"] = json!({"type":"boolean"}),
            _ => {}
        }
        result.as_array_mut().unwrap().push(json!({"name":name,"description":desc,"read_only":false,"input_schema":{"type":"object","properties":props,"required":required,"additionalProperties":false}}))
    }
    result.as_array_mut().unwrap().extend(session::catalog());
    result.as_array_mut().unwrap().push(json!({"name":"read_image","read_only":true,"defer":true,"scope":null,"description":"Inspect a workspace image with the current vision model.","input_schema":{"type":"object","properties":{"path":{"type":"string"},"question":{"type":"string"}},"required":["path"]}}));
    result
}
pub(crate) fn exposed(tools: &[Value], search: bool) -> Vec<Value> {
    let mut visible = tools
        .iter()
        .filter(|t| !search || t["defer"] != true)
        .cloned()
        .collect::<Vec<_>>();
    if visible.len() != tools.len() {
        visible.push(json!({"name":"tools_search","description":"Load matching deferred tool schemas.","input_schema":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}}));
        visible.push(json!({"name":"deferred_tool_call","description":"Call a deferred tool after loading its schema.","input_schema":{"type":"object","properties":{"name":{"type":"string"},"input":{"type":"object"}},"required":["name"]}}));
    }
    visible
}
pub(crate) use text::weight;
