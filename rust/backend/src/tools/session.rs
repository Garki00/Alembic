use crate::{Result, ToolError, store::string};
use serde_json::{Value as V, json};
pub fn todos(input: &V) -> Result<Vec<V>> {
    let bad = || {
        ToolError::new(
            "bad_todos",
            "Provide up to 50 nonempty items with at most one in progress.",
        )
    };
    let mut active = false;
    input
        .as_array()
        .filter(|v| v.len() <= 50)
        .ok_or_else(bad)?
        .iter()
        .map(|v| {
            let text = string(&v["content"]).trim();
            let status = match string(&v["status"]) {
                "" | "pending" => "pending",
                "in_progress" if !active => {
                    active = true;
                    "in_progress"
                }
                "completed" => "completed",
                _ => return Err(bad()),
            };
            if text.is_empty() {
                return Err(bad());
            }
            Ok(json!({"content":text,"status":status}))
        })
        .collect()
}
pub fn clock(name: &str, args: &V) -> Result<String> {
    if name == "list_timezones" {
        let k = string(&args["keyword"]).to_lowercase();
        return Ok(chrono_tz::TZ_VARIANTS
            .iter()
            .map(|z| z.name())
            .filter(|s| s.to_lowercase().contains(&k))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    match string(&args["timezone_name"]) {
        "" | "local" => Ok(chrono::Local::now().to_rfc3339()),
        zone => {
            let tz = zone
                .parse::<chrono_tz::Tz>()
                .map_err(|_| ToolError::new("invalid_timezone", "Unknown IANA timezone."))?;
            Ok(chrono::Utc::now().with_timezone(&tz).to_rfc3339())
        }
    }
}
pub fn catalog() -> Vec<V> {
    let mut out = Vec::new();
    for (name, description, fields) in [
        (
            "load_skill",
            "Read instructions for a skill by name or id.",
            vec!["skill"],
        ),
        (
            "read_skill_resource",
            "Read a skill resource under its directory.",
            vec!["skill", "path"],
        ),
    ] {
        let mut props = json!({});
        for key in &fields {
            props[*key] = json!({"type":"string"})
        }
        out.push(json!({"name":name,"description":description,"scope":"skill","read_only":true,"input_schema":{"type":"object","properties":props,"required":fields}}))
    }
    for (name, arg, desc) in [
        (
            "get_current_time",
            "timezone_name",
            "Return local time or time in an IANA timezone.",
        ),
        (
            "list_timezones",
            "keyword",
            "List IANA timezones by optional keyword.",
        ),
    ] {
        out.push(json!({"name":name,"description":desc,"read_only":true,"scope":"time","input_schema":{"type":"object","properties":{(arg):{"type":"string"}}}}))
    }
    out.push(json!({"name":"ask_user_question","description":"Ask a question when a user decision is required. Never use the answer as a tool approval.","scope":"session","read_only":true,"input_schema":{"type":"object","properties":{"question":{"type":"string"},"options":{"type":"array","items":{"type":"string"}},"allow_free_text":{"type":"boolean"}},"required":["question"]}}));
    out.push(json!({"name":"todo_write","description":"Replace session tasks. Only one task may be in progress.","scope":"session","read_only":true,"input_schema":{"type":"object","required":["todos"],"properties":{"todos":{"type":"array","maxItems":50,"items":{"type":"object","required":["content","status"],"properties":{"content":{"type":"string"},"status":{"enum":["pending","in_progress","completed"]}}}}}}}));
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate() {
        assert!(todos(&json!([{"content":"one","status":"in_progress"},{"content":"two","status":"in_progress"}])).is_err());
        assert_eq!(
            todos(&json!([{"content":"one"}])).unwrap()[0]["status"],
            "pending"
        );
        assert!(clock("get_current_time", &json!({"timezone_name":"Invalid"})).is_err());
        assert!(
            clock(
                "get_current_time",
                &json!({"timezone_name":"Asia/Shanghai"})
            )
            .unwrap()
            .contains("+08:00")
        );
    }
}
