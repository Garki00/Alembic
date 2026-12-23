use serde_json::{json, Value};
use std::collections::BTreeSet;

fn names(values: &Value) -> Option<BTreeSet<&str>> {
    values.as_array()?.iter().map(Value::as_str).collect()
}

pub fn child(v: &Value) -> Option<Value> {
    let mut tools = names(v.get("parent")?)?;
    if !v.get("profile")?.is_null() {
        let allowed = names(&v["profile"])?;
        tools.retain(|name| allowed.contains(name));
    }
    let blocked = names(&v["blocked"])?;
    tools.retain(|name| !blocked.contains(name));
    Some(json!(tools))
}

pub fn environment(v: &Value) -> Option<Value> {
    let allowed = names(&v["allow"])?;
    let secrets = names(&v["secrets"])?;
    let mut keys = names(&v["keys"])?;
    keys.retain(|name| allowed.contains(name) && !secrets.contains(name));
    Some(json!(keys))
}

pub fn extension(v: &Value) -> Option<Value> {
    let closed = v[0].as_bool()?;
    let enabled = v[1].as_bool()?;
    let connected = v[2].as_bool()?;
    let unchanged = v[3].as_bool()?;
    Some(json!(if closed || !enabled || !connected {
        "disabled"
    } else if !unchanged {
        "changed"
    } else {
        "ready"
    }))
}

pub fn grant(v: &Value) -> Option<Value> {
    let root = v["root"].as_str()?;
    let windows = v["windows"].as_str()?;
    let parents = names(&v["parents"])?;
    Some(json!(
        !root.is_empty()
            && !windows.is_empty()
            && !parents.is_empty()
            && root != windows
            && !parents.contains(windows)
    ))
}

pub fn path(v: &Value) -> Option<Value> {
    let dirs = names(&v["dirs"])?;
    let parts = v["parts"].as_array()?;
    for part in parts {
        let part = part.as_str()?;
        if dirs.contains(part) {
            return Some(json!("directory"));
        }
    }
    let name = v["name"].as_str()?;
    if dirs.contains(name) {
        return Some(json!("directory"));
    }
    if v["home"].as_bool()? {
        return Some(json!("home"));
    }
    if v["read"].as_bool()? {
        let templates = names(&v["templates"])?;
        if name == ".env"
            || (name.starts_with(".env.") && !templates.iter().any(|s| name.ends_with(s)))
        {
            return Some(json!("env"));
        }
        if name.starts_with("id_rsa.")
            || name.starts_with("id_ed25519.")
            || names(&v["suffixes"])?.contains(v["suffix"].as_str()?)
        {
            return Some(json!("credential"));
        }
    }
    Some(json!(if names(&v["names"])?.contains(name) {
        "credential"
    } else {
        "ok"
    }))
}

pub fn receipt(v: &Value) -> Option<Value> {
    Some(json!(match v.as_str()? {
        "once" => "once",
        "always" => "always",
        _ => "deny",
    }))
}

pub fn sid(v: &Value) -> Option<Value> {
    let mut parts = [0u32; 4];
    if v.as_array()?.len() != 16 {
        return None;
    }
    for (i, num) in parts.iter_mut().enumerate() {
        let mut bytes = [0u8; 4];
        for (j, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::try_from(v[i * 4 + j].as_u64()?).ok()?;
        }
        *num = u32::from_le_bytes(bytes);
    }
    parts[3] = parts[3].max(1);
    Some(json!(format!(
        "S-1-5-21-{}-{}-{}-{}",
        parts[0], parts[1], parts[2], parts[3]
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grant_limits() {
        assert_eq!(
            grant(&json!({"root":"c","parents":[],"windows":"win"})),
            Some(json!(false))
        );
        assert_eq!(
            grant(&json!({"root":"sys","parents":["c","win"],"windows":"win"})),
            Some(json!(false))
        );
    }
    #[test]
    fn no_implicit_authorization() {
        assert_eq!(receipt(&json!("unexpected")), Some(json!("deny")));
        assert_eq!(
            extension(&json!([false, true, true, false])),
            Some(json!("changed"))
        );
        assert_eq!(
            environment(
                &json!({"allow":["PATH","TOKEN"],"keys":["PATH","TOKEN","OTHER"],"secrets":["TOKEN"]})
            ),
            Some(json!(["PATH"]))
        );
        assert_eq!(
            child(&json!({"parent":["a","b"],"profile":["a","c"],"blocked":["a"]})),
            Some(json!([]))
        );
    }
}
