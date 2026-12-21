use super::{ErrorKind, HELD, Outcome, Resource, RtError, Wait, lock};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, PoisonError, TryLockError};

struct Messages<T> {
    items: VecDeque<T>,
    closed: bool,
}

/// 使用 Arc 共享的多生产者、多消费者 FIFO。容量为 0 表示无界。
/// 使用者应在生产完成后显式调用 close，让阻塞的接收者正常结束。
pub struct VeloChannel<T> {
    capacity: usize,
    messages: Mutex<Messages<T>>,
    data: Condvar,
    room: Condvar,
}

impl<T> VeloChannel<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            messages: Mutex::new(Messages {
                items: VecDeque::new(),
                closed: false,
            }),
            data: Condvar::new(),
            room: Condvar::new(),
        }
    }

    /// 队列已满时等待空间。关闭或分配失败时丢弃未发送的值并返回错误。
    pub fn send(&self, item: T) -> Outcome<()> {
        let mut messages = lock(&self.messages);
        while !messages.closed && self.capacity != 0 && messages.items.len() == self.capacity {
            messages = self
                .room
                .wait(messages)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if messages.closed {
            return Err(RtError::new(
                ErrorKind::Closed,
                "cannot send to closed channel",
            ));
        }
        messages
            .items
            .try_reserve(1)
            .map_err(|_| RtError::new(ErrorKind::Allocation, "cannot grow channel queue"))?;
        messages.items.push_back(item);
        drop(messages);
        self.data.notify_one();
        Ok(())
    }

    /// 阻塞到有消息，或通道已关闭且缓冲区读尽。只有后一种情况返回 None。
    pub fn recv(&self) -> Option<T> {
        let mut messages = lock(&self.messages);
        while !messages.closed && messages.items.is_empty() {
            messages = self
                .data
                .wait(messages)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let item = messages.items.pop_front();
        drop(messages);
        if self.capacity != 0 && item.is_some() {
            self.room.notify_one();
        }
        item
    }

    /// 允许重复关闭。关闭后拒绝新消息，保留已经入队的消息供接收者读取。
    pub fn close(&self) {
        lock(&self.messages).closed = true;
        self.data.notify_all();
        self.room.notify_all();
    }
}

struct ScopedLock;

impl Drop for ScopedLock {
    fn drop(&mut self) {
        HELD.with(|held| held.borrow_mut().pop());
    }
}

/// 回调作用域内独占访问受保护值，锁守卫不会跨越调用或线程边界。
pub struct VeloMutex<T>(Mutex<T>);

impl<T> VeloMutex<T> {
    pub fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    /// 同线程重入及跨线程循环加锁会返回错误。Rust 回调中发生 panic 后，该锁标为已毒化。
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Outcome<R> {
        let address = std::ptr::from_ref(self) as usize;
        let mut guard = match self.0.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::Poisoned(e)) => Err(e),
            Err(TryLockError::WouldBlock) => {
                let _wait = Wait::begin(Resource::Mutex(address))?;
                self.0.lock()
            }
        }
        .map_err(|_| RtError::new(ErrorKind::Poisoned, "mutex poisoned"))?;
        HELD.with(|held| held.borrow_mut().push(address));
        let _held = ScopedLock;
        Ok(f(&mut guard))
    }
}
