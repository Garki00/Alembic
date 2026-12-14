mod files;
mod search;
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
