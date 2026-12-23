use serde_json::{json, Value};

pub fn numbered(v: &Value) -> Option<Value> {
    let lines = v[0].as_str()?.split('\n');
    let start = v[1].as_u64()?;
    let last = start.checked_add(lines.clone().count() as u64 - 1)?;
    let width = last.to_string().len();
    Some(json!(lines
        .enumerate()
        .map(|(i, s)| format!("{:>width$}| {}", start + i as u64, s))
        .collect::<Vec<_>>()))
}

pub fn git_status(v: &Value) -> Option<Value> {
    let mut branch = "";
    let mut changes = Vec::new();
    for line in v.as_array()? {
        let line = line.as_str()?;
        if let Some(value) = line.strip_prefix("## ") {
            branch = value.trim()
        } else if !line.trim().is_empty() {
            changes.push(line)
        }
    }
    Some(json!([branch, changes]))
}

pub fn find_block(v: &Value) -> Option<Value> {
    let lines = v[0].as_array()?;
    let block = v[1].as_array()?;
    if block.is_empty() {
        return None;
    }
    for i in v[2].as_array()? {
        let index = i.as_u64()? as usize;
        if lines.get(index..index.checked_add(block.len())?) == Some(block) {
            return Some(json!(index));
        }
    }
    let mut found = lines
        .windows(block.len())
        .enumerate()
        .filter(|(_, slice)| *slice == block.as_slice());
    let index = found.next().map(|(i, _)| i);
    Some(if found.next().is_some() {
        Value::Null
    } else {
        json!(index)
    })
}

pub fn log_tail(v: &Value) -> Option<Value> {
    let lines = v[0].as_array()?;
    let limit = v[1].as_u64()? as usize;
    let mut out = Vec::new();
    let total = lines.len();
    if total > limit {
        out.push(format!(
            "…[{total} log lines total; showing the last {limit}]…"
        ))
    }
    for line in &lines[total.saturating_sub(limit)..] {
        out.push(line.as_str()?.to_owned())
    }
    Some(json!(out.join("\n")))
}

pub fn todos(v: &Value) -> Option<Value> {
    let list = v[0].as_array()?;
    let marks = v[1].as_object()?;
    let done = list
        .iter()
        .filter(|item| item["status"] == "completed")
        .count();
    let mut lines = vec![format!("Todo list: {done}/{} completed", list.len())];
    if list.is_empty() {
        lines.push("(empty) No todo items currently.".to_owned())
    }
    for (i, item) in list.iter().enumerate() {
        let mark = marks
            .get(item["status"].as_str()?)
            .and_then(Value::as_str)
            .unwrap_or("[ ]");
        lines.push(format!("{} {}. {}", mark, i + 1, item["content"].as_str()?));
    }
    Some(json!(lines.join("\n")))
}

pub fn truncate(v: &Value) -> Option<Value> {
    let text = v[0].as_str()?;
    let head = v[1].as_u64()? as usize;
    let tail = v[2].as_u64()? as usize;
    let total = text.chars().count();
    let omitted = total.checked_sub(head.checked_add(tail)?)?;
    let mut result: String = text.chars().take(head).collect();
    result.push_str(&format!(
        "\n…[truncated: {total} characters total, {omitted} omitted]…"
    ));
    if tail > 0 {
        result.push('\n');
        result.extend(text.chars().skip(total - tail))
    }
    Some(json!(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avoid_ambiguous_writes() {
        assert_eq!(
            find_block(&json!([["a", "b", "a"], ["a"], []])),
            Some(Value::Null)
        );
        assert_eq!(
            find_block(&json!([["a", "b", "a"], ["a"], [2, 0]])),
            Some(json!(2))
        );
    }
    #[test]
    fn numbered_unicode() {
        assert_eq!(
            numbered(&json!(["a\n\n字", 9])),
            Some(json!([" 9| a", "10| ", "11| 字"]))
        );
    }
}
