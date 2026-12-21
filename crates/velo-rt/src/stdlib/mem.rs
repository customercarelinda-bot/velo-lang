//! std.mem owns its pages and exposes only checked, zero-based cell indices.
use super::*;
use crate::memory::Slots;
use std::sync::{Mutex, MutexGuard};

fn arena<'a>(handle: i64) -> Result<MutexGuard<'a, Slots>, RtError> {
    get::<Mutex<Slots>>(handle)?
        .lock()
        .map_err(|_| invalid("arena is poisoned"))
}

std_exports! {
    fn velo_std_arena_new(chunk, limit) { owned(Mutex::new(Slots::new(chunk, limit)?)) }
    fn velo_std_arena_alloc(handle, count) { arena(handle)?.alloc(count) }
    fn velo_std_arena_get(handle, index) { Ok(*arena(handle)?.at(index)?) }
    fn velo_std_arena_set(handle, index, value) {
        *arena(handle)?.at(index)? = value;
        Ok(0)
    }
    fn velo_std_arena_used(handle) { Ok(arena(handle)?.used()) }
    fn velo_std_arena_reserved(handle) { Ok(arena(handle)?.reserved()) }
    fn velo_std_arena_reset(handle) {
        arena(handle)?.reset();
        Ok(0)
    }
}
