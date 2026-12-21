# 任务调度与同步

## Rust 接口

`VeloPool::new(workers)` 创建固定大小的线程池。池的所有者可以用 `Arc<VeloPool>` 在多个线程间共享它。提交的闭包和结果均须满足 `Send + 'static`。池执行一次性闭包，闭包返回 `Result<T, RtError>`。任务按提交顺序进入同一个队列，完成顺序由各工作线程决定。

```rust
use velo_rt::{RtError, VeloPool};

fn example() -> Result<i64, RtError> {
    let pool = VeloPool::new(2)?;
    let a = pool.spawn(|| Ok(6_i64 * 7))?;
    let b = pool.spawn(|| Ok(10_i64))?;
    let result = a.join()? + b.join()?;
    pool.shutdown()?;
    Ok(result)
}
```

- `VeloTask<T>::join(self)` 消费任务并返回结果。任务已提交后，丢弃句柄也会继续执行。若无需结果，可在入口返回前用 `pool.drain()?` 等待队列和正在执行的任务全部结束。
- `drain` 等待一次空闲状态，允许任务继续提交子任务。`shutdown` 立即关闭提交入口，执行已经接受的任务并回收线程，可以重复调用。任务结果可在关闭后读取。释放最后一个池句柄也会触发关闭。若最后一个所有者正在该池中运行，工作线程将完成队列中的任务后自行退出。
- 在同一池内等待尚未开始的任务时，当前线程可以直接执行所需的任务。因此单线程池也支持嵌套提交和等待。调度器在等待任务结果前检查跨工作线程和线程池的任务依赖。导致循环等待的 `join`，以及工作线程对自身池调用 `drain` 或 `shutdown`，都会返回 `ErrorKind::Task`。
- `VeloChannel<T>::new(capacity)` 创建多生产者、多消费者 FIFO。容量为零时队列按需增长。容量为正时，满队列上的 `send(value)` 等待空间，空队列上的 `recv()` 等待消息。生产者完成后须显式调用 `close()`，它会唤醒全部等待者。后续发送会丢弃未发送的值并返回 `ErrorKind::Closed`，接收者读完余下消息后得到 `None`。
- `VeloMutex<T>::new(value)` 提供 `with(|value: &mut T| ...)` 作用域内的独占访问。Rust 回调若发生 panic，锁会毒化，后续访问报告 `ErrorKind::Poisoned`。同线程重复获取同一把锁或多线程嵌套获取互斥量形成环时，返回 `ErrorKind::Invalid`。调度器合并检查锁与任务依赖。若持锁等待的任务也需要该锁，形成环的 `join` 返回 `ErrorKind::Task`，或形成环的加锁操作返回 `ErrorKind::Invalid`。通道和外部资源不参与检测。
- 通道等待和互斥量获取会占用工作线程。调度时须为另一端保留运行机会，避免所有线程同时等待尚未启动的任务。在关闭线程池前先解除阻塞，例如关闭不再接收新消息的通道。

## 生成代码 ABI

下面所有函数都使用平台 C 调用约定。`Pool`、`Task`、`Channel`、`Mutex` 都是指针宽度的不透明句柄。构造和提交成功时返回一个强引用，失败时返回空指针。跨线程共享时每个独立所有者先调用 `velo_arc_retain`，结束后调用 `velo_arc_release`。调用期间须保持相应强引用存活。`join`、`close` 和 `shutdown` 都不释放句柄。

| 符号及参数 | 返回值 | 约定 |
| --- | --- | --- |
| `velo_pool_new(workers: usize)` | `Pool` | 工作线程数必须大于 0。 |
| `velo_spawn(pool: Pool, callback: TaskFn, payload: i64)` | `Task` | 成功后回调恰好执行一次。提交失败时不会调用回调。 |
| `velo_task_join(task: Task, out: *mut i64)` | `i32` | 等待并取走结果。重复等待返回错误。 |
| `velo_pool_drain(pool: Pool)` | `i32` | 等到池空闲。 |
| `velo_pool_shutdown(pool: Pool)` | `i32` | 关闭提交入口并等待工作线程退出。 |
| `velo_channel_new(capacity: usize)` | `Channel` | 元素为 `i64`。容量 0 表示无界。 |
| `velo_channel_send(channel: Channel, value: i64)` | `i32` | 队列满时阻塞，关闭时返回错误。 |
| `velo_channel_recv(channel: Channel, out: *mut i64)` | `i32` | 读到消息返回 0，已关闭且读尽返回 1。 |
| `velo_channel_close(channel: Channel)` | `i32` | 允许重复关闭。 |
| `velo_mutex_new(initial: i64)` | `Mutex` | 设置受保护的初值。 |
| `velo_mutex_load(mutex: Mutex, out: *mut i64)` | `i32` | 在锁内读取一次。 |
| `velo_mutex_with(mutex: Mutex, callback: MutexFn, payload: i64)` | `i32` | 在锁内调用回调，成功后才提交更改。 |

状态码 0 表示成功，负数表示失败。`out` 指向一块正确对齐、独占可写的 `i64` 存储，只有状态码为 0 时才会写入。输出地址为空或对齐错误时不会消费任务或通道消息。

`TaskFn` 的签名为 `extern "C" fn(payload: i64, out: *mut i64) -> i32`。回调必须能在任意工作线程运行，成功时填写输出值。`MutexFn` 的签名为 `extern "C" fn(value: *mut i64, payload: i64) -> i32`，传入的临时值初始为锁内当前值。两个回调的指针都只能在本次调用中使用。运行时按值传递整数，不接管其中编码的外部资源。JIT 代码及回调依赖的资源须保持有效直至任务结束。

回调必须正常返回，禁止跨 ABI 展开。失败时可调用 `velo_error_set` 并返回它的负状态码。任务将提交位置的 Velo 调用栈作为前缀，工作线程的错误和栈在 `join` 失败时转移到等待线程。回调返回非零值却未设置线程错误时，运行时报告 `ErrorKind::Task`。同一工作线程执行下一任务或恢复外层任务时会还原原有诊断上下文。
