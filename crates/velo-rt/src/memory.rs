//! 系统分配、单次分配的 ARC 对象和可重置的块式 Arena。
mod audit;
pub use audit::velo_audit_finish;
mod pool;
pub use pool::clear_thread_cache;
mod region;
pub use region::*;
mod slots;
use crate::{ErrorKind, RtError, ffi, get_mut, status};
pub(crate) use slots::Slots;
use std::{
    alloc::{self, Layout},
    ptr::{self, NonNull},
    sync::atomic::{
        AtomicUsize,
        Ordering::{Acquire, Relaxed, Release},
        fence,
    },
};

#[cfg(test)]
thread_local! {
    // Count actual entries, including recursive operations hidden behind runtimes.
    static ARC_OPERATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn layout(size: usize, align: usize) -> Result<Layout, RtError> {
    if !align.is_power_of_two() {
        return Err(RtError::new(
            ErrorKind::Invalid,
            "alignment must be a nonzero power of two",
        ));
    }
    Layout::from_size_align(size.max(1), align)
        .map_err(|_| RtError::new(ErrorKind::Overflow, "invalid allocation size"))
}
fn exhausted() -> RtError {
    RtError::new(ErrorKind::Allocation, "allocation failed")
}
fn allocate(layout: Layout) -> Result<NonNull<u8>, RtError> {
    // 所有布局都至少占一字节，显式检查分配失败。
    NonNull::new(unsafe { alloc::alloc(layout) }).ok_or_else(exhausted)
}

/// 返回未初始化的存储。长度为零时保留一个可释放的字节。
#[unsafe(no_mangle)]
pub extern "C" fn velo_alloc(size: usize, align: usize) -> *mut u8 {
    ffi(
        || Ok(allocate(layout(size, align)?)?.as_ptr()),
        ptr::null_mut(),
    )
}

/// # Safety
/// p 来自 velo_alloc 或上一次成功的 velo_realloc，旧布局必须匹配。失败保留旧块。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_realloc(
    p: *mut u8,
    old_size: usize,
    new_size: usize,
    align: usize,
) -> *mut u8 {
    ffi(
        || {
            let new = layout(new_size, align)?;
            if p.is_null() {
                return Ok(allocate(new)?.as_ptr());
            }
            let old = layout(old_size, align)?;
            let result = unsafe { alloc::realloc(p, old, new.size()) };
            NonNull::new(result)
                .map(NonNull::as_ptr)
                .ok_or_else(exhausted)
        },
        ptr::null_mut(),
    )
}

/// # Safety
/// p 为空或独占的原始分配，size 与 align 须与最近一次成功分配完全一致。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_dealloc(p: *mut u8, size: usize, align: usize) -> i32 {
    status(|| {
        if !p.is_null() {
            unsafe { alloc::dealloc(p, layout(size, align)?) };
        }
        Ok(())
    })
}

pub type VeloDestructor = unsafe extern "C" fn(*mut u8);
/// Velo 的 mut self 参数是保存记录句柄的可写槽，Unit 返回值占一个 ABI 字。
pub type RecordDestructor = unsafe extern "C" fn(i64) -> i64;
#[derive(Clone, Copy)]
enum Cleanup {
    Generated(Option<VeloDestructor>),
    Record(Option<RecordDestructor>),
    Words,
    Dictionary,
    InternedString,
    Rust(unsafe fn(*mut u8)),
}

/// 指针始终指向载荷，头紧挨载荷之前。为超对齐载荷预留的填充位于头之前。
#[repr(C)]
pub struct ArcHeader {
    strong: AtomicUsize,
    size: usize,
    align: usize,
    cleanup: Cleanup,
}

fn offset(align: usize) -> usize {
    // align 是 2 的幂，最多为 usize::MAX/2+1，头大小固定。
    (size_of::<ArcHeader>() + align - 1) & !(align - 1)
}

fn arc_block(payload: Layout, cleanup: Cleanup) -> Result<*mut u8, RtError> {
    let align = payload.align().max(align_of::<ArcHeader>());
    let start = offset(align);
    let total = start
        .checked_add(payload.size().max(1))
        .ok_or_else(exhausted)?;
    let block = std::mem::ManuallyDrop::new(pool::take(layout(total, align)?)?);
    // SAFETY: block 覆盖填充、对齐的头和至少一字节载荷。二者互不重叠。
    unsafe {
        let data = block.base.as_ptr().add(start);
        data.cast::<ArcHeader>().sub(1).write(ArcHeader {
            strong: AtomicUsize::new(1),
            size: block.layout.size(),
            align,
            cleanup,
        });
        audit::register(data, cleanup);
        Ok(data)
    }
}

unsafe fn header<'a>(data: *mut u8) -> &'a ArcHeader {
    // SAFETY: 调用者持有一个活的强引用，头的位置由 arc_block 确定。
    unsafe { &*data.cast::<ArcHeader>().sub(1) }
}

pub(crate) fn record(size: usize, drop: Option<RecordDestructor>) -> Result<*mut u8, RtError> {
    arc_block(layout(size, 8)?, Cleanup::Record(drop))
}

/// # Safety
/// data 为空或调用方持有的记录强引用。返回 1 后调用方负责立即执行对应的用户析构，
/// 再交还此引用。其他强引用仍存活时，由最后一个释放者执行析构。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_record_begin_drop(data: *mut u8) -> i64 {
    if data.is_null() {
        return 0;
    }
    let Ok(_audit) = audit::access(data, false) else {
        return 0;
    };
    if unsafe { header(data) }.strong.load(Acquire) != 1 {
        return 0;
    }
    // 当前引用是唯一所有者。先摘除回调，析构体可以正常读写自己的字段、临时借用 self。
    let h = unsafe { data.cast::<ArcHeader>().sub(1) };
    if unsafe { matches!((*h).cleanup, Cleanup::Record(Some(_))) } {
        unsafe { (*h).cleanup = Cleanup::Record(None) };
        1
    } else {
        0
    }
}

pub(crate) fn owned<T: 'static>(value: T) -> Result<*mut T, RtError> {
    use std::any::TypeId;
    unsafe fn destroy<T>(p: *mut u8) {
        unsafe { ptr::drop_in_place(p.cast::<T>()) };
    }
    // Monomorphization folds these checks. The discriminant lets a transfer
    // validate and subsequently dispose the children as well as the root.
    let cleanup = if TypeId::of::<T>() == TypeId::of::<crate::Words>() {
        Cleanup::Words
    } else if TypeId::of::<T>() == TypeId::of::<crate::Dictionary>() {
        Cleanup::Dictionary
    } else {
        Cleanup::Rust(destroy::<T>)
    };
    allocate_value(value, cleanup)
}

pub(crate) fn interned_string(value: crate::VeloStr) -> Result<*mut crate::VeloStr, RtError> {
    allocate_value(value, Cleanup::InternedString)
}

fn allocate_value<T: 'static>(value: T, cleanup: Cleanup) -> Result<*mut T, RtError> {
    let p = arc_block(Layout::new::<T>(), cleanup)?.cast::<T>();
    // SAFETY: 刚分配的内存具备 T 的大小和对齐，尚未对外发布。
    unsafe {
        p.write(value);
    }
    Ok(p)
}

/// # Safety
/// 在首次共享或释放前初始化载荷。析构函数须在最后一次释放所在的线程可用，
/// 不可展开、释放当前块或复活对象。它可正常释放子对象。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_arc_alloc(
    size: usize,
    align: usize,
    drop_fn: Option<VeloDestructor>,
) -> *mut u8 {
    ffi(
        || arc_block(layout(size, align)?, Cleanup::Generated(drop_fn)),
        ptr::null_mut(),
    )
}

/// # Safety
/// data 为空或指向 ARC 载荷。调用方必须已持有活的强引用，不能与最后一次释放竞争。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_arc_retain(data: *mut u8) -> i32 {
    #[cfg(test)]
    ARC_OPERATIONS.with(|n| n.set(n.get() + 1));
    if data.is_null() {
        return 0;
    }
    let audit = match audit::access(data, false) {
        Ok(guard) => guard,
        Err(code) => return code,
    };
    let h = unsafe { header(data) };
    // 新引用来自现有强引用，不需要在此额外发布载荷。
    let mut count = h.strong.load(Relaxed);
    loop {
        if count >= isize::MAX as usize {
            return status(|| {
                Err(RtError::new(
                    ErrorKind::Overflow,
                    "ARC reference count overflow",
                ))
            });
        }
        match h
            .strong
            .compare_exchange_weak(count, count + 1, Relaxed, Relaxed)
        {
            Ok(_) => {
                audit::retained(audit);
                return 0;
            }
            Err(actual) => count = actual,
        }
    }
}

/// # Safety
/// data 为空或指向持有强引用的 ARC 载荷。并发下此数值只供诊断。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_arc_strong_count(data: *mut u8) -> usize {
    if data.is_null() {
        return 0;
    }
    let Ok(_audit) = audit::access(data, false) else {
        return 0;
    };
    unsafe { header(data) }.strong.load(Relaxed)
}

struct Block {
    base: NonNull<u8>,
    layout: Layout,
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: Block 独占由此布局分配的内存。
        unsafe {
            alloc::dealloc(self.base.as_ptr(), self.layout);
        }
    }
}

/// # Safety
/// 交还一个尚未释放的强引用，最后一次释放后不得再访问载荷。空指针为空操作。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_arc_release(data: *mut u8) -> i32 {
    #[cfg(test)]
    ARC_OPERATIONS.with(|n| n.set(n.get() + 1));
    if data.is_null() {
        return 0;
    }
    let audit = match audit::access(data, true) {
        Ok(guard) => guard,
        Err(code) => return code,
    };
    let h = unsafe { header(data) };
    if h.strong.fetch_sub(1, Release) != 1 {
        audit::shared_release(audit);
        return 0;
    }
    // 最后一个所有者获得其他线程 release 之前对载荷的所有写入。
    fence(Acquire);
    let cleanup = h.cleanup;
    // 字段、临时值、容器和共享句柄可能在通用 ARC 路径上失去最后一份所有权。
    // 将最后一个引用交给 mut self 的槽，回调结束后再按逆序释放记录字段。
    if let Cleanup::Record(Some(drop)) = cleanup {
        h.strong.store(1, Relaxed);
        std::mem::drop(audit);
        let mut slot = data;
        unsafe {
            velo_record_begin_drop(data);
            drop((&raw mut slot) as i64);
            return velo_arc_release(slot);
        }
    }
    audit::unregister(audit, data);
    unsafe { finish::<false>(data, h, cleanup) }
}

/// Check the transfer *on the ARC side*. A shared child also prohibits moving
/// the root into a mode where the compiler may destroy its entire owned tree.
/// # Safety
/// The caller holds an exclusive, live view of the input graph, which consists
/// of ordinary heap objects with initialized fields. A null root is invalid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_unique_check(data: *mut u8) -> i64 {
    if data.is_null() {
        return 0;
    }
    // Use a worklist rather than recursing on arbitrarily deep input graphs.
    ffi(
        || {
            let mut pending = vec![];
            let mut current = data;
            loop {
                let h = unsafe { header(current) };
                if matches!(h.cleanup, Cleanup::InternedString) {
                    // Evict the cache's reference on the ARC side, before
                    // testing for real aliases and transferring ownership.
                    unsafe { crate::collections::intern::detach(current.cast()) };
                }
                if h.strong.load(Acquire) != 1 {
                    return Ok(0);
                }
                let mut push = |child: *mut u8| {
                    if !child.is_null() {
                        pending.push(child);
                    }
                };
                match h.cleanup {
                    Cleanup::Record(_) => {
                        unsafe { crate::word::record_children(current) }.for_each(push)
                    }
                    Cleanup::Words => {
                        let words = unsafe { &*current.cast::<crate::Words>() };
                        if words.refs {
                            for &v in words.data.iter() {
                                push(v as *mut u8);
                            }
                        }
                    }
                    Cleanup::Dictionary => {
                        let dict = unsafe { &*current.cast::<crate::Dictionary>() };
                        if dict.refs {
                            for (_, &v) in dict.data.iter() {
                                push(v as *mut u8);
                            }
                        }
                    }
                    Cleanup::InternedString | Cleanup::Rust(_) | Cleanup::Generated(_) => {}
                }
                let Some(next) = pending.pop() else {
                    return Ok(1);
                };
                current = next;
            }
        },
        0,
    )
}

/// Destroy a statically unique object without a reference-count update.
/// Interned keys from runtime APIs may still have external owners.
/// # Safety
/// The caller transfers the only ownership of the heap allocation and its
/// owned children, except that each immutable interned key transfers one
/// strong reference. No live borrows or region pointers may be present.
/// A user destructor borrows self and must not replace the slot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_unique_destroy(data: *mut u8) -> i32 {
    if data.is_null() {
        return 0;
    }
    let audit = match audit::access(data, true) {
        Ok(guard) => guard,
        Err(code) => return code,
    };
    let h = unsafe { header(data) };
    // An external runtime producer (e.g. an FSM) may return an immutable
    // shared key directly. Never recycle storage retained by another handle.
    if matches!(h.cleanup, Cleanup::InternedString) && h.strong.load(Acquire) != 1 {
        drop(audit);
        return unsafe { velo_arc_release(data) };
    }
    audit::unregister(audit, data);
    unsafe { finish::<true>(data, h, h.cleanup) }
}

pub(crate) unsafe fn dispose<const UNIQUE: bool>(data: *mut u8) {
    if UNIQUE {
        unsafe {
            velo_unique_destroy(data);
        }
    } else {
        unsafe {
            velo_arc_release(data);
        }
    }
}

unsafe fn finish<const UNIQUE: bool>(data: *mut u8, h: &ArcHeader, cleanup: Cleanup) -> i32 {
    // SAFETY: 头由 arc_block 写入，当前线程是唯一剩余所有者。
    // 在调用析构前保存分配信息，Rust 析构异常也能通过守卫释放底层块。
    let block = unsafe {
        Block {
            base: NonNull::new_unchecked(data.sub(offset(h.align))),
            layout: Layout::from_size_align_unchecked(h.size, h.align),
        }
    };
    let result = status(|| {
        match cleanup {
            Cleanup::Generated(Some(f)) => unsafe { f(data) },
            Cleanup::Rust(f) => unsafe { f(data) },
            Cleanup::InternedString => unsafe { ptr::drop_in_place(data.cast::<crate::VeloStr>()) },
            Cleanup::Record(drop) => unsafe {
                if let Some(callback) = drop {
                    // Shared destruction consumes the callback in velo_arc_release.
                    debug_assert!(UNIQUE);
                    let mut slot = data;
                    callback((&raw mut slot) as i64);
                }
                for child in crate::word::record_children(data).rev() {
                    dispose::<UNIQUE>(child);
                }
            },
            Cleanup::Words => unsafe {
                let v = &mut *data.cast::<crate::Words>();
                if UNIQUE && v.refs {
                    v.refs = false;
                    for &x in v.data.iter().rev() {
                        dispose::<true>(x as *mut u8);
                    }
                }
                ptr::drop_in_place(v);
            },
            Cleanup::Dictionary => unsafe {
                let d = &mut *data.cast::<crate::Dictionary>();
                if UNIQUE && d.refs {
                    d.refs = false;
                    for (_, &x) in d.data.iter() {
                        dispose::<true>(x as *mut u8);
                    }
                }
                ptr::drop_in_place(d);
            },
            Cleanup::Generated(None) => {}
        }
        Ok(())
    });
    // 析构可能递归释放或重新分配其他对象，必须等它完成后再发布此块。
    pool::recycle(block);
    result
}

/// 独占使用的 bump arena。内部块只存储原始字节，reset 不会执行用户析构。
pub struct Arena {
    blocks: Vec<Block>,
    cursor: usize,
    chunk: usize,
    limit: usize,
    reserved: usize,
    used: usize,
}

impl Arena {
    /// chunk 为常规块大小，limit 为所有块的字节上限（包括对齐填充）。
    pub fn new(chunk: usize, limit: usize) -> Result<Self, RtError> {
        if chunk == 0 || limit == 0 || chunk > limit {
            return Err(RtError::new(
                ErrorKind::Invalid,
                "arena requires 0 < chunk <= limit",
            ));
        }
        layout(chunk, 1)?;
        Ok(Self {
            blocks: vec![],
            cursor: 0,
            chunk,
            limit,
            reserved: 0,
            used: 0,
        })
    }
    pub fn used(&self) -> usize {
        self.used
    }
    pub fn reserved(&self) -> usize {
        self.reserved
    }

    /// 指针有效期到下一次 reset 或 Arena 被销毁为止。每次分配至少消耗一字节。
    pub fn alloc(&mut self, size: usize, align: usize) -> Result<NonNull<u8>, RtError> {
        let request = layout(size, align)?;
        let n = request.size();
        if let Some(block) = self.blocks.last() {
            // cursor 永远小于等于当前块的大小，可以指向尾后位置。
            let next = unsafe { block.base.as_ptr().add(self.cursor) };
            let padding = next.align_offset(align);
            let remaining = block.layout.size() - self.cursor;
            if padding <= remaining && n <= remaining - padding {
                self.cursor += padding + n;
                self.used += padding + n;
                return Ok(unsafe { NonNull::new_unchecked(next.add(padding)) });
            }
        }
        if self.used == 0 && self.reserved != 0 {
            // reset 留下的空块装不下新请求时，将整份预算交还给新块。
            self.blocks.clear();
            self.reserved = 0;
        }
        let available = self.limit - self.reserved;
        if n > available {
            return Err(RtError::new(
                ErrorKind::Allocation,
                "arena byte limit exceeded",
            ));
        }
        let size = self.chunk.max(n).min(available);
        let layout = layout(size, align.max(align_of::<usize>()))?;
        self.blocks.try_reserve(1).map_err(|_| exhausted())?;
        let base = allocate(layout)?;
        self.blocks.push(Block { base, layout });
        self.reserved += size;
        self.cursor = n;
        self.used += n;
        Ok(base)
    }

    /// 回收全部分配，最多保留第一个常规块，避免下一轮重复申请。
    pub fn reset(&mut self) {
        let keep = usize::from(
            self.blocks
                .first()
                .is_some_and(|b| b.layout.size() == self.chunk),
        );
        self.blocks.truncate(keep);
        self.reserved = self.blocks.first().map_or(0, |b| b.layout.size());
        self.used = 0;
        self.cursor = 0;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_arena_new(chunk: usize, limit: usize) -> *mut Arena {
    ffi(|| owned(Arena::new(chunk, limit)?), ptr::null_mut())
}

/// # Safety
/// arena 是活的独占句柄，返回的存储不得在 reset 或释放后使用，也不得单独释放。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_arena_alloc(arena: *mut Arena, size: usize, align: usize) -> *mut u8 {
    ffi(
        || Ok(unsafe { get_mut(arena)? }.alloc(size, align)?.as_ptr()),
        ptr::null_mut(),
    )
}

/// # Safety
/// 独占 arena，并确保没有引用仍在使用它的任何分配。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_arena_reset(arena: *mut Arena) -> i32 {
    status(|| {
        unsafe { get_mut(arena)? }.reset();
        Ok(())
    })
}

/// # Safety
/// arena 指向可共享读取的活句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_arena_used(arena: *const Arena) -> usize {
    ffi(|| Ok(unsafe { crate::get(arena)? }.used()), usize::MAX)
}

#[cfg(test)]
mod tests;
