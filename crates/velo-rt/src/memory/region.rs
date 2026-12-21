//! One reusable bump cursor per lexical depth. Keeping distinct cursors lets an
//! outer vector grow inside a nested region without using the inner lifetime.
use super::{Block, allocate, exhausted, layout};
use crate::{ErrorKind, RtError, ffi, status};
use std::{
    alloc::Layout,
    cell::RefCell,
    ptr::{self, NonNull},
};

const CHUNK: usize = 64 * 1024;

#[derive(Default)]
struct Level {
    blocks: Vec<Block>,
    current: usize,
    cursor: usize,
    mark: i64,
}

impl Level {
    fn rewind(&mut self) {
        self.current = 0;
        self.cursor = 0;
    }

    fn take(&mut self, request: Layout) -> Result<NonNull<u8>, RtError> {
        let n = request.size();
        let align = request.align();
        let i = self.current;
        if let Some(block) = self.blocks.get(i) {
            // SAFETY: cursor is at most the size of the active block.
            let next = unsafe { block.base.as_ptr().add(self.cursor) };
            let remaining = block.layout.size() - self.cursor;
            let pad = next.align_offset(align);
            if pad <= remaining && n <= remaining - pad {
                self.cursor += pad + n;
                return Ok(unsafe { NonNull::new_unchecked(next.add(pad)) });
            }
        }

        // This slot and every subsequent block are idle. Only replace the one
        // needed now. Rewinding never walks the block list, even for huge graphs.
        let i = i + usize::from(self.cursor != 0);
        let usable = self
            .blocks
            .get(i)
            .is_some_and(|b| b.layout.size() >= n && b.base.as_ptr().align_offset(align) == 0);
        if !usable {
            if i == self.blocks.len() {
                self.blocks.try_reserve(1).map_err(|_| exhausted())?;
            }
            let layout = layout(CHUNK.max(n), align.max(align_of::<u64>()))?;
            let block = Block {
                base: allocate(layout)?,
                layout,
            };
            if let Some(slot) = self.blocks.get_mut(i) {
                *slot = block;
            } else {
                self.blocks.push(block);
            }
        }
        self.current = i;
        self.cursor = n;
        Ok(self.blocks[i].base)
    }
}

/// Nested region stack. Storage belongs to this allocator, never to individual
/// pointers. Pointers become invalid after reset/exit of their level or drop.
#[derive(Default)]
pub struct RegionAllocator {
    levels: Vec<Level>,
    depth: usize,
    sequence: i64,
}

fn inactive() -> RtError {
    RtError::new(ErrorKind::Invalid, "no active region")
}

impl RegionAllocator {
    pub const fn new() -> Self {
        Self {
            levels: Vec::new(),
            depth: 0,
            sequence: 0,
        }
    }

    /// Return an opaque mark, valid only in this allocator and in LIFO order.
    pub fn enter(&mut self) -> Result<i64, RtError> {
        let mark = self.sequence.checked_add(1).ok_or_else(exhausted)?;
        if self.depth == self.levels.len() {
            self.levels.try_reserve(1).map_err(|_| exhausted())?;
            self.levels.push(Level::default());
        }
        self.sequence = mark;
        self.levels[self.depth].mark = mark;
        self.depth += 1;
        Ok(mark)
    }

    fn index(&self) -> Result<usize, RtError> {
        self.depth.checked_sub(1).ok_or_else(inactive)
    }

    /// Invalidate all allocations at the current depth without leaving it.
    pub fn reset(&mut self) -> Result<(), RtError> {
        let i = self.index()?;
        self.levels[i].rewind();
        Ok(())
    }

    /// Invalidate this mark and all its allocations in O(1). Retain blocks
    /// for the next visit to the same depth until this allocator is dropped.
    pub fn exit(&mut self, mark: i64) -> Result<(), RtError> {
        let i = self.index()?;
        if self.levels[i].mark != mark {
            return Err(RtError::new(
                ErrorKind::Invalid,
                "region mark is stale or out of order",
            ));
        }
        self.levels[i].rewind();
        self.depth = i;
        Ok(())
    }

    /// Allocate zero-initialized bytes with a power-of-two alignment.
    pub fn alloc(&mut self, size: usize, align: usize) -> Result<NonNull<u8>, RtError> {
        let i = self.index()?;
        let request = layout(size, align)?;
        let p = self.levels[i].take(request)?;
        // SAFETY: take reserves a disjoint range for precisely this layout.
        unsafe {
            p.as_ptr().write_bytes(0, request.size());
        }
        Ok(p)
    }

    fn buffer(&mut self, depth: usize, capacity: usize) -> Result<NonNull<i64>, RtError> {
        if capacity == 0 {
            return Ok(NonNull::dangling());
        }
        let request = Layout::array::<i64>(capacity)
            .and_then(|layout| layout.align_to(64))
            .map_err(|_| exhausted())?;
        Ok(self.levels[..self.depth]
            .get_mut(depth)
            .ok_or_else(inactive)?
            .take(request)?
            .cast())
    }
}

thread_local! {
    static REGIONS: RefCell<RegionAllocator> = const { RefCell::new(RegionAllocator::new()) };
}

fn with_regions<R>(
    f: impl FnOnce(&mut RegionAllocator) -> Result<R, RtError>,
) -> Result<R, RtError> {
    REGIONS
        .try_with(|tls| f(&mut *tls.try_borrow_mut().map_err(|_| inactive())?))
        .map_err(|_| inactive())?
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_region_enter() -> i64 {
    ffi(|| with_regions(RegionAllocator::enter), 0)
}

/// # Safety
/// The caller must stop using this mark's storage before leaving the region.
/// Marks and pointers may not cross a thread boundary.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_region_exit(mark: i64) -> i32 {
    status(|| with_regions(|r| r.exit(mark)))
}

/// # Safety
/// No references to the innermost region may survive this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_region_reset() -> i32 {
    status(|| with_regions(RegionAllocator::reset))
}

/// Allocate zeroed storage in the innermost region. The caller must neither
/// deallocate it separately nor use it after reset/exit.
#[unsafe(no_mangle)]
pub extern "C" fn velo_region_alloc(size: usize, align: usize) -> *mut u8 {
    ffi(
        || with_regions(|r| r.alloc(size, align).map(NonNull::as_ptr)),
        ptr::null_mut(),
    )
}

/// Region-backed words have no Rust allocation or destructor. In particular
/// the buffer is never passed to Vec::from_raw_parts or the system allocator.
#[repr(C)]
pub(crate) struct RegionWords {
    base: NonNull<i64>,
    len: usize,
    capacity: usize,
    depth: usize,
}

const _: () = {
    assert!(std::mem::offset_of!(RegionWords, base) == 0);
    assert!(std::mem::offset_of!(RegionWords, len) == size_of::<usize>());
};

impl RegionWords {
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }
    pub(crate) fn create(
        capacity: usize,
        fill: Option<i64>,
        refs: bool,
    ) -> Result<*mut crate::Words, RtError> {
        with_regions(|r| {
            let depth = r.index()?;
            let base = r.buffer(depth, capacity)?;
            let len = if let Some(value) = fill {
                // SAFETY: this buffer is unique and contains capacity writable slots.
                unsafe {
                    if value == 0 {
                        base.as_ptr().write_bytes(0, capacity);
                    } else {
                        for i in 0..capacity {
                            base.as_ptr().add(i).write(value);
                        }
                    }
                }
                capacity
            } else {
                0
            };
            let data = Self {
                depth,
                base,
                len,
                capacity,
            };
            let p = r.levels[depth]
                .take(Layout::new::<crate::Words>())?
                .cast::<crate::Words>();
            // SAFETY: the header and buffer live in independent ranges at the same depth.
            unsafe {
                p.as_ptr().write(crate::Words {
                    data: data.into(),
                    refs,
                });
            }
            Ok(p.as_ptr())
        })
    }

    pub(crate) fn as_slice(&self) -> &[i64] {
        // SAFETY: the owning region outlives the borrowing Words handle.
        unsafe { std::slice::from_raw_parts(self.base.as_ptr(), self.len) }
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [i64] {
        unsafe { std::slice::from_raw_parts_mut(self.base.as_ptr(), self.len) }
    }

    pub(crate) fn try_push(&mut self, x: i64) -> Result<(), RtError> {
        if self.len == self.capacity {
            let cap = self.capacity.checked_mul(2).ok_or_else(exhausted)?.max(4);
            let base = with_regions(|r| r.buffer(self.depth, cap))?;
            // SAFETY: distinct bump allocations. The old range is reclaimed
            // with the new range when the owning region exits.
            unsafe {
                ptr::copy_nonoverlapping(self.base.as_ptr(), base.as_ptr(), self.len);
            }
            self.base = base;
            self.capacity = cap;
        }
        unsafe {
            self.base.as_ptr().add(self.len).write(x);
        }
        self.len += 1;
        Ok(())
    }

    pub(crate) fn pop(&mut self) -> Option<i64> {
        self.len = self.len.checked_sub(1)?;
        Some(unsafe { self.base.as_ptr().add(self.len).read() })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_region_words_new(refs: i64) -> *mut crate::Words {
    velo_region_words_with_capacity(refs, 0)
}

/// References in these slots are borrowed for the owning region and never released.
#[unsafe(no_mangle)]
pub extern "C" fn velo_region_words_with_capacity(refs: i64, capacity: usize) -> *mut crate::Words {
    ffi(
        || RegionWords::create(capacity, None, refs != 0),
        ptr::null_mut(),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_region_words_filled(value: i64, count: i64) -> *mut crate::Words {
    ffi(
        || RegionWords::create(count.max(0) as usize, Some(value), false),
        ptr::null_mut(),
    )
}

#[cfg(test)]
mod tests;
