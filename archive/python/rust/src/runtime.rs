use serde_json::{json, Value};
use std::ffi::{c_char, CString};

use crate::{tools, turn};

fn run(op: &str, input: &Value) -> Option<Value> {
    match op {
        "numbered" => crate::output::numbered(input),
        "git_status" => crate::output::git_status(input),
        "find_block" => crate::output::find_block(input),
        "log_tail" => crate::output::log_tail(input),
        "todos" => crate::output::todos(input),
        "truncate" => crate::output::truncate(input),
        "registration" => tools::registration(input),
        "child" => crate::policy::child(input),
        "environment" => crate::policy::environment(input),
        "extension" => crate::policy::extension(input),
        "grant" => crate::policy::grant(input),
        "path" => crate::policy::path(input),
        "receipt" => crate::policy::receipt(input),
        "sid" => crate::policy::sid(input),
        "usage" => turn::usage(input),
        "reasoning" => turn::reasoning(input),
        "attempt" => turn::attempt(input),
        "event" => turn::event(input),
        "permission" => tools::permission(input),
        "exposure" => tools::exposure(input),
        "rank" => tools::rank(input),
        "replace" => tools::replace(input),
        "route" => tools::route(input),
        "terminal" => tools::terminal(input),
        "read" => tools::read_guard(input),
        "file_tokens" => {
            let text = input.as_str()?;
            let weight: usize = text
                .chars()
                .map(|c| {
                    if ('\u{4e00}'..='\u{9fff}').contains(&c) {
                        2
                    } else {
                        1
                    }
                })
                .sum();
            Some(json!(weight.div_ceil(3)))
        }
        _ => None,
    }
}

fn dispatch(data: &[u8]) -> Option<CString> {
    let request: Value = serde_json::from_slice(data).ok()?;
    let result = run(request.get(0)?.as_str()?, request.get(1)?)?;
    CString::new(serde_json::to_vec(&result).ok()?).ok()
}

/// # Safety
/// The input must be readable for len bytes. Release non-null outputs with alembic_json_free_v1.
#[no_mangle]
pub unsafe extern "C" fn alembic_json_v1(data: *const u8, len: usize) -> *mut c_char {
    if data.is_null() || len > isize::MAX as usize {
        return std::ptr::null_mut();
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    std::panic::catch_unwind(|| dispatch(bytes))
        .ok()
        .flatten()
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// The pointer must be an unmodified live output of alembic_json_v1, released once.
#[no_mangle]
pub unsafe extern "C" fn alembic_json_free_v1(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_input() {
        for data in ["", "[]", r#"["permission",{}]"#, r#"["missing",null]"#] {
            assert!(dispatch(data.as_bytes()).is_none());
        }
    }
}
