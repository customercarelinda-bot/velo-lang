//! A worker pool belongs to one Velo entrypoint. Nested spawns reuse their
//! parent's pool. Draining it before unloading a JIT module also covers tasks
//! whose Velo handle was dropped before they finished.
use super::*;
use crate::{VeloChannel, VeloMutex, VeloPool, VeloTask, take_error};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Outcome<T> = Result<T, RtError>;

/// One owned value in the 64-bit Velo ABI. The lowering pass restricts values
/// crossing threads to scalars, immutable text and thread-safe handles. Each
/// retained ARC word, including a detached task's result, is released once.
struct Word {
    value: i64,
    managed: bool,
}
impl Word {
    fn borrow(value: i64, managed: bool) -> Self {
        Self {
            value: if managed { retain(value) } else { value },
            managed,
        }
    }
    fn take(mut self) -> i64 {
        self.managed = false;
        self.value
    }
    fn copy(&self) -> i64 {
        if self.managed {
            retain(self.value)
        } else {
            self.value
        }
    }
}
impl Drop for Word {
    fn drop(&mut self) {
        if self.managed {
            release(self.value);
        }
    }
}

thread_local! {
    static POOL:RefCell<Option<Arc<VeloPool>>>=const {RefCell::new(None)};
}
fn current_pool() -> Outcome<Arc<VeloPool>> {
    POOL.with_borrow_mut(|slot| {
        if let Some(pool) = slot {
            return Ok(pool.clone());
        }
        let workers = std::thread::available_parallelism()
            .map_or(2, usize::from)
            .clamp(2, 32);
        let pool = Arc::new(VeloPool::new(workers)?);
        *slot = Some(pool.clone());
        Ok(pool)
    })
}
struct Restore(Option<Arc<VeloPool>>);
impl Drop for Restore {
    fn drop(&mut self) {
        POOL.set(self.0.take());
    }
}

type Job = Mutex<Option<VeloTask<Word>>>;

/// A compiled function value is a record with a 16-byte header followed by
/// the code address and the environment. The module outlives these calls.
fn callback(env: i64) -> Outcome<i64> {
    let words = get::<[i64; 3]>(env)?;
    if words[0] < 8 || words[2] == 0 {
        return Err(invalid("invalid closure"));
    }
    Ok(words[2])
}
pub(super) fn spawn(env: i64, kind: i64) -> Outcome<i64> {
    let address = callback(env)?;
    let closure = Word::borrow(env, true);
    let pool = current_pool()?;
    let nested = pool.clone();
    let task = pool.spawn(move || {
        // Move the whole owner, not just the Copy word, into this job.
        let captured = closure;
        let _restore = Restore(POOL.replace(Some(nested)));
        // SAFETY: The compiler validates the nullary closure, its captures and
        // its return type, and the entrypoint waits before JIT memory is freed.
        let entry: unsafe extern "C" fn(i64) -> i64 =
            unsafe { std::mem::transmute(address as usize) };
        let result = Word {
            value: unsafe { entry(captured.value) },
            managed: is_ref(kind),
        };
        if let Some(error) = take_error() {
            return Err(error);
        }
        Ok(result)
    })?;
    owned(Mutex::new(Some(task)))
}
pub(super) fn join(handle: i64) -> Outcome<i64> {
    let task = get::<Job>(handle)?
        .lock()
        .map_err(|_| invalid("task lock poisoned"))?
        .take()
        .ok_or_else(|| invalid("task has already been joined"))?;
    task.join().map(Word::take)
}
pub(super) fn drain() -> Outcome<i64> {
    if let Some(pool) = POOL.take() {
        pool.drain()?;
        pool.shutdown()?;
    }
    Ok(0)
}
pub(super) fn sleep(ms: i64) -> Outcome<i64> {
    let delay = u64::try_from(ms).map_err(|_| invalid("negative sleep duration"))?;
    std::thread::sleep(Duration::from_millis(delay));
    Ok(0)
}

pub(super) fn task_sleep(ms: i64) -> Outcome<i64> {
    let delay = u64::try_from(ms).map_err(|_| invalid("task delay out of range"))?;
    // Never hold a RefCell borrow while a nested job replaces the pool.
    if let Some(pool) = POOL.with_borrow(Clone::clone) {
        pool.delay(Duration::from_millis(delay))?;
    } else {
        return sleep(ms);
    }
    Ok(0)
}

pub(super) fn channel(capacity: i64) -> Outcome<i64> {
    let cap = usize::try_from(capacity).map_err(|_| invalid("negative channel capacity"))?;
    owned(VeloChannel::<Word>::new(cap))
}
pub(super) fn send(channel: i64, value: i64, kind: i64) -> Outcome<i64> {
    let queue = get::<VeloChannel<Word>>(channel)?;
    match queue.send(Word::borrow(value, is_ref(kind))) {
        Ok(()) => Ok(1),
        Err(e) if e.kind == crate::ErrorKind::Closed => Ok(0),
        Err(e) => Err(e),
    }
}
pub(super) fn recv(channel: i64) -> Outcome<i64> {
    match get::<VeloChannel<Word>>(channel)?.recv() {
        Some(v) => {
            let managed = v.managed;
            some(v.take(), managed)
        }
        None => none(),
    }
}
pub(super) fn close(channel: i64) -> Outcome<i64> {
    get::<VeloChannel<Word>>(channel)?.close();
    Ok(0)
}

pub(super) fn mutex(value: i64, kind: i64) -> Outcome<i64> {
    owned(VeloMutex::new(Word::borrow(value, is_ref(kind))))
}
pub(super) fn read(handle: i64) -> Outcome<i64> {
    get::<VeloMutex<Word>>(handle)?.with(|v| v.copy())
}
pub(super) fn swap(handle: i64, value: i64) -> Outcome<i64> {
    get::<VeloMutex<Word>>(handle)?.with(|v| {
        let replacement = Word::borrow(value, v.managed);
        std::mem::replace(v, replacement).take()
    })
}
pub(super) fn update(handle: i64, env: i64) -> Outcome<i64> {
    let address = callback(env)?;
    // SAFETY: The synchronous callback has a single borrowed Velo argument
    // and returns an owned value of the same concrete type. The caller holds
    // the closure alive for the entire invocation.
    let entry: unsafe extern "C" fn(i64, i64) -> i64 =
        unsafe { std::mem::transmute(address as usize) };
    get::<VeloMutex<Word>>(handle)?.with(|v| {
        let replacement = Word {
            value: unsafe { entry(env, v.value) },
            managed: v.managed,
        };
        *v = replacement;
        v.copy()
    })
}
