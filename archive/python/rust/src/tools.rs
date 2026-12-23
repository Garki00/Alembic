use serde_json::{json, Value};

pub fn permission(v: &Value) -> Option<Value> {
    let mode = v["mode"].as_str()?;
    let c = &v["cap"];
    let read = c["read_only"].as_bool()?;
    let destructive = c["destructive"].as_bool()?;
    let approval = c["needs_approval"].as_bool()?;
    let scope = c["side_effect_scope"].as_str()?;
    let risk = c["risk_level"].as_str()?;
    let name = c["permission_name"].as_str()?;
    let clean = !destructive && !approval;
    let result = if v["denied"].as_bool()? {
        "rule.deny"
    } else if v["asked"].as_bool()? {
        "rule.ask"
    } else if mode == "plan" && read && clean {
        "mode.plan.read_only"
    } else if mode == "plan" && (!read || destructive) {
        if name == "mcp" && !destructive {
            "mode.plan.mcp"
        } else if c["allowed_in_plan_mode"] == true && scope == "session" && clean {
            "mode.plan.session"
        } else {
            "mode.plan.non_read_only"
        }
    } else if c["always_ask"] == true {
        "tool.always_ask"
    } else if mode == "yolo" {
        "mode.yolo"
    } else if v["allowed"].as_bool()? {
        "rule.allow"
    } else if mode == "edit" && v["safe_command"].as_bool()? {
        "mode.edit.command"
    } else if mode == "edit" && name == "edit" && scope == "workspace" {
        "mode.edit.file_edit"
    } else if read && clean {
        "mode.read_only"
    } else if risk == "critical" {
        "mode.critical_risk"
    } else if risk == "high" && !v["auto_high"].as_bool()? {
        "mode.high_risk"
    } else if scope == "session" && risk == "low" && clean {
        "mode.session_state"
    } else if !clean || scope != "none" {
        "mode.side_effect"
    } else {
        "mode.low_risk"
    };
    Some(json!(result))
}

pub fn exposure(v: &Value) -> Option<Value> {
    let mut visible = Vec::new();
    let mut deferred = Vec::new();
    let mut controls = Vec::new();
    let rows = v["rows"].as_array()?;
    let enabled = v["enabled"].as_bool()? && rows.iter().any(|r| r[1] == true);
    for row in rows {
        let name = row[0].as_str()?;
        let hidden = row[1].as_bool()?;
        let control = row[2].as_bool()?;
        if enabled && hidden {
            deferred.push(name)
        }
        if enabled && control {
            controls.push(name)
        }
        if if enabled {
            !hidden || control
        } else {
            !control
        } {
            visible.push(name)
        }
    }
    Some(json!([visible, deferred, controls]))
}

pub fn rank(v: &Value) -> Option<Value> {
    let required = v["required"].as_u64()? as usize;
    let mut scored = Vec::new();
    for row in v["rows"].as_array()? {
        let mut score = 0;
        for (i, m) in row[1].as_array()?.iter().enumerate() {
            let points = m.as_u64()?;
            if i < required && points == 0 {
                score = 0;
                break;
            }
            score += points;
        }
        if score > 0 {
            scored.push((std::cmp::Reverse(score), row[0].as_str()?))
        }
    }
    scored.sort_unstable();
    Some(json!(scored
        .into_iter()
        .take(v["limit"].as_u64()? as usize)
        .map(|item| item.1)
        .collect::<Vec<_>>()))
}

pub fn replace(v: &Value) -> Option<Value> {
    let text = v[0].as_str()?;
    let old = v[1].as_str()?;
    let new = v[2].as_str()?;
    let all = v[3].as_bool()?;
    if old.is_empty() {
        return None;
    }
    let count = text.matches(old).count();
    if count == 0 || count > 1 && !all {
        return Some(json!([count, null]));
    }
    Some(json!([count, text.replace(old, new)]))
}

pub fn route(v: &Value) -> Option<Value> {
    let indirect = v[0].as_bool()?;
    let blocked = v[1].as_bool()?;
    let deferred = v[2].as_bool()?;
    let loaded = v[3].as_bool()?;
    let present = v[4].as_bool()?;
    Some(json!(if blocked {
        "tool_unavailable_this_turn"
    } else if !indirect && deferred {
        "tool_not_loaded"
    } else if indirect && !deferred {
        "not_a_deferred_tool"
    } else if indirect && !loaded {
        "schema_not_loaded"
    } else if indirect && !present {
        "tool_unavailable"
    } else {
        "run"
    }))
}

pub fn terminal(v: &Value) -> Option<Value> {
    let name = v[0].as_str()?;
    let sandbox = v[1].as_bool()?;
    let policy = v[2].as_bool()?;
    Some(json!(match name {
        "wsl" | "gitbash" => "sandbox_unsupported",
        "cmd" | "powershell" if sandbox && policy => "run",
        "cmd" | "powershell" => "sandbox_unavailable",
        _ => "unknown_terminal",
    }))
}

pub fn read_guard(v: &Value) -> Option<Value> {
    let result = if v[0].is_null() {
        "read_required"
    } else if v.get(0)? != v.get(1)? {
        "stale_read"
    } else if !v.get(2)?.as_bool()? {
        "partial"
    } else {
        "complete"
    };
    Some(json!(result))
}

pub fn registration(v: &Value) -> Option<Value> {
    let enabled = v["enabled"]
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<std::collections::HashSet<_>>>()?;
    let mut plain = Vec::new();
    let mut meta = Vec::new();
    for row in v["rows"].as_array()? {
        let name = row[0].as_str()?;
        if !row[2].as_bool()? || !enabled.contains(name) {
            continue;
        }
        if row[1].as_bool()? {
            meta.push(name)
        } else {
            plain.push(name)
        }
    }
    Some(json!([plain, meta]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_unsandboxed_execution() {
        for name in ["cmd", "powershell", "gitbash", "wsl", "other"] {
            assert_ne!(terminal(&json!([name, false, true])), Some(json!("run")));
            assert_ne!(terminal(&json!([name, true, false])), Some(json!("run")));
        }
    }
    #[test]
    fn route_denies() {
        assert_eq!(
            route(&json!([true, true, true, true, true])),
            Some(json!("tool_unavailable_this_turn"))
        );
        assert_eq!(
            route(&json!([true, false, true, false, true])),
            Some(json!("schema_not_loaded"))
        );
    }
    #[test]
    fn stale_write() {
        assert_eq!(
            read_guard(&json!([44, 45, true])),
            Some(json!("stale_read"))
        );
        assert_eq!(
            replace(&json!(["abab", "ab", "x", false])),
            Some(json!([2, null]))
        );
    }
}
