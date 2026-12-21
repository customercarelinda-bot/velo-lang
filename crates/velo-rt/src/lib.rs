//! Velo 的原生运行时。Rust 调用方使用安全 API，生成代码使用同一实现的 C ABI。
//! 句柄由 ARC 管理。裸指针的有效期、所有权和同步约束见 RUNTIME.md。
#![deny(unsafe_op_in_unsafe_fn)]

mod collections;
mod debugger;
mod error;
mod io;
mod profile;
pub mod profiler;
pub use profile::velo_profile_write;
mod scheduler;
mod stdlib;
mod symbols;
pub use stdlib::{set_program_args, standard_arity};
#[cfg(not(target_arch = "wasm32"))]
pub use stdlib::game_hot;
mod word;
pub use symbols::runtime_symbols;
pub use word::*;

// Only original, live Words handles can use this prefix. Compact ELF and
// WebAssembly have their own sysroots and layouts.
pub const WORDS_BASE: i32 = (std::mem::offset_of!(Words, data) + size_of::<usize>()) as i32;
pub const WORDS_LEN: i32 = WORDS_BASE + size_of::<usize>() as i32;
pub mod memory;
pub use collections::*;
pub use error::*;
pub use io::*;
pub use memory::*;
pub use scheduler::*;

use std::panic::{AssertUnwindSafe, catch_unwind};

/// ABI 只允许通过返回值和线程局部错误传播失败，禁止 Rust 展开穿过生成代码。
fn protect<R>(f: impl FnOnce() -> Result<R, RtError>) -> Result<R, RtError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("runtime panic");
        Err(RtError::new(ErrorKind::Panic, message))
    })
}

pub(crate) fn ffi<R>(f: impl FnOnce() -> Result<R, RtError>, fallback: R) -> R {
    match protect(f) {
        Ok(result) => result,
        Err(err) => {
            record_error(err);
            fallback
        }
    }
}

pub(crate) fn status(f: impl FnOnce() -> Result<(), RtError>) -> i32 {
    match protect(f) {
        Ok(()) => 0,
        Err(err) => {
            let code = err.code();
            record_error(err);
            code
        }
    }
}

fn invalid_pointer() -> RtError {
    RtError::new(ErrorKind::Invalid, "null or misaligned pointer")
}

/// # Safety
/// 非空指针必须指向已初始化、可共享读取且在 'a 内存活的 T。
pub(crate) unsafe fn get<'a, T>(p: *const T) -> Result<&'a T, RtError> {
    if !p.is_aligned() {
        return Err(invalid_pointer());
    }
    unsafe { p.as_ref() }.ok_or_else(invalid_pointer)
}

/// # Safety
/// 非空指针必须指向在 'a 内独占有效、已初始化的 T。
pub(crate) unsafe fn get_mut<'a, T>(p: *mut T) -> Result<&'a mut T, RtError> {
    if !p.is_aligned() {
        return Err(invalid_pointer());
    }
    unsafe { p.as_mut() }.ok_or_else(invalid_pointer)
}

/// # Safety
/// 非空区域必须来自同一分配，在 'a 内可读且没有并发写入。
pub(crate) unsafe fn bytes<'a>(p: *const u8, len: usize) -> Result<&'a [u8], RtError> {
    if len == 0 {
        return Ok(&[]);
    }
    if p.is_null() || len > isize::MAX as usize {
        return Err(invalid_pointer());
    }
    Ok(unsafe { std::slice::from_raw_parts(p, len) })
}

// The serial libtest harness runs tests lexicographically. Do not flush the
// process registry while other independent tests may still own live handles.
#[test]
fn zz_audit_after_serial_core_suite() {
    if std::env::var("RUST_TEST_THREADS").as_deref() == Ok("1") {
        assert_eq!(velo_audit_finish(), 0);
    }
}
