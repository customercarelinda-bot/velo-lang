//! 代码生成边界。具体实例通过不透明 ARC 句柄传递，绝不跨边界传递 Rust 切片或枚举。
use super::{ErrorKind, RtError, VeloHeap, VeloMap, VeloStr, VeloVec, bounds};
use crate::{bytes, ffi, get, get_mut, memory::owned, status};
use std::ptr::{NonNull, null, null_mut};

/// 只读的借用视图。数据由原向量持有。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct VeloSlice {
    pub data: *const i64,
    pub len: usize,
}

fn output<T>(out: *mut T) -> Result<NonNull<T>, RtError> {
    NonNull::new(out)
        .filter(|ptr| ptr.as_ptr().is_aligned())
        .ok_or_else(|| RtError::new(ErrorKind::Invalid, "输出指针为空或未对齐"))
}

/// # Safety
/// 非空且对齐的 out 必须指向可独占写入的 T 存储区，不要求初始化。
unsafe fn optional<T: Copy>(
    out: *mut T,
    operation: impl FnOnce() -> Result<Option<T>, RtError>,
) -> i32 {
    let mut absent = false;
    let code = status(|| {
        let out = output(out)?;
        if let Some(value) = operation()? {
            // SAFETY: 调用者提供有效空间，指针已检查，无须读取旧内容。
            unsafe { out.write(value) };
        } else {
            absent = true;
        }
        Ok(())
    });
    if code == 0 && absent { 1 } else { code }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_vec_new(capacity: usize) -> *mut VeloVec<i64> {
    ffi(|| owned(VeloVec::try_with_capacity(capacity)?), null_mut())
}

/// # Safety
/// v 为有效的只读向量句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_vec_len(v: *const VeloVec<i64>) -> usize {
    ffi(|| Ok(unsafe { get(v)? }.len()), usize::MAX)
}

/// # Safety
/// v 为有效的只读向量句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_vec_capacity(v: *const VeloVec<i64>) -> usize {
    ffi(|| Ok(unsafe { get(v)? }.capacity()), usize::MAX)
}

/// # Safety
/// v 为独占的向量句柄，没有未结束的切片借用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_vec_push(v: *mut VeloVec<i64>, value: i64) -> i32 {
    status(|| unsafe { get_mut(v)? }.try_push(value))
}

/// # Safety
/// v 为独占的向量句柄，out 指向独立可写的 i64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_vec_pop(v: *mut VeloVec<i64>, out: *mut i64) -> i32 {
    unsafe { optional(out, || Ok(get_mut(v)?.pop())) }
}

/// # Safety
/// v 为有效只读向量句柄，out 指向独立可写的 i64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_vec_get(v: *const VeloVec<i64>, index: usize, out: *mut i64) -> i32 {
    status(|| {
        let out = output(out)?;
        let value = unsafe { get(v)? }.get(index).copied().ok_or_else(bounds)?;
        unsafe { out.write(value) };
        Ok(())
    })
}

/// # Safety
/// v 为独占的向量句柄，没有未结束的切片借用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_vec_set(v: *mut VeloVec<i64>, index: usize, value: i64) -> i32 {
    status(|| {
        *unsafe { get_mut(v)? }.get_mut(index).ok_or_else(bounds)? = value;
        Ok(())
    })
}

/// # Safety
/// v 为只读向量句柄，out 指向独立可写的 VeloSlice 空间。
/// 切片最后一次使用前不得写入、重分配或销毁 v。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_vec_slice(
    v: *const VeloVec<i64>,
    start: usize,
    end: usize,
    out: *mut VeloSlice,
) -> i32 {
    status(|| {
        let out = output(out)?;
        let slice = unsafe { get(v)? }.slice(start, end).ok_or_else(bounds)?;
        unsafe {
            out.write(VeloSlice {
                data: slice.as_ptr(),
                len: slice.len(),
            })
        };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_map_new() -> *mut VeloMap<i64, i64> {
    ffi(|| owned(VeloMap::new()), null_mut())
}

/// # Safety
/// map 为有效只读的整数映射句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_len(map: *const VeloMap<i64, i64>) -> usize {
    ffi(|| Ok(unsafe { get(map)? }.len()), usize::MAX)
}

/// # Safety
/// map 为独占的整数映射句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_insert(map: *mut VeloMap<i64, i64>, key: i64, value: i64) -> i32 {
    status(|| unsafe { get_mut(map)? }.try_insert(key, value).map(|_| ()))
}

/// # Safety
/// map 为有效只读的整数映射句柄，out 指向独立可写的 i64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_get(
    map: *const VeloMap<i64, i64>,
    key: i64,
    out: *mut i64,
) -> i32 {
    unsafe { optional(out, || Ok(get(map)?.get(&key).copied())) }
}

/// # Safety
/// map 为独占的整数映射句柄，out 指向独立可写的 i64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_remove(
    map: *mut VeloMap<i64, i64>,
    key: i64,
    out: *mut i64,
) -> i32 {
    unsafe { optional(out, || Ok(get_mut(map)?.remove(&key))) }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_map_str_f64_new() -> *mut VeloMap<VeloStr, f64> {
    ffi(|| owned(VeloMap::new()), null_mut())
}

/// # Safety
/// map 为有效只读的字符串到浮点数映射句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_str_f64_len(map: *const VeloMap<VeloStr, f64>) -> usize {
    ffi(|| Ok(unsafe { get(map)? }.len()), usize::MAX)
}

/// # Safety
/// map 为独占的字符串到浮点数映射句柄，key 为独立的只读字符串。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_str_f64_insert(
    map: *mut VeloMap<VeloStr, f64>,
    key: *const VeloStr,
    value: f64,
) -> i32 {
    status(|| {
        let map = unsafe { get_mut(map)? };
        let key = unsafe { get(key)? };
        if let Some(slot) = map.get_mut(key) {
            *slot = value;
        } else {
            map.try_insert(VeloStr::try_from_str(key)?, value)?;
        }
        Ok(())
    })
}

/// # Safety
/// map 和 key 为有效只读句柄，out 指向独立可写的 f64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_str_f64_get(
    map: *const VeloMap<VeloStr, f64>,
    key: *const VeloStr,
    out: *mut f64,
) -> i32 {
    unsafe { optional(out, || Ok(get(map)?.get(get(key)?).copied())) }
}

/// # Safety
/// map 为独占句柄，key 为独立只读字符串，out 指向独立可写的 f64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_map_str_f64_remove(
    map: *mut VeloMap<VeloStr, f64>,
    key: *const VeloStr,
    out: *mut f64,
) -> i32 {
    unsafe { optional(out, || Ok(get_mut(map)?.remove(get(key)?))) }
}

/// mode = 0 建最小堆，mode = 1 建最大堆。
#[unsafe(no_mangle)]
pub extern "C" fn velo_heap_new(mode: u8) -> *mut VeloHeap<i64> {
    ffi(
        || match mode {
            0 => owned(VeloHeap::min()),
            1 => owned(VeloHeap::max()),
            _ => Err(RtError::new(ErrorKind::Invalid, "未知堆排序方式")),
        },
        null_mut(),
    )
}

/// # Safety
/// heap 为有效只读堆句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_heap_len(heap: *const VeloHeap<i64>) -> usize {
    ffi(|| Ok(unsafe { get(heap)? }.len()), usize::MAX)
}

/// # Safety
/// heap 为独占堆句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_heap_push(heap: *mut VeloHeap<i64>, value: i64) -> i32 {
    status(|| unsafe { get_mut(heap)? }.try_push(value))
}

/// # Safety
/// heap 为有效只读堆句柄，out 指向独立可写的 i64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_heap_peek(heap: *const VeloHeap<i64>, out: *mut i64) -> i32 {
    unsafe { optional(out, || Ok(get(heap)?.peek().copied())) }
}

/// # Safety
/// heap 为独占堆句柄，out 指向独立可写的 i64 空间。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_heap_pop(heap: *mut VeloHeap<i64>, out: *mut i64) -> i32 {
    unsafe { optional(out, || Ok(get_mut(heap)?.pop())) }
}

/// # Safety
/// The input must be readable for len bytes. The returned ARC reference is
/// immutable. Never pass it as the destination of a string builder operation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_intern(data: *const u8, len: usize) -> *mut VeloStr {
    ffi(|| super::intern::lookup(unsafe { bytes(data, len)? }), null_mut())
}

/// # Safety
/// 若 len 非零，data 必须指向连续可读的 len 字节，允许包含 NUL。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_new(data: *const u8, len: usize) -> *mut VeloStr {
    ffi(
        || owned(VeloStr::from_utf8(unsafe { bytes(data, len)? })?),
        null_mut(),
    )
}

/// # Safety
/// s 为有效只读字符串句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_len(s: *const VeloStr) -> usize {
    ffi(|| Ok(unsafe { get(s)? }.len()), usize::MAX)
}

/// # Safety
/// s 为有效只读字符串句柄。返回的字节仅可在 s 有效且未被修改期间读取。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_data(s: *const VeloStr) -> *const u8 {
    ffi(|| Ok(unsafe { get(s)? }.as_ptr()), null())
}

/// # Safety
/// left、right 是有效只读字符串句柄，可以相同。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_concat(
    left: *const VeloStr,
    right: *const VeloStr,
) -> *mut VeloStr {
    ffi(
        || owned(unsafe { get(left)?.try_concat(get(right)?)? }),
        null_mut(),
    )
}

/// # Safety
/// target 是可独占修改的字符串，text 是有效只读字符串或与 target 相同。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_push_str(target: *mut VeloStr, text: *const VeloStr) -> i32 {
    status(|| {
        if std::ptr::eq(target, text) {
            let copy = VeloStr::try_from_str(unsafe { get(text)? })?;
            unsafe { get_mut(target)? }.try_push_str(&copy)
        } else {
            unsafe { get_mut(target)?.try_push_str(get(text)?) }
        }
    })
}

/// # Safety
/// s 是有效只读字符串句柄。start 与 end 的单位是字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_slice(
    s: *const VeloStr,
    start: usize,
    end: usize,
) -> *mut VeloStr {
    ffi(|| owned(unsafe { get(s)? }.slice(start, end)?), null_mut())
}

/// Borrow-only string in a caller-owned 32-byte slot. The short storage
/// variant has no destructor work. A map copies the key on first insert.
///
/// # Safety
/// The two objects are disjoint. The caller provides 32 writable bytes
/// aligned to eight, never passes the result to ARC, and must not retain
/// the returned pointer beyond the next write to the same slot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_inline_slice(
    s: *const VeloStr,
    start: usize,
    end: usize,
    slot: *mut VeloStr,
) -> *mut VeloStr {
    const {
        assert!(size_of::<VeloStr>() <= 32 && align_of::<VeloStr>() <= 8);
    }
    ffi(
        || {
            if slot.is_null() || !slot.is_aligned() || end.wrapping_sub(start) > 24 {
                return Err(bounds());
            }
            let value = unsafe { get(s)? }.slice(start, end)?;
            // Keep the ABI safe if the inline capacity is ever changed.
            if !value.is_inline() {
                return Err(bounds());
            }
            unsafe { slot.write(value) };
            Ok(slot)
        },
        null_mut(),
    )
}
