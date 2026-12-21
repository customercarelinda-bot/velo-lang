//! 缓冲输入输出、文件和时钟。底层 ABI 只借用外部传入的字节范围。
mod abi;
mod buffer;

#[cfg(test)]
mod tests;

pub use abi::*;
pub(crate) use buffer::append_integer;
pub use buffer::{VeloScanner, VeloWriter};

use crate::{ErrorKind, RtError};
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 供 CLI 和直接输出的 JIT 调用使用。交互输出要求在函数返回前刷出数据。
pub fn write_stdout(bytes: &[u8]) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(bytes)?;
    stdout.flush()
}

fn utf8_error(error: std::str::Utf8Error) -> RtError {
    RtError::new(
        ErrorKind::Utf8,
        format!("invalid UTF-8 at byte {}", error.valid_up_to()),
    )
}

fn text(bytes: &[u8]) -> Result<&str, RtError> {
    std::str::from_utf8(bytes).map_err(utf8_error)
}

fn into_text(bytes: Vec<u8>) -> Result<String, RtError> {
    String::from_utf8(bytes).map_err(|e| utf8_error(e.utf8_error()))
}

/// 文件二进制内容的所有者。底层代码通过不透明句柄访问只读内存。
#[derive(Debug, PartialEq, Eq)]
pub struct VeloBytes(Vec<u8>);

impl VeloBytes {
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.0
    }
}

pub fn read_file(path: impl AsRef<Path>) -> Result<VeloBytes, RtError> {
    Ok(VeloBytes(velo_game::vpak::read(path)?))
}

pub fn read_text(path: impl AsRef<Path>) -> Result<String, RtError> {
    into_text(velo_game::vpak::read(path)?)
}

pub fn write_file(path: impl AsRef<Path>, data: &[u8]) -> Result<(), RtError> {
    Ok(fs::write(path, data)?)
}

pub fn write_text(path: impl AsRef<Path>, data: &str) -> Result<(), RtError> {
    write_file(path, data.as_bytes())
}

fn nanos(duration: Duration) -> Result<u64, RtError> {
    // 保留 u64::MAX 作为 ABI 失败标记，避免时间戳静默回绕。
    if duration.as_nanos() >= u64::MAX as u128 {
        return Err(RtError::new(
            ErrorKind::Overflow,
            "time exceeds the nanosecond counter range",
        ));
    }
    Ok(duration.as_nanos() as u64)
}

/// UTC 墙钟，系统校时可能使结果倒退。测量耗时使用 timer_now_ns。
pub fn clock_unix_ns() -> Result<u64, RtError> {
    nanos(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| RtError::new(ErrorKind::Invalid, "system clock precedes Unix epoch"))?,
    )
}

/// 从本运行时第一次取样开始的单调纳秒计数。
pub fn timer_now_ns() -> Result<u64, RtError> {
    static START: OnceLock<Instant> = OnceLock::new();
    nanos(START.get_or_init(Instant::now).elapsed())
}

pub fn timer_elapsed_ms(start_ns: u64) -> Result<u64, RtError> {
    let delta = timer_now_ns()?
        .checked_sub(start_ns)
        .ok_or_else(|| RtError::new(ErrorKind::Invalid, "timer start lies in the future"))?;
    Ok(delta / 1_000_000)
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_clock_unix_ns() -> u64 {
    crate::ffi(clock_unix_ns, u64::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_timer_now_ns() -> u64 {
    crate::ffi(timer_now_ns, u64::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_timer_elapsed_ms(start_ns: u64) -> u64 {
    crate::ffi(|| timer_elapsed_ms(start_ns), u64::MAX)
}
