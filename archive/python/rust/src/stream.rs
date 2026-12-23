use std::collections::HashMap;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    data: *const u8,
    len: usize,
}

impl Bytes {
    fn view(data: &[u8]) -> Self {
        Self {
            data: data.as_ptr(),
            len: data.len(),
        }
    }

    unsafe fn read(&self) -> Option<&[u8]> {
        if self.len == 0 {
            return Some(&[]);
        }
        if self.data.is_null() || self.len > isize::MAX as usize {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(self.data, self.len) })
    }
}

#[repr(C)]
pub struct Fields {
    id: Bytes,
    name: Bytes,
    args: Bytes,
}

struct Call {
    id: Vec<u8>,
    name: Vec<u8>,
    args: Vec<u8>,
}

#[derive(Default)]
pub struct Stream {
    // A completed slot remains present to suppress duplicate terminal events.
    slots: HashMap<i64, Option<Call>>,
}

impl Stream {
    fn apply(&mut self, op: u8, index: i64, id: &[u8], name: &[u8], args: &[u8]) -> Option<Call> {
        if op == 0 {
            let slot = self.slots.entry(index).or_insert_with(|| {
                Some(Call {
                    id: Vec::new(),
                    name: Vec::new(),
                    args: Vec::new(),
                })
            });
            if let Some(call) = slot {
                call.id = id.to_vec();
                call.name = name.to_vec();
                call.args.clear();
            }
            return None;
        }
        let slot = self.slots.get_mut(&index)?;
        if op == 1 {
            slot.as_mut()?.args.extend_from_slice(args);
            return None;
        }
        let mut call = slot.take()?;
        if call.id.is_empty() {
            call.id.extend_from_slice(id);
        }
        if call.name.is_empty() {
            call.name.extend_from_slice(name);
        }
        if call.args.is_empty() {
            call.args.extend_from_slice(args);
        }
        Some(call)
    }
}

#[derive(Default)]
pub struct Handle {
    stream: Stream,
    output: Option<Call>,
}

#[no_mangle]
pub extern "C" fn alembic_stream_new_v1() -> *mut Handle {
    Box::into_raw(Box::new(Handle::default()))
}

/// # Safety
/// Pass an exclusively owned live handle from new exactly once.
#[no_mangle]
pub unsafe extern "C" fn alembic_stream_free_v1(handle: *mut Handle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

/// Apply begin (0), append (1), or finish (2). Returns 1 for completed output,
/// 0 for pending or ignored events, and -1 for invalid input.
///
/// # Safety
/// The handle must be live and exclusively borrowed. Fields must be writable
/// and point to readable input independent of the handle. Copy returned bytes
/// before the next operation or free.
#[no_mangle]
pub unsafe extern "C" fn alembic_stream_event_v1(
    handle: *mut Handle,
    op: u8,
    index: i64,
    fields: *mut Fields,
) -> i32 {
    if op > 2 || handle.is_null() || fields.is_null() {
        return -1;
    }
    let state = unsafe { &mut *handle };
    let f = unsafe { &mut *fields };
    let (Some(id), Some(name), Some(args)) =
        (unsafe { f.id.read() }, unsafe { f.name.read() }, unsafe {
            f.args.read()
        })
    else {
        return -1;
    };
    state.output = state.stream.apply(op, index, id, name, args);
    let Some(call) = &state.output else {
        return 0;
    };
    *f = Fields {
        id: Bytes::view(&call.id),
        name: Bytes::view(&call.name),
        args: Bytes::view(&call.args),
    };
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaving_and_terminal_events() {
        let mut s = Stream::default();
        assert!(s.apply(2, 0, b"", b"", b"").is_none());
        s.apply(0, 0, b"a", b"", b"");
        s.apply(0, 1, b"", b"", b"");
        s.apply(1, 0, b"", b"", b"x\0");
        let b = s.apply(2, 1, b"b", b"g", b"{}").unwrap();
        assert_eq!(b.args, b"{}");
        s.apply(1, 0, b"", b"", b"y");
        let a = s.apply(2, 0, b"ignored", b"f", b"ignored").unwrap();
        assert_eq!(a.id, b"a");
        assert_eq!(a.name, b"f");
        assert_eq!(a.args, b"x\0y");
        s.apply(0, 0, b"", b"", b"");
        assert!(s.apply(2, 0, b"", b"", b"").is_none());
    }

    #[test]
    fn null_input_is_rejected() {
        let mut h = Handle::default();
        assert_eq!(
            unsafe { alembic_stream_event_v1(&mut h, 0, 0, std::ptr::null_mut()) },
            -1
        );
    }
}
