use serde_json::{json, Value};
use std::collections::HashSet;

pub fn event(line: &Value) -> Option<Value> {
    let Some(data) = line.as_str()?.strip_prefix("data:") else {
        return Some(Value::Null);
    };
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return Some(Value::Null);
    }
    let Ok(mut event) = serde_json::from_str::<Value>(data) else {
        return Some(json!("raw"));
    };
    if !event.is_object() {
        return Some(Value::Null);
    }
    // Preserve provider item order and number precision in opaque replay data.
    match event["type"].as_str() {
        Some(
            "response.output_text.delta"
            | "response.reasoning_summary_text.delta"
            | "response.function_call_arguments.delta"
            | "content_block_delta"
            | "content_block_stop"
            | "response.function_call_arguments.done",
        ) => Some(event.take()),
        _ => Some(json!("raw")),
    }
}

fn collect<'a>(v: &'a Value, parts: &mut Vec<&'a str>, seen: &mut HashSet<&'a str>) {
    match v {
        Value::String(s) if !s.trim().is_empty() && seen.insert(s) => parts.push(s),
        Value::Array(items) => {
            for item in items {
                collect(item, parts, seen)
            }
        }
        Value::Object(obj) => {
            let kind = obj
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(
                kind.as_str(),
                "reasoning" | "reasoning_content" | "thinking" | "summary_text"
            ) {
                for key in [
                    "text",
                    "content",
                    "reasoning",
                    "reasoning_content",
                    "summary",
                ] {
                    if let Some(item) = obj.get(key) {
                        collect(item, parts, seen)
                    }
                }
            } else if let Some(item) = obj.get("summary") {
                collect(item, parts, seen)
            }
        }
        _ => (),
    }
}

pub fn reasoning(v: &Value) -> Option<Value> {
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    for item in v.as_array()? {
        collect(item, &mut parts, &mut seen)
    }
    if parts.len() == 1 {
        return Some(json!(parts[0]));
    }
    Some(json!(parts
        .iter()
        .map(|s| s.trim())
        .collect::<Vec<_>>()
        .join("\n\n")))
}

pub fn usage(v: &Value) -> Option<Value> {
    let total = v["total"].as_u64();
    let out = v["output"].as_u64()?;
    let read = v["read"].as_u64();
    let write = v["write"].as_u64();
    let cache = read.unwrap_or(0).checked_add(write.unwrap_or(0))?;
    let raw = match (v["input"].as_u64(), total) {
        (Some(n), _) => n,
        (None, Some(n)) => n.saturating_sub(out).saturating_sub(cache),
        _ => return Some(Value::Null),
    };
    let separate =
        total.is_some_and(|n| raw.checked_add(out).and_then(|s| s.checked_add(cache)) == Some(n));
    let input = if separate {
        raw
    } else {
        raw.saturating_sub(cache)
    };
    let valid_total =
        total.filter(|&n| input.checked_add(cache).and_then(|s| s.checked_add(out)) == Some(n));
    Some(
        json!({"input_tokens":input,"output_tokens":out,"total_tokens":valid_total,"cache_read_tokens":read,
        "cache_write_tokens":write,"reasoning_tokens":v["reasoning"].as_u64().filter(|n|*n<=out)}),
    )
}

pub fn attempt(v: &Value) -> Option<Value> {
    let cancelled = v.get(0)?.as_bool()?;
    let ordinary = v.get(1)?.as_bool()?;
    let retry = v.get(2)?.as_bool()?;
    let overflow = v.get(3)?.as_bool()?;
    let preserve = v.get(4)?.as_bool()?;
    Some(json!(if cancelled {
        "cancel"
    } else if ordinary && retry && overflow {
        "retry"
    } else if ordinary && preserve {
        "preserve"
    } else {
        "raise"
    }))
}

#[derive(Default)]
pub struct TurnEvents {
    stopped: bool,
    seen: [HashSet<Vec<u8>>; 3],
}

#[no_mangle]
pub extern "C" fn alembic_turn_new_v1() -> *mut TurnEvents {
    Box::into_raw(Box::new(TurnEvents::default()))
}

/// # Safety
/// The handle must be exclusively owned by one live turn. For events 0..=2,
/// data must remain readable for len bytes. Events 3 and 4 poll and stop.
#[no_mangle]
pub unsafe extern "C" fn alembic_turn_event_v1(
    handle: *mut TurnEvents,
    kind: u8,
    data: *const u8,
    len: usize,
) -> i32 {
    let Some(turn) = (unsafe { handle.as_mut() }) else {
        return -1;
    };
    match kind {
        3 | 4 => {
            turn.stopped |= kind == 4;
            i32::from(turn.stopped)
        }
        0..=2 if !data.is_null() && len <= isize::MAX as usize => {
            if turn.stopped {
                return 0;
            }
            let key = unsafe { std::slice::from_raw_parts(data, len) };
            let bucket = &mut turn.seen[kind as usize];
            i32::from(!bucket.contains(key) && bucket.insert(key.to_vec()))
        }
        _ => -1,
    }
}

/// # Safety
/// Free a live handle once, after the iterator has stopped using it.
#[no_mangle]
pub unsafe extern "C" fn alembic_turn_free_v1(handle: *mut TurnEvents) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) })
    }
}

#[test]
fn sticky_stop() {
    let mut state = TurnEvents::default();
    unsafe {
        assert_eq!(alembic_turn_event_v1(&mut state, 0, b"x".as_ptr(), 1), 1);
        assert_eq!(alembic_turn_event_v1(&mut state, 0, b"x".as_ptr(), 1), 0);
        assert_eq!(alembic_turn_event_v1(&mut state, 4, std::ptr::null(), 0), 1);
        assert_eq!(alembic_turn_event_v1(&mut state, 1, b"x".as_ptr(), 1), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancel_wins() {
        assert_eq!(
            attempt(&json!([true, true, true, true, true])),
            Some(json!("cancel"))
        )
    }
    #[test]
    fn cache_conventions() {
        for (n, t) in [(10, 12), (7, 12)] {
            let u = usage(&json!({"input":n,"total":t,"read":3,"output":2,"reasoning":3})).unwrap();
            assert_eq!(u["input_tokens"], 7);
            assert!(u["reasoning_tokens"].is_null());
        }
    }
    #[test]
    fn nested_thought() {
        assert_eq!(
            reasoning(&json!([{"type":"thinking","text":"one","summary":["one","two"]}])),
            Some(json!("one\n\ntwo"))
        );
    }
}
