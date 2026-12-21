//! 生成代码的有符号 64 位值入口。输出指针仅在成功时写入。
use super::{Outcome, VeloChannel, VeloMutex, VeloPool, VeloTask};
use crate::{
    ErrorKind, RtError, ffi, get, invalid_pointer, memory::owned, record_error, status, take_error,
};
use std::ptr::null_mut;

/// 回调返回 0 并填充结果，或者设置线程错误后返回非零状态。
pub type VeloTaskFn = unsafe extern "C" fn(i64, *mut i64) -> i32;
/// 值指针只在回调期间有效，返回 0 时提交更改。
pub type VeloMutexFn = unsafe extern "C" fn(*mut i64, i64) -> i32;

fn check_output(out: *mut i64) -> Outcome<()> {
    if out.is_null() || !out.is_aligned() {
        return Err(invalid_pointer());
    }
    Ok(())
}

// 隔离回调前后的线程错误。失败不能误取调用者旧错误，成功也不会清掉旧错误。
fn invoke(call: impl FnOnce() -> i32) -> Outcome<()> {
    let saved = take_error();
    let code = call();
    let error = take_error();
    if let Some(saved) = saved {
        record_error(saved);
    }
    if code == 0 {
        Ok(())
    } else {
        Err(error.unwrap_or_else(|| {
            RtError::new(ErrorKind::Task, format!("callback returned status {code}"))
        }))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_pool_new(workers: usize) -> *mut VeloPool {
    ffi(|| owned(VeloPool::new(workers)?), null_mut())
}

/// # Safety
/// pool 为有效池。回调必须能在任意工作线程执行，直到执行完毕前不得卸载代码或释放捕获。
/// 回调不得展开或保留输出地址。失败返回空，不会执行回调。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_spawn(
    pool: *const VeloPool,
    callback: Option<VeloTaskFn>,
    payload: i64,
) -> *mut VeloTask<i64> {
    ffi(
        || {
            let pool = unsafe { get(pool)? };
            let callback = callback.ok_or_else(invalid_pointer)?;
            pool.submit(
                move || {
                    let mut out = 0;
                    invoke(|| unsafe { callback(payload, &mut out) })?;
                    Ok(out)
                },
                owned,
            )
        },
        null_mut(),
    )
}

/// # Safety
/// task 为有效任务句柄，out 为独占可写的一个 i64。结果只能读取一次，仍需释放句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_task_join(task: *const VeloTask<i64>, out: *mut i64) -> i32 {
    status(|| {
        check_output(out)?;
        let value = unsafe { get(task)? }.take_result()?;
        unsafe { out.write(value) };
        Ok(())
    })
}

/// # Safety
/// pool 必须在等待期间持有强引用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_pool_drain(pool: *const VeloPool) -> i32 {
    status(|| unsafe { get(pool)? }.drain())
}

/// # Safety
/// pool 必须在等待期间持有强引用。关闭不释放句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_pool_shutdown(pool: *const VeloPool) -> i32 {
    status(|| unsafe { get(pool)? }.shutdown())
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_channel_new(capacity: usize) -> *mut VeloChannel<i64> {
    ffi(|| owned(VeloChannel::new(capacity)), null_mut())
}

/// # Safety
/// channel 必须在发送期间持有强引用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_channel_send(channel: *const VeloChannel<i64>, value: i64) -> i32 {
    status(|| unsafe { get(channel)? }.send(value))
}

/// 0 表示读到值，1 表示已关闭且无剩余消息。
/// # Safety
/// channel 在接收期间有效，out 为独占可写的一个 i64。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_channel_recv(channel: *const VeloChannel<i64>, out: *mut i64) -> i32 {
    let mut closed = false;
    let code = status(|| {
        check_output(out)?;
        match unsafe { get(channel)? }.recv() {
            Some(value) => unsafe { out.write(value) },
            None => closed = true,
        }
        Ok(())
    });
    if closed { 1 } else { code }
}

/// # Safety
/// channel 必须是有效通道句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_channel_close(channel: *const VeloChannel<i64>) -> i32 {
    status(|| {
        unsafe { get(channel)? }.close();
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_mutex_new(initial: i64) -> *mut VeloMutex<i64> {
    ffi(|| owned(VeloMutex::new(initial)), null_mut())
}

/// # Safety
/// mutex 为有效互斥量，out 为独占可写的一个 i64。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_mutex_load(mutex: *const VeloMutex<i64>, out: *mut i64) -> i32 {
    status(|| {
        check_output(out)?;
        let value = unsafe { get(mutex)? }.with(|v| *v)?;
        unsafe { out.write(value) };
        Ok(())
    })
}

/// # Safety
/// mutex 为有效互斥量，回调不得展开或保留收到的指针。只有成功时才提交值的更新。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_mutex_with(
    mutex: *const VeloMutex<i64>,
    callback: Option<VeloMutexFn>,
    payload: i64,
) -> i32 {
    status(|| {
        let callback = callback.ok_or_else(invalid_pointer)?;
        unsafe { get(mutex)? }.with(|value| {
            let mut updated = *value;
            invoke(|| unsafe { callback(&mut updated, payload) })?;
            *value = updated;
            Ok(())
        })?
    })
}
