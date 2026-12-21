//! Process-wide, bounded interning for immutable literal and state handles.
//! JIT addresses can be reused after a reload, so compare contents, never
//! addresses. A slot owns one strong reference independently of all callers.
use crate::{ErrorKind, RtError, VeloStr, memory::owned, velo_arc_release, velo_arc_retain};
use std::sync::Mutex;

const SLOTS: usize = 4096;
const MAX_BYTES: usize = 512;
struct Entry(*mut VeloStr);
// SAFETY: the pointee is immutable and the ARC counter is atomic. A lookup
// holds the slot lock until it acquires its own reference.
unsafe impl Send for Entry {}
impl Drop for Entry {
    fn drop(&mut self) {
        unsafe {
            velo_arc_release(self.0.cast());
        }
    }
}
static POOL: [Mutex<Option<Entry>>; SLOTS] = [const { Mutex::new(None) }; SLOTS];

pub(crate) fn clear() {
    for slot in &POOL {
        let entry = slot.lock().unwrap_or_else(|p| p.into_inner()).take();
        drop(entry);
    }
}

fn slot(bytes: &[u8]) -> usize {
    use std::hash::{BuildHasher, RandomState};
    static HASH: std::sync::LazyLock<RandomState> = std::sync::LazyLock::new(RandomState::new);
    HASH.hash_one(bytes) as usize % SLOTS
}

pub(crate) fn lookup(input: &[u8]) -> Result<*mut VeloStr, RtError> {
    if input.len() > MAX_BYTES {
        return owned(VeloStr::from_utf8(input)?);
    }
    let mut cached = POOL[slot(input)].lock().unwrap_or_else(|p| p.into_inner());
    if !cached
        .as_ref()
        .is_some_and(|entry| unsafe { &*entry.0 }.as_str().as_bytes() == input)
    {
        *cached = Some(Entry(crate::memory::interned_string(VeloStr::from_utf8(
            input,
        )?)?));
    }
    let data = cached.as_ref().unwrap().0;
    if unsafe { velo_arc_retain(data.cast()) } != 0 {
        return Err(RtError::new(
            ErrorKind::Overflow,
            "interned string ARC overflow",
        ));
    }
    Ok(data)
}

/// The caller holds a live strong reference to this immutable string.
pub(crate) unsafe fn detach(data: *mut VeloStr) {
    let index = slot(unsafe { &*data }.as_bytes());
    let mut cached = POOL[index].lock().unwrap_or_else(|p| p.into_inner());
    if cached.as_ref().is_some_and(|entry| entry.0 == data) {
        *cached = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    static EXCLUSIVE: Mutex<()> = Mutex::new(());

    #[test]
    fn exclusive_transfer_evicts_the_cache_but_still_rejects_real_aliases() {
        let _guard = EXCLUSIVE.lock().unwrap();
        unsafe {
            let key = lookup(b"level-42").unwrap();
            assert_eq!(velo_arc_retain(key.cast()), 0);
            assert_eq!(crate::velo_unique_check(key.cast()), 0);
            assert_eq!(velo_arc_release(key.cast()), 0);
            assert_eq!(crate::velo_unique_check(key.cast()), 1);
            let next = lookup(b"level-42").unwrap();
            assert_ne!(key, next);
            assert_eq!(crate::velo_unique_destroy(key.cast()), 0);
            assert_eq!(crate::velo_unique_check(next.cast()), 1);
            assert_eq!(crate::velo_unique_destroy(next.cast()), 0);

            let state = lookup(b"playing").unwrap();
            let reader = lookup(b"playing").unwrap();
            assert_eq!(crate::velo_unique_destroy(state.cast()), 0);
            assert_eq!((*reader).as_str(), "playing");
            assert_eq!(velo_arc_release(reader.cast()), 0);
        }
    }

    #[test]
    fn repeated_keys_and_reused_jit_addresses() {
        let _guard = EXCLUSIVE.lock().unwrap();
        let mut buffer = String::from("running/动画");
        let first = lookup(buffer.as_bytes()).unwrap();
        let second = lookup("running/动画".as_bytes()).unwrap();
        assert_eq!(first, second);
        buffer.replace_range(..7, "falling");
        let other = lookup(buffer.as_bytes()).unwrap();
        unsafe {
            assert_eq!((*first).as_str(), "running/动画");
            assert_eq!((*other).as_str(), "falling/动画");
            for p in [first, second, other] {
                assert_eq!(velo_arc_release(p.cast()), 0);
            }
        }
    }
    #[test]
    fn eviction_preserves_outstanding_references() {
        let _guard = EXCLUSIVE.lock().unwrap();
        let first = lookup(b"walking").unwrap();
        let collision = (0..)
            .map(|i| i.to_string())
            .find(|s| slot(s.as_bytes()) == slot(b"walking"))
            .unwrap();
        let second = lookup(collision.as_bytes()).unwrap();
        unsafe {
            assert_eq!((*first).as_str(), "walking");
            assert_eq!((*second).as_str(), collision);
            velo_arc_release(first.cast());
            velo_arc_release(second.cast());
        }
    }
}
