//! 生成代码使用的缓冲流与文件句柄。
use super::{
    VeloBytes, VeloScanner, VeloWriter, read_file, read_text, text, write_file, write_stdout,
    write_text,
};
use crate::{RtError, VeloStr, bytes, ffi, get, get_mut, memory::owned, status};
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::MaybeUninit;
use std::ptr;

// 动态分派仅发生在填充或刷出缓冲区时。
pub type ScannerHandle = VeloScanner<Box<dyn Read + Send>>;
pub type WriterHandle = VeloWriter<Box<dyn Write + Send>>;

/// Cranelift 的直接字节输出入口。签名不含返回值，失败写入线程局部错误。
///
/// # Safety
/// 非空 data 区域在调用期间必须可读且不发生写入。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_write(data: *const u8, len: usize) {
    status(|| Ok(write_stdout(unsafe { bytes(data, len)? })?));
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_scanner_stdin() -> *mut ScannerHandle {
    ffi(
        || owned(ScannerHandle::new(Box::new(io::stdin()))),
        ptr::null_mut(),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_writer_stdout() -> *mut WriterHandle {
    ffi(
        || owned(WriterHandle::new(Box::new(io::stdout()))),
        ptr::null_mut(),
    )
}

/// 打开文件，返回流式输入句柄。
///
/// # Safety
/// path 必须在调用期间提供 path_len 个有效的只读字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_scanner_file(path: *const u8, path_len: usize) -> *mut ScannerHandle {
    ffi(
        || {
            let path = text(unsafe { bytes(path, path_len)? })?;
            owned(ScannerHandle::new(Box::new(velo_game::vpak::open(path)?)))
        },
        ptr::null_mut(),
    )
}

/// 创建文件或清空已有文件，返回流式输出句柄。
///
/// # Safety
/// path 必须在调用期间提供 path_len 个有效的只读字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_writer_file(path: *const u8, path_len: usize) -> *mut WriterHandle {
    ffi(
        || {
            let path = text(unsafe { bytes(path, path_len)? })?;
            owned(WriterHandle::new(Box::new(File::create(path)?)))
        },
        ptr::null_mut(),
    )
}

/// # Safety
/// reader 和 out 必须可独占访问且互不重叠。out 可指向未初始化槽。
unsafe fn scan<T>(
    reader: *mut ScannerHandle,
    out: *mut T,
    read: impl FnOnce(&mut ScannerHandle) -> Result<Option<T>, RtError>,
) -> i32 {
    let mut eof = false;
    let code = status(|| {
        let reader = unsafe { get_mut(reader)? };
        let out = unsafe { get_mut(out.cast::<MaybeUninit<T>>())? };
        if let Some(value) = read(reader)? {
            out.write(value);
        } else {
            eof = true;
        }
        Ok(())
    });
    if code == 0 { i32::from(eof) } else { code }
}

macro_rules! scan_abi {
    ($name:ident, $ty:ty, $read:expr) => {
        /// 成功返回 0 并写入 out，输入耗尽返回 1，失败返回负错误码。
        ///
        /// # Safety
        /// reader 指向独占的输入句柄。out 是对齐且可写的独立槽，允许尚未初始化。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(reader: *mut ScannerHandle, out: *mut $ty) -> i32 {
            unsafe { scan(reader, out, $read) }
        }
    };
}

scan_abi!(velo_scanner_i64, i64, VeloScanner::read_i64);
scan_abi!(velo_scanner_u64, u64, VeloScanner::read_u64);
scan_abi!(velo_scanner_f64, f64, VeloScanner::read_f64);
scan_abi!(velo_scanner_token, *mut VeloStr, |reader| {
    reader
        .read_token()?
        .map(|s| owned(VeloStr::from(s)))
        .transpose()
});
scan_abi!(velo_scanner_line, *mut VeloStr, |reader| {
    reader
        .read_line()?
        .map(|s| owned(VeloStr::from(s)))
        .transpose()
});

macro_rules! writer_abi {
    ($name:ident, $method:ident $(, $value:ident: $ty:ty)?) => {
        /// # Safety
        /// writer 必须指向可独占访问的有效输出句柄。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(writer: *mut WriterHandle $(, $value: $ty)?) -> i32 {
            status(|| Ok(unsafe { get_mut(writer)? }.$method($($value)?)?))
        }
    };
}

writer_abi!(velo_writer_i64, write_i64, value: i64);
writer_abi!(velo_writer_u64, write_u64, value: u64);
writer_abi!(velo_writer_f64, write_f64, value: f64);
writer_abi!(velo_writer_flush, flush);

/// # Safety
/// writer 必须可独占访问。data 区域在调用期间只读，不能与 writer 重叠。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_writer_bytes(
    writer: *mut WriterHandle,
    data: *const u8,
    len: usize,
) -> i32 {
    status(|| {
        let data = unsafe { bytes(data, len)? };
        Ok(unsafe { get_mut(writer)? }.write_bytes(data)?)
    })
}

/// # Safety
/// path 必须在调用期间提供 path_len 个有效的只读字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_file_read(path: *const u8, path_len: usize) -> *mut VeloBytes {
    ffi(
        || owned(read_file(text(unsafe { bytes(path, path_len)? })?)?),
        ptr::null_mut(),
    )
}

/// # Safety
/// path 和 data 区域各自在调用期间只读，长度单位为字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_file_write(
    path: *const u8,
    path_len: usize,
    data: *const u8,
    len: usize,
) -> i32 {
    status(|| {
        let path = text(unsafe { bytes(path, path_len)? })?;
        write_file(path, unsafe { bytes(data, len)? })
    })
}

/// # Safety
/// path 必须在调用期间提供 path_len 个有效的只读字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_file_read_text(path: *const u8, path_len: usize) -> *mut VeloStr {
    ffi(
        || {
            let path = text(unsafe { bytes(path, path_len)? })?;
            owned(VeloStr::from(read_text(path)?))
        },
        ptr::null_mut(),
    )
}

/// # Safety
/// path 字节范围和 value 指向的字符串在调用期间必须存活且只读。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_file_write_text(
    path: *const u8,
    path_len: usize,
    value: *const VeloStr,
) -> i32 {
    status(|| {
        let path = text(unsafe { bytes(path, path_len)? })?;
        write_text(path, unsafe { get(value)? }.as_str())
    })
}

/// # Safety
/// handle 在返回指针的整个使用期间必须保持存活。返回地址只读，不能单独释放。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_bytes_data(handle: *const VeloBytes) -> *const u8 {
    ffi(
        || Ok(unsafe { get(handle)? }.as_slice().as_ptr()),
        ptr::null(),
    )
}

/// # Safety
/// handle 在调用期间指向存活的二进制数据句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_bytes_len(handle: *const VeloBytes) -> usize {
    ffi(|| Ok(unsafe { get(handle)? }.as_slice().len()), usize::MAX)
}
