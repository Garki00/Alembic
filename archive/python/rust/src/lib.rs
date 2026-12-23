fn estimate(text: &str) -> usize {
    let mut full = 0;
    let mut other = 0;
    for ch in text.chars() {
        match ch {
            '\u{4e00}'..='\u{9fff}' | '\u{3040}'..='\u{30ff}' => full += 1,
            _ => other += 1,
        }
    }
    full + other / 4
}

/// Returns usize::MAX for invalid UTF-8 or an invalid buffer length.
///
/// # Safety
/// A non-null pointer must reference len readable bytes for the entire call.
#[no_mangle]
pub unsafe extern "C" fn alembic_estimate_v1(data: *const u8, len: usize) -> usize {
    if data.is_null() || len > isize::MAX as usize {
        return usize::MAX;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    std::str::from_utf8(bytes).map_or(usize::MAX, estimate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_characters() {
        assert_eq!(estimate(""), 0);
        assert_eq!(estimate("中あア😀\0ab"), 4);
        assert_eq!(estimate("abc中"), 1);
    }

    #[test]
    fn invalid_input() {
        unsafe {
            assert_eq!(alembic_estimate_v1(std::ptr::null(), 1), usize::MAX);
            assert_eq!(alembic_estimate_v1([255].as_ptr(), 1), usize::MAX);
        }
    }
}

#[repr(C)]
#[derive(Debug, PartialEq)]
pub struct Budget {
    trigger: u64,
    retain: u64,
}

#[no_mangle]
pub extern "C" fn alembic_budget_v1(
    total: u64,
    reserve: u64,
    room: u64,
    ceiling: u64,
    retain: u64,
    ratio: f64,
) -> Budget {
    let usable = total - reserve.min(total / 2);
    let available = if room >= usable {
        usable
    } else {
        usable - room
    };
    let trigger = ceiling.min(available).max(1);
    let keep = if retain == u64::MAX {
        (usable as f64 * ratio) as u64
    } else {
        retain
    };
    Budget {
        trigger,
        retain: keep.min(trigger - 1).max(1),
    }
}

#[no_mangle]
pub extern "C" fn alembic_anchor_v1(prompt: u64, current: u64, sampled: u64) -> u64 {
    ((prompt as u128 + current as u128).saturating_sub(sampled as u128)).min(u64::MAX as u128)
        as u64
}

/// Select a safe boundary inside a suffix. Tags: 0 other, 1 human, 2 tool.
/// Returns usize::MAX when an earlier chunk is needed to find the caller.
///
/// # Safety
/// tags must point to len readable bytes for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn alembic_boundary_v1(
    tags: *const u8,
    len: usize,
    mut start: usize,
    at_floor: bool,
    prefer_human: bool,
) -> usize {
    if tags.is_null() || len > isize::MAX as usize || start >= len {
        return usize::MAX;
    }
    let roles = unsafe { std::slice::from_raw_parts(tags, len) };
    while roles[start] == 2 {
        if start == 0 {
            return if at_floor { 0 } else { usize::MAX };
        }
        start -= 1;
    }
    if prefer_human && (start > 0 || !at_floor) {
        start += roles[start..]
            .iter()
            .position(|&role| role == 1)
            .unwrap_or(0);
    }
    start
}

#[cfg(test)]
mod decision_tests {
    use super::*;

    #[test]
    fn clamps_and_anchor_delta() {
        assert_eq!(
            alembic_budget_v1(256, 999, 128, 230, u64::MAX, 0.5),
            Budget {
                trigger: 128,
                retain: 64
            }
        );
        assert_eq!(alembic_anchor_v1(u64::MAX, 5, 6), u64::MAX - 1);
        assert_eq!(alembic_anchor_v1(5, 1, 8), 0);
    }

    #[test]
    fn preserves_tools_and_floor() {
        let tags = [0, 2, 2, 1];
        unsafe {
            assert_eq!(alembic_boundary_v1(tags.as_ptr(), 4, 2, true, true), 0);
            assert_eq!(alembic_boundary_v1(tags.as_ptr(), 4, 2, false, true), 3);
            assert_eq!(
                alembic_boundary_v1(tags[1..].as_ptr(), 3, 1, false, true),
                usize::MAX
            );
        }
    }
}

#[no_mangle]
pub extern "C" fn alembic_over_limit_v1(tokens: u64, limit: u64, count: u64, cap: u64) -> bool {
    tokens > limit || (cap != 0 && count > cap)
}

#[test]
fn limits_are_strict() {
    assert!(!alembic_over_limit_v1(10, 10, 3, 3));
    assert!(!alembic_over_limit_v1(10, 10, 4, 0));
    assert!(alembic_over_limit_v1(10, 10, 4, 3));
    assert!(alembic_over_limit_v1(11, 10, 4, 0));
}

mod stream;

mod gate;
mod output;
mod policy;
mod runtime;
mod tools;
mod turn;
