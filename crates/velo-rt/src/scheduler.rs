//! 显式线程池、任务句柄及进程内同步。任务可以分离，最后一个池所有者负责收尾。
//! 所有调度状态由池持有，进程退出不依赖静态线程池的析构顺序。

mod abi;
mod sync;
#[cfg(test)]
mod tests;

pub use abi::*;
pub use sync::{VeloChannel, VeloMutex};

use crate::{ErrorKind, RtError, protect, task_context};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type Outcome<T> = Result<T, RtError>;

struct Job {
    id: u64,
    run: Box<dyn FnOnce() + Send>,
}

#[derive(Default)]
struct Queue {
    ready: VecDeque<Job>,
    next_id: u64,
    pending: usize, // 排队中和正在执行的任务总数
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    available: Condvar,
    idle: Condvar,
}

// 池内部的锁只保护队列，不持锁运行用户代码。用户可见的 VeloMutex 单独处理毒化。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

thread_local! {
    // 工作线程可在等待直接依赖时执行嵌套任务。只保存用于比较的身份，不解引用裸指针。
    static RUNNING: RefCell<Vec<(*const Shared, u64)>> = const { RefCell::new(Vec::new()) };
    static HELD: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

// A thread holding a mutex can join a task that needs that very mutex.
// Represent both waits in one graph. Every blocked task and every lock it
// owns depend on a single target until this wait ends. The task's Weak or
// a borrow of the mutex keeps each address stable throughout that interval.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Resource {
    Task(usize, u64),
    Mutex(usize),
}
static WAITS: LazyLock<Mutex<HashMap<Resource, Resource>>> = LazyLock::new(Mutex::default);

struct Wait {
    caller: Option<Resource>,
    mutexes: Vec<usize>,
}
impl Wait {
    fn begin(target: Resource) -> Outcome<Option<Self>> {
        let caller = RUNNING.with_borrow(|stack| {
            stack
                .last()
                .map(|&(pool, id)| Resource::Task(pool as usize, id))
        });
        HELD.with_borrow(|held| {
            if caller.is_none() && held.is_empty() {
                return Ok(None);
            }
            let mut waits = lock(&WAITS);
            let mut next = target;
            loop {
                if Some(next) == caller || matches!(next, Resource::Mutex(m) if held.contains(&m)) {
                    return Err(match target {
                        Resource::Task(..) => RtError::new(ErrorKind::Task, "cyclic task wait"),
                        Resource::Mutex(..) if target == next => {
                            RtError::new(ErrorKind::Invalid, "recursive mutex acquisition")
                        }
                        Resource::Mutex(..) => {
                            RtError::new(ErrorKind::Invalid, "cyclic mutex acquisition")
                        }
                    });
                }
                let Some(&following) = waits.get(&next) else {
                    break;
                };
                next = following;
            }
            if let Some(task) = caller {
                waits.insert(task, target);
            }
            let mut mutexes = Vec::new();
            for &address in held {
                // A nested task executed inline may inherit the caller's
                // held locks. Preserve the parent's edges until it resumes.
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    waits.entry(Resource::Mutex(address))
                {
                    slot.insert(target);
                    mutexes.push(address);
                }
            }
            Ok(Some(Self { caller, mutexes }))
        })
    }
}
impl Drop for Wait {
    fn drop(&mut self) {
        let mut waits = lock(&WAITS);
        if let Some(task) = self.caller {
            waits.remove(&task);
        }
        for &address in &self.mutexes {
            waits.remove(&Resource::Mutex(address));
        }
    }
}

impl Shared {
    fn is_worker(&self) -> bool {
        RUNNING.with(|stack| {
            stack
                .borrow()
                .last()
                .is_some_and(|(pool, _)| std::ptr::eq(*pool, self))
        })
    }

    fn run(&self, job: Job) {
        RUNNING.with(|stack| stack.borrow_mut().push((self, job.id)));
        // 任务体本身由 protect 转换错误。这里再隔离分离任务的返回值析构等异常。
        let _ = catch_unwind(AssertUnwindSafe(job.run));
        RUNNING.with(|stack| stack.borrow_mut().pop());
        let mut queue = lock(&self.queue);
        queue.pending -= 1;
        if queue.pending == 0 {
            self.idle.notify_all();
        }
    }

    fn work(&self) {
        loop {
            let mut queue = lock(&self.queue);
            while queue.ready.is_empty() && !queue.closed {
                queue = self
                    .available
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            let Some(job) = queue.ready.pop_front() else {
                return;
            };
            drop(queue);
            self.run(job);
        }
    }

    fn close(&self) {
        lock(&self.queue).closed = true;
        self.available.notify_all();
    }
}

/// 固定大小线程池。用 Arc<VeloPool> 在任务之间共享池。
pub struct VeloPool {
    shared: Arc<Shared>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl VeloPool {
    /// workers 必须为正。部分创建失败时，已创建的线程也会退出并被回收。
    pub fn new(workers: usize) -> Outcome<Self> {
        if workers == 0 {
            return Err(RtError::new(
                ErrorKind::Invalid,
                "pool requires at least one worker",
            ));
        }
        let mut handles = Vec::new();
        handles
            .try_reserve_exact(workers)
            .map_err(|_| RtError::new(ErrorKind::Allocation, "too many worker handles"))?;
        let mut pool = Self {
            shared: Arc::new(Shared::default()),
            workers: Mutex::new(handles),
        };
        for i in 0..workers {
            let shared = pool.shared.clone();
            let worker = thread::Builder::new()
                .name(format!("velo-worker-{i}"))
                .spawn(move || shared.work())?;
            pool.workers
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .push(worker);
        }
        Ok(pool)
    }

    /// 提交一次性计算。丢弃返回句柄不会取消任务。
    pub fn spawn<T, F>(&self, f: F) -> Outcome<VeloTask<T>>
    where
        F: FnOnce() -> Outcome<T> + Send + 'static,
        T: Send + 'static,
    {
        self.submit(f, Ok)
    }

    // 先准备好结果句柄再入队。ABI 分配或队列预留失败时，不会有任务在后台悄悄运行。
    fn submit<T, F, H>(
        &self,
        f: F,
        make_handle: impl FnOnce(VeloTask<T>) -> Outcome<H>,
    ) -> Outcome<H>
    where
        F: FnOnce() -> Outcome<T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = sync_channel(1);
        let task = task_context(move || protect(f));
        let run: Box<dyn FnOnce() + Send> = Box::new(move || {
            let _ = tx.send(task());
        });
        let mut queue = lock(&self.shared.queue);
        if queue.closed {
            return Err(RtError::new(
                ErrorKind::Closed,
                "thread pool is shutting down",
            ));
        }
        queue
            .ready
            .try_reserve(1)
            .map_err(|_| RtError::new(ErrorKind::Allocation, "cannot grow task queue"))?;
        let id = queue.next_id;
        let next = id
            .checked_add(1)
            .ok_or_else(|| RtError::new(ErrorKind::Overflow, "task ID exhausted"))?;
        let pending = queue
            .pending
            .checked_add(1)
            .ok_or_else(|| RtError::new(ErrorKind::Overflow, "task count exhausted"))?;
        let handle = make_handle(VeloTask {
            pool: Arc::downgrade(&self.shared),
            id,
            receiver: Mutex::new(Some(rx)),
        })?;
        queue.next_id = next;
        queue.pending = pending;
        queue.ready.push_back(Job { id, run });
        drop(queue);
        self.shared.available.notify_one();
        Ok(handle)
    }

    /// While an async delay is pending, let this worker run queued jobs.
    /// An absolute deadline keeps notifications and nested work from
    /// restarting the timer. Bound recursion when many jobs await timers.
    pub(crate) fn delay(&self, duration: Duration) -> Outcome<()> {
        let deadline = Instant::now()
            .checked_add(duration)
            .ok_or_else(|| RtError::new(ErrorKind::Overflow, "task timer out of range"))?;
        if !self.shared.is_worker() || RUNNING.with_borrow(|frames| frames.len() >= 16) {
            thread::sleep(duration);
            return Ok(());
        }
        let mut queue = lock(&self.shared.queue);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            if let Some(job) = queue.ready.pop_front() {
                drop(queue);
                // This queued child has not started, so it cannot yet have a
                // dependency. Record the implicit edge for its nested joins.
                let _wait =
                    Wait::begin(Resource::Task(Arc::as_ptr(&self.shared) as usize, job.id))?;
                self.shared.run(job);
                queue = lock(&self.shared.queue);
            } else {
                queue = self
                    .shared
                    .available
                    .wait_timeout(queue, remaining)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
    }

    /// 等待池空闲，仍接受其他线程和当前任务提交的子任务。
    pub fn drain(&self) -> Outcome<()> {
        if self.shared.is_worker() {
            return Err(RtError::new(
                ErrorKind::Task,
                "a worker cannot drain its own pool",
            ));
        }
        let mut queue = lock(&self.shared.queue);
        while queue.pending != 0 {
            queue = self
                .shared
                .idle
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        Ok(())
    }

    /// 关闭提交入口，执行完已提交的任务并回收线程。并发关闭者等待同一次回收。
    pub fn shutdown(&self) -> Outcome<()> {
        if self.shared.is_worker() {
            return Err(RtError::new(
                ErrorKind::Task,
                "a worker cannot shut down its own pool",
            ));
        }
        self.shared.close();
        let mut handles = lock(&self.workers);
        let mut failed = false;
        for worker in handles.drain(..) {
            failed |= worker.join().is_err();
        }
        if failed {
            return Err(RtError::new(ErrorKind::Task, "worker exited unexpectedly"));
        }
        Ok(())
    }
}

impl Drop for VeloPool {
    fn drop(&mut self) {
        if self.shared.is_worker() {
            // 最后一个池句柄可能恰好属于某个任务。线程持有 Shared，清空队列后自行退出。
            self.shared.close();
        } else {
            let _ = self.shutdown();
        }
    }
}

/// 任务的单次结果。池完成关闭后，仍能读取已完成任务的结果。
pub struct VeloTask<T> {
    pool: Weak<Shared>,
    id: u64,
    receiver: Mutex<Option<Receiver<Outcome<T>>>>,
}

impl<T> VeloTask<T> {
    /// 等待一次并取得返回值。工作线程等待同池任务时优先直接执行尚未开始的目标任务。
    pub fn join(self) -> Outcome<T> {
        self.take_result()
    }

    fn take_result(&self) -> Outcome<T> {
        let _wait = Wait::begin(Resource::Task(self.pool.as_ptr() as usize, self.id))?;
        // 等待期间不能持锁。并发的第二个调用者立即得知结果已被消费。
        let rx = lock(&self.receiver)
            .take()
            .ok_or_else(|| RtError::new(ErrorKind::Task, "task result already consumed"))?;
        if let Some(shared) = self.pool.upgrade().filter(|s| s.is_worker()) {
            let child = {
                let mut queue = lock(&shared.queue);
                queue
                    .ready
                    .iter()
                    .position(|job| job.id == self.id)
                    .and_then(|pos| queue.ready.remove(pos))
            };
            if let Some(job) = child {
                shared.run(job);
            }
        }
        rx.recv().map_err(|_| {
            RtError::new(
                ErrorKind::Task,
                "task disconnected before producing a result",
            )
        })?
    }
}
