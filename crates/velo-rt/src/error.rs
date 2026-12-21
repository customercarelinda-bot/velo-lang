//! 可恢复的错误与不可恢复的 Velo panic。记录语言级调用点，不依赖原生展开信息。
use crate::{bytes, ffi, status};
#[cfg(not(target_arch = "wasm32"))]
mod reporter;
#[cfg(not(target_arch = "wasm32"))]
pub use reporter::velo_game_reporter_init;
use std::{
    cell::RefCell,
    fmt,
    io::{self, Write},
    marker::PhantomData,
    rc::Rc,
};

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Invalid = -1,
    Bounds = -2,
    Allocation = -3,
    Utf8 = -4,
    Io = -5,
    Overflow = -6,
    Closed = -7,
    Poisoned = -8,
    Task = -9,
    Panic = -10,
}
impl ErrorKind {
    pub const fn code(self) -> i32 {
        self as i32
    }
    fn decode(code: i32) -> Result<Self, RtError> {
        use ErrorKind::*;
        [
            Invalid, Bounds, Allocation, Utf8, Io, Overflow, Closed, Poisoned, Task, Panic,
        ]
        .into_iter()
        .find(|k| k.code() == code)
        .ok_or_else(|| RtError::new(Invalid, "unknown Velo error code"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub function: String,
    pub file: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtError {
    pub kind: ErrorKind,
    pub message: String,
    pub os_code: Option<i32>,
    /// 最外层调用在前。打印时从发生错误的帧开始。
    pub frames: Vec<Frame>,
}

impl RtError {
    #[cold]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            os_code: None,
            frames: frames(),
        }
    }
    pub fn code(&self) -> i32 {
        self.kind.code()
    }
}
impl From<io::Error> for RtError {
    fn from(e: io::Error) -> Self {
        Self {
            os_code: e.raw_os_error(),
            ..Self::new(ErrorKind::Io, e.to_string())
        }
    }
}
impl fmt::Display for RtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Velo {:?} ({}): {}",
            self.kind,
            self.code(),
            self.message
        )?;
        for frame in self.frames.iter().rev() {
            write!(
                f,
                "\n    at {} ({}:{}:{})",
                frame.function, frame.file, frame.line, frame.column
            )?;
        }
        Ok(())
    }
}
impl std::error::Error for RtError {}

#[derive(Default)]
struct Context {
    frames: Vec<Frame>,
    /// 同一线程内的原生递归和短函数调用可复用已弹出帧的字符串缓冲区。
    spare: Vec<Frame>,
    /// 父任务带来的帧只用于诊断，不允许工作线程弹出。
    inherited: usize,
    error: Option<RtError>,
}
thread_local! {
    static CONTEXT:RefCell<Context>=const { RefCell::new(Context{frames:Vec::new(),spare:Vec::new(),inherited:0,error:None}) };
}
fn frames() -> Vec<Frame> {
    CONTEXT.with_borrow(|c| c.frames.clone())
}
pub fn record_error(error: RtError) {
    CONTEXT.with_borrow_mut(|c| c.error = Some(error));
}
pub fn take_error() -> Option<RtError> {
    CONTEXT.with_borrow_mut(|c| c.error.take())
}

struct Restore(Context);
impl Drop for Restore {
    fn drop(&mut self) {
        CONTEXT.replace(std::mem::take(&mut self.0));
    }
}
/// 任务在提交者的调用栈下启动，即使工作线程嵌套执行另一个任务也会恢复原上下文。
pub(crate) fn task_context<F, T>(f: F) -> impl FnOnce() -> Result<T, RtError> + Send + 'static
where
    F: FnOnce() -> Result<T, RtError> + Send + 'static,
    T: Send + 'static,
{
    let frames = frames();
    move || {
        let inherited = frames.len();
        let _restore = Restore(CONTEXT.replace(Context {
            frames,
            inherited,
            ..Context::default()
        }));
        f()
    }
}

/// 作用域退出时自动回退到进入前的栈深，守卫不能跨线程移动。
#[must_use]
pub struct FrameGuard {
    depth: usize,
    _local: PhantomData<Rc<()>>,
}
impl Drop for FrameGuard {
    fn drop(&mut self) {
        CONTEXT.with_borrow_mut(|c| c.frames.truncate(self.depth));
    }
}
fn push(frame: Frame) -> usize {
    CONTEXT.with_borrow_mut(|c| {
        let depth = c.frames.len();
        c.frames.push(frame);
        depth
    })
}
pub fn enter_frame(
    function: impl Into<String>,
    file: impl Into<String>,
    line: u32,
    column: u32,
) -> FrameGuard {
    let depth = push(Frame {
        function: function.into(),
        file: file.into(),
        line,
        column,
    });
    FrameGuard {
        depth,
        _local: PhantomData,
    }
}

unsafe fn text(ptr: *const u8, len: usize) -> Result<String, RtError> {
    std::str::from_utf8(unsafe { bytes(ptr, len)? })
        .map(str::to_owned)
        .map_err(|e| RtError::new(ErrorKind::Utf8, e.to_string()))
}

/// # Safety
/// 函数名、文件名分别为调用期间有效的 UTF-8 字节区间。成功后必须配对 pop。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_frame_push(
    function: *const u8,
    function_len: usize,
    file: *const u8,
    file_len: usize,
    line: u32,
    column: u32,
) -> i32 {
    status(|| {
        // 先验证再借用 TLS，错误构造本身需要读取当前调用栈。
        let utf8 = |e: std::str::Utf8Error| RtError::new(ErrorKind::Utf8, e.to_string());
        let function =
            std::str::from_utf8(unsafe { bytes(function, function_len)? }).map_err(utf8)?;
        let file = std::str::from_utf8(unsafe { bytes(file, file_len)? }).map_err(utf8)?;
        CONTEXT.with_borrow_mut(|c| {
            let frame = if let Some(mut frame) = c.spare.pop() {
                function.clone_into(&mut frame.function);
                file.clone_into(&mut frame.file);
                frame.line = line;
                frame.column = column;
                frame
            } else {
                Frame {
                    function: function.into(),
                    file: file.into(),
                    line,
                    column,
                }
            };
            c.frames.push(frame);
        });
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_frame_location(line: u32, column: u32) -> i32 {
    status(|| {
        let ok = CONTEXT.with_borrow_mut(|c| {
            if c.frames.len() <= c.inherited {
                return false;
            }
            let frame = c.frames.last_mut().expect("nonempty stack");
            frame.line = line;
            frame.column = column;
            true
        });
        if ok {
            Ok(())
        } else {
            Err(RtError::new(ErrorKind::Invalid, "missing Velo frame"))
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_frame_pop() -> i32 {
    status(|| {
        let ok = CONTEXT.with_borrow_mut(|c| {
            if c.frames.len() <= c.inherited {
                return false;
            }
            let frame = c.frames.pop().expect("nonempty stack");
            // 每线程至多缓存 64 个常规帧，避免长期保留超长路径和深递归的峰值。
            if c.spare.len() < 64 && frame.function.capacity() + frame.file.capacity() <= 4096 {
                c.spare.push(frame);
            }
            true
        });
        if ok {
            Ok(())
        } else {
            Err(RtError::new(
                ErrorKind::Invalid,
                "Velo frame stack underflow",
            ))
        }
    })
}

/// # Safety
/// message 指向 len 个可读字节，空串允许空指针。返回可向调用者传播的负错误码。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_error_set(code: i32, message: *const u8, len: usize) -> i32 {
    status(|| {
        Err(RtError::new(ErrorKind::decode(code)?, unsafe {
            text(message, len)?
        }))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_error_code() -> i32 {
    CONTEXT.with_borrow(|c| c.error.as_ref().map_or(0, RtError::code))
}

/// Host startup uses this versioned spelling to make the direct Words
/// layout a link-time contract, without adding a check to every access.
#[unsafe(no_mangle)]
pub extern "C" fn velo_error_code_words_abi_v4() -> i32 {
    velo_error_code()
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_error_clear() {
    drop(take_error());
}

unsafe fn copy_error(dest: *mut u8, capacity: usize, trace: bool) -> usize {
    ffi(
        || {
            let value = CONTEXT
                .with_borrow(|c| {
                    c.error.as_ref().map(|err| {
                        if trace {
                            err.to_string()
                        } else {
                            err.message.clone()
                        }
                    })
                })
                .unwrap_or_default();
            if value.len() <= capacity && !value.is_empty() {
                if dest.is_null() {
                    return Err(crate::invalid_pointer());
                }
                // SAFETY: 调用方保证目标可写，value 是本次调用独占的副本。
                unsafe { dest.copy_from_nonoverlapping(value.as_ptr(), value.len()) };
            }
            Ok(value.len())
        },
        usize::MAX,
    )
}

/// # Safety
/// dest 可写 capacity 字节。容量不足不写入，始终返回所需字节数。无 NUL 结尾。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_error_message(dest: *mut u8, capacity: usize) -> usize {
    unsafe { copy_error(dest, capacity, false) }
}

/// # Safety
/// 同 velo_error_message，包含错误发生时捕获的源码调用栈。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_error_trace(dest: *mut u8, capacity: usize) -> usize {
    unsafe { copy_error(dest, capacity, true) }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_error_print() -> i32 {
    status(|| {
        let error = CONTEXT.with_borrow(|c| c.error.clone());
        if let Some(err) = error {
            #[cfg(not(target_arch = "wasm32"))]
            reporter::report(&err);
            writeln!(io::stderr().lock(), "{err}")?;
        }
        Ok(())
    })
}

/// 不可恢复的语言陷阱。输出到标准错误并以 101 退出，绝不跨 C 栈展开。
/// # Safety
/// message 指向 len 个可读字节，空串允许空指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_panic(message: *const u8, len: usize) -> ! {
    let message = unsafe { text(message, len) }.unwrap_or_else(|_| "invalid panic message".into());
    let error = RtError::new(ErrorKind::Panic, message);
    #[cfg(not(target_arch = "wasm32"))]
    reporter::report(&error);
    let _ = writeln!(io::stderr().lock(), "{error}");
    crate::velo_audit_finish();
    std::process::exit(101);
}

#[cfg(test)]
mod tests;
