//! Optional process-wide audit of logical ARC/unique allocation lifetimes.
//! The small block pool may retain physical pages. Its recycling is deliberately
//! downstream of unregistration. No user destructor runs under the audit lock.
use super::Cleanup;
use crate::{ErrorKind, RtError, record_error};
use std::{
    collections::HashMap,
    io::Write,
    sync::{LazyLock, Mutex, MutexGuard},
};

#[derive(Default)]
pub(super) struct State {
    live: HashMap<usize, &'static str>,
    allocated: u64,
    freed: u64,
    strong: i128,
    peak: usize,
    invalid: u64,
    double_free: u64,
}

static AUDIT: LazyLock<Option<Mutex<State>>> = LazyLock::new(|| {
    (std::env::var_os("VELO_AUDIT_MEM").as_deref() == Some(std::ffi::OsStr::new("1"))).then(|| {
        Mutex::new(State {
            live: HashMap::with_capacity(4096),
            ..State::default()
        })
    })
});

fn lock() -> Option<MutexGuard<'static, State>> {
    AUDIT
        .as_ref()
        .map(|m| m.lock().unwrap_or_else(|p| p.into_inner()))
}

pub(super) fn register(data: *mut u8, cleanup: Cleanup) {
    if let Some(mut state) = lock() {
        let kind = match cleanup {
            Cleanup::Generated(_) => "generated",
            Cleanup::Record(_) => "record",
            Cleanup::Words => "vector",
            Cleanup::Dictionary => "dictionary",
            Cleanup::InternedString => "interned-string",
            Cleanup::Rust(_) => "rust",
        };
        if state.live.insert(data as usize, kind).is_some() {
            state.invalid += 1;
        }
        state.allocated += 1;
        state.strong += 1;
        state.peak = state.peak.max(state.live.len());
    }
}

/// Keep the registry locked until the reference count is updated. In particular,
/// two erroneous releases racing on the same last reference cannot both enter
/// the allocator. Do not dereference an unregistered address even to log it.
pub(super) fn access(
    data: *mut u8,
    release: bool,
) -> Result<Option<MutexGuard<'static, State>>, i32> {
    let Some(mut state) = lock() else {
        return Ok(None);
    };
    if state.live.contains_key(&(data as usize)) {
        return Ok(Some(state));
    }
    let reason = if release {
        state.double_free += 1;
        "double release or foreign handle"
    } else {
        state.invalid += 1;
        "access to released or foreign handle"
    };
    drop(state);
    let error = RtError::new(ErrorKind::Invalid, format!("ARC audit: {reason} {data:p}"));
    let code = error.code();
    record_error(error);
    Err(code)
}

// Count ownership changes while still holding the same registry lock as the
// corresponding atomic update. A final release is counted by unregister(),
// including the unique-owner path and after a record's destructor returns.
pub(super) fn retained(guard: Option<MutexGuard<'static, State>>) {
    if let Some(mut state) = guard {
        state.strong += 1;
    }
}

pub(super) fn shared_release(guard: Option<MutexGuard<'static, State>>) {
    if let Some(mut state) = guard {
        state.strong -= 1;
    }
}

pub(super) fn unregister(guard: Option<MutexGuard<'static, State>>, data: *mut u8) {
    if let Some(mut state) = guard {
        state.live.remove(&(data as usize));
        state.freed += 1;
        state.strong -= 1;
    }
}

/// Call after draining tasks and dropping all program owners. An embedded
/// runtime can use the same boundary at the end of its final JIT session.
#[unsafe(no_mangle)]
pub extern "C" fn velo_audit_finish() -> i32 {
    if AUDIT.is_none() {
        return 0;
    }
    // Actually release the pool's references. Outstanding application handles
    // remain registered; subtracting cache entries would conceal these leaks.
    crate::collections::intern::clear();
    super::clear_thread_cache();
    let Some(state) = lock() else { return 0 };
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(
        stderr,
        "[velo-audit] allocated={} freed={} peak={} live={} double_free={} invalid={} strong={}",
        state.allocated,
        state.freed,
        state.peak,
        state.live.len(),
        state.double_free,
        state.invalid,
        state.strong
    );
    for (address, kind) in state.live.iter().take(8) {
        let _ = writeln!(stderr, "[velo-audit] live {kind} at 0x{address:x}");
    }
    i32::from(
        !state.live.is_empty()
            || state.allocated != state.freed
            || state.strong != 0
            || state.double_free != 0
            || state.invalid != 0,
    )
}
