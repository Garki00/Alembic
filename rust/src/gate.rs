use std::sync::{Condvar, Mutex};

pub struct Gate {
    limit: usize,
    active: Mutex<usize>,
    available: Condvar,
}

impl Gate {
    fn acquire(&self, blocking: bool) -> i32 {
        let Ok(mut count) = self.active.lock() else {
            return -1;
        };
        while *count >= self.limit {
            if !blocking {
                return 0;
            }
            let Ok(next) = self.available.wait(count) else {
                return -1;
            };
            count = next;
        }
        *count += 1;
        1
    }
    fn release(&self) -> bool {
        let Ok(mut count) = self.active.lock() else {
            return false;
        };
        if *count == 0 {
            return false;
        }
        *count -= 1;
        self.available.notify_one();
        true
    }
}

#[no_mangle]
pub extern "C" fn alembic_gate_new_v1(limit: usize) -> *mut Gate {
    if limit == 0 {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(Gate {
        limit,
        active: Mutex::new(0),
        available: Condvar::new(),
    }))
}

/// # Safety
/// The caller must hold a live shared handle throughout the wait.
#[no_mangle]
pub unsafe extern "C" fn alembic_gate_acquire_v1(handle: *const Gate, blocking: bool) -> i32 {
    let Some(gate) = (unsafe { handle.as_ref() }) else {
        return -1;
    };
    gate.acquire(blocking)
}

/// # Safety
/// The handle must be live for the whole operation.
#[no_mangle]
pub unsafe extern "C" fn alembic_gate_release_v1(handle: *const Gate) -> bool {
    let Some(gate) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    gate.release()
}

/// # Safety
/// Only free the unique handle after all acquisitions and releases have returned.
#[no_mangle]
pub unsafe extern "C" fn alembic_gate_free_v1(handle: *mut Gate) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) })
    }
}

#[test]
fn bounded_slots() {
    let gate = Gate {
        limit: 1,
        active: Mutex::new(0),
        available: Condvar::new(),
    };
    assert_eq!(gate.acquire(true), 1);
    assert_eq!(gate.acquire(false), 0);
    assert!(gate.release());
    assert!(!gate.release());
    assert_eq!(gate.acquire(false), 1);
}
