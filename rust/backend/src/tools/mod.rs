mod documents;
mod files;
pub(crate) mod imagegen;
pub(crate) mod network;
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
    register::<documents::Document>(),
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
        "Apply a unified diff to UTF-8 files. Use /dev/null to create or delete files. Read existing files first.",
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
        "Remove a file or directory. Read every file first. For nonempty directories, confirm all contents before setting recursive=true.",
        "path",
    ),
    (
        "move_file",
        "Move a file or directory to a new destination. Read every file first.",
        "source destination",
    ),
    (
        "copy_file",
        "Copy a file or directory. Read every file first. Directory destinations must be new.",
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
    if name == "sandbox_access" {
        return json!({"entry":name,"read_only":false,"destructive":false,"side_effect_scope":"system","risk_level":"high","needs_approval":true,"always_ask":true,"allowed_in_plan_mode":false,"permission_name":name});
    }
    if t["exec"] == true {
        return json!({"entry":name,"read_only":false,"destructive":true,"side_effect_scope":"command","risk_level":"high","needs_approval":true,"always_ask":false,"allowed_in_plan_mode":false,"permission_name":"command"});
    }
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
 "side_effect_scope":if t["network"]==true&&read{"network"}else if session{"session"}else if read{"none"}else{"workspace"},
 "risk_level":level,"needs_approval":!read&&!session,"always_ask":false,"allowed_in_plan_mode":read,"permission_name":permission})
}
pub(crate) fn entry(t: &Value) -> &str {
    t["entry"]
        .as_str()
        .unwrap_or_else(|| t["name"].as_str().unwrap())
}
pub(crate) fn fields(t: &Value, cfg: &Value) -> Vec<Value> {
    t["fields"].as_array().into_iter().flatten().map(|f|{
 let key=f["key"].as_str().unwrap();
 let v=cfg[key].as_str().unwrap_or_default();
 let secret=f["secret"]==true;
 json!({"key":key,"label":f["label"],"value":if secret{""}else{v},"value_set":!v.is_empty(),"secret":secret,"multiline":f["multiline"]==true,"required":true,"kind":"text","options":[],"placeholder":"","hint":if secret&&!v.is_empty(){"已设置"}else{""}})
 }).collect()
}
fn search_spec() -> Value {
    json!({"scope":"control","read_only":true,"name":"tools_search","description":"Load matching deferred tool schemas.","input_schema":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}})
}
pub(crate) fn http_catalog() -> Value {
    let mut result = catalog();
    result.as_array_mut().unwrap().extend([
        search_spec(),
        json!({
            "name":"praise_subagent","label":"子代理点评","scope":"control","read_only":true,
            "description":"Provide feedback after a successful child task.","default_enabled":false
        }),
    ]);
    result
        .as_array_mut()
        .unwrap()
        .extend(crate::chat::subagents::catalog());
    result.as_array_mut().unwrap().push(imagegen::spec());
    result.as_array_mut().unwrap().push(json!({"name":"mock_lookup","entry":"mock_data","label":"模拟数据","scope":"mock","default_enabled":false,"read_only":true,"defer":true,"fields":[{"key":"MOCK_TEXT","label":"内容","multiline":true}],"description":"Return configured test data and echo an optional query.","input_schema":{"type":"object","properties":{"query":{"type":"string"}}}}));
    result.as_array_mut().unwrap().push(json!({"name":"get_weather","default_enabled":false,"label":"天气","network":true,"read_only":true,"defer":true,"fields":[{"key":"QWEATHER_KEY_ID","label":"密钥 ID","secret":true},{"key":"QWEATHER_PROJECT_ID","label":"项目 ID"},{"key":"QWEATHER_DEVELOPER_ID","label":"开发者 ID"},{"key":"QWEATHER_PRIVATE_KEY","label":"私钥","secret":true,"multiline":true},{"key":"QWEATHER_API_HOST","label":"和风天气 API 主机"}],"description":"Get current weather for a city using QWeather.","input_schema":{"type":"object","required":["city"],"properties":{"city":{"type":"string"}}}}));
    result
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .filter(|t| t["name"] == "read_document")
        .for_each(|t| t["defer"] = json!(true));
    result.as_array_mut().unwrap().extend(network::catalog());
    #[cfg(windows)]
 result.as_array_mut().unwrap().push(json!({"name":"run_command","description":"Run one sandboxed command. Select terminal directly. For Linux Bash use wsl, never nest wsl.exe or bash.exe in PowerShell. Git Bash requires a compatible restricted runtime. Writes are restricted to this workspace and a private temporary directory.","read_only":false,"exec":true,"input_schema":{"type":"object","required":["command"],"properties":{"command":{"type":"string"},"cwd":{"type":"string"},"terminal":{"enum":crate::sandbox::TERMINALS},"timeout":{"type":"integer","minimum":0,"maximum":600},"description":{"type":"string"}}}}));
    #[cfg(windows)]
    {
        let mut start = result.as_array().unwrap().last().unwrap().clone();
        start["name"] = json!("start_process");
        start["description"] =
            json!("Launch a background command in the workspace sandbox. Returns its process id.");
        let props = start["input_schema"]["properties"].as_object_mut().unwrap();
        props.remove("timeout");
        props.insert("notify".into(), json!({"type":"boolean"}));
        result.as_array_mut().unwrap().push(start);
        result.as_array_mut().unwrap().push(json!({"name":"sandbox_access","exec":true,"read_only":false,"description":"Ask the user for read and execute access to one external dependency directory. Does not grant write access.","input_schema":{"type":"object","required":["path"],"properties":{"path":{"type":"string"},"reason":{"type":"string"}}}}));
        // Git 即使只查看状态也会准备工作区 ACL，统一走命令审批。
        for (name, description, properties, required) in [
            (
                "git_status",
                "Show branch and working tree status.",
                json!({}),
                json!([]),
            ),
            (
                "git_diff",
                "Show unstaged or staged changes.",
                json!({"path":{"type":"string"},"staged":{"type":"boolean"},"context":{"type":"integer","minimum":0,"maximum":100}}),
                json!([]),
            ),
            (
                "git_commit",
                "Stage only listed files, then commit all staged changes. Omit files to commit the index.",
                json!({"message":{"type":"string"},"files":{"type":"array","items":{"type":"string"}}}),
                json!(["message"]),
            ),
        ] {
            result.as_array_mut().unwrap().push(json!({"name":name,"description":description,"read_only":false,"exec":true,"git":true,"defer":true,"input_schema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}));
        }
        for (name, description) in [
            (
                "list_processes",
                "List background processes for this session.",
            ),
            (
                "stop_process",
                "Stop a background process and its descendants.",
            ),
            ("read_process_logs", "Read the tail of a process log."),
            (
                "wait_process",
                "Wait for completion, a literal output pattern or timeout.",
            ),
        ] {
            let required = if name == "list_processes" {
                vec![]
            } else {
                vec!["process_id"]
            };
            result.as_array_mut().unwrap().push(json!({"name":name,"description":description,"process":true,"defer":name!="stop_process","read_only":name!="stop_process","input_schema":{"type":"object","required":required,"properties":{"process_id":{"type":"string"},"pattern":{"type":"string"},"tail":{"type":"integer"},"timeout":{"type":"integer"}}}}))
        }
    }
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
            "delete_file" => props["recursive"] = json!({"type":"boolean"}),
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
        visible.push(search_spec());
        visible.push(json!({"name":"deferred_tool_call","description":"Call a deferred tool after loading its schema.","input_schema":{"type":"object","properties":{"name":{"type":"string"},"input":{"type":"object"}},"required":["name"]}}));
    }
    visible
}
pub(crate) use text::weight;
