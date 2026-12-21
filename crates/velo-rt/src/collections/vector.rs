use super::{ErrorKind, RtError, overflow};
use std::alloc::{Layout, alloc, dealloc, realloc};
use std::fmt;
use std::mem::{offset_of, size_of};
use std::ops::{Deref, DerefMut};
use std::ptr::{self, NonNull};
use std::slice;

/// Native code may borrow the pointer and length until the next mutation.
/// Keep the header compact and the payload cache-line aligned. ZSTs need no
/// allocation. Only the first len elements of a live vector are initialized.
#[repr(C)]
pub struct VeloVec<T> {
    ptr: NonNull<T>,
    len: usize,
    cap: usize,
}
const _: () = {
    assert!(offset_of!(VeloVec<i64>, ptr) == 0);
    assert!(offset_of!(VeloVec<i64>, len) == size_of::<usize>());
    assert!(size_of::<VeloVec<i64>>() == 3 * size_of::<usize>());
};

// SAFETY: VeloVec owns the allocation and exposes only the same aliasing
// and access modes as [T]. Access to uninitialized capacity is private.
unsafe impl<T: Send> Send for VeloVec<T> {}
unsafe impl<T: Sync> Sync for VeloVec<T> {}

fn layout<T>(cap: usize) -> Result<Layout, RtError> {
    Layout::array::<T>(cap)
        .and_then(|l| l.align_to(64))
        .map_err(|_| RtError::new(ErrorKind::Allocation, "无法分配对齐向量"))
}

// Kept separate from element destruction so unwinding through T::drop
// cannot leak the backing allocation.
struct Storage<T>(NonNull<T>, usize);
impl<T> Drop for Storage<T> {
    fn drop(&mut self) {
        if size_of::<T>() != 0 && self.1 != 0 {
            // SAFETY: same capacity, element type and alignment as reserve.
            unsafe { dealloc(self.0.as_ptr().cast(), layout::<T>(self.1).unwrap()) }
        }
    }
}

impl<T> Drop for VeloVec<T> {
    fn drop(&mut self) {
        let _storage = Storage(self.ptr, self.cap);
        self.clear();
    }
}

impl<T> Default for VeloVec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> VeloVec<T> {
    pub const fn new() -> Self {
        Self {
            ptr: NonNull::dangling(),
            len: 0,
            cap: if size_of::<T>() == 0 { usize::MAX } else { 0 },
        }
    }

    pub fn try_with_capacity(capacity: usize) -> Result<Self, RtError> {
        let mut values = Self::new();
        if capacity > values.cap {
            values.reserve(capacity)?;
        }
        Ok(values)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self::try_with_capacity(capacity).expect("VeloVec capacity")
    }

    pub fn try_filled(value: T, count: usize) -> Result<Self, RtError>
    where
        T: Copy,
    {
        let mut data = Self::try_with_capacity(count)?;
        if size_of::<T>() != 0 {
            // SAFETY: count slots are allocated, T:Copy cannot unwind here.
            unsafe {
                for i in 0..count {
                    data.ptr.as_ptr().add(i).write(value);
                }
            }
        }
        data.len = count;
        Ok(data)
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    #[inline]
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: non-null aligned pointer, len initialized elements.
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    #[inline]
    pub fn slice(&self, start: usize, end: usize) -> Option<&[T]> {
        self.as_slice().get(start..end)
    }

    fn reserve(&mut self, cap: usize) -> Result<(), RtError> {
        debug_assert!(cap > self.cap && size_of::<T>() != 0);
        let new = layout::<T>(cap)?;
        // SAFETY: layouts have the same alignment, new.size() is nonzero
        // and larger than the old size. A failed realloc preserves self.
        let raw = unsafe {
            if self.cap == 0 {
                alloc(new)
            } else {
                realloc(self.ptr.as_ptr().cast(), layout::<T>(self.cap)?, new.size())
            }
        };
        self.ptr = NonNull::new(raw.cast())
            .ok_or_else(|| RtError::new(ErrorKind::Allocation, "无法分配对齐向量"))?;
        self.cap = cap;
        Ok(())
    }

    #[cold]
    fn grow(&mut self) -> Result<(), RtError> {
        self.reserve(if self.cap == 0 {
            4
        } else {
            self.cap.checked_mul(2).ok_or_else(overflow)?
        })
    }

    #[inline]
    pub fn try_push(&mut self, value: T) -> Result<(), RtError> {
        if self.len == self.cap {
            self.grow()?;
        }
        // SAFETY: len is strictly below cap. Publish after initialization.
        unsafe {
            self.ptr.as_ptr().add(self.len).write(value);
        }
        self.len += 1;
        Ok(())
    }

    #[inline]
    pub fn push(&mut self, value: T) {
        self.try_push(value).expect("VeloVec growth");
    }

    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        self.len = self.len.checked_sub(1)?;
        // SAFETY: the last initialized element just left the owned slice.
        Some(unsafe { self.ptr.as_ptr().add(self.len).read() })
    }

    pub fn clear(&mut self) {
        let len = std::mem::take(&mut self.len);
        // SAFETY: exclude the old elements from drop before running user code.
        unsafe {
            ptr::drop_in_place(ptr::slice_from_raw_parts_mut(self.ptr.as_ptr(), len));
        }
    }
}

impl<T> Deref for VeloVec<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}
impl<T> DerefMut for VeloVec<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: exclusive access to the initialized prefix.
        unsafe { slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}
impl<T: Clone> Clone for VeloVec<T> {
    fn clone(&self) -> Self {
        let mut copy = Self::with_capacity(self.len);
        for x in self.as_slice() {
            copy.push(x.clone());
        }
        copy
    }
}
impl<T: fmt::Debug> fmt::Debug for VeloVec<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VeloVec").field(&self.as_slice()).finish()
    }
}
impl<T: PartialEq> PartialEq for VeloVec<T> {
    fn eq(&self, rhs: &Self) -> bool {
        self.as_slice() == rhs.as_slice()
    }
}
impl<T: Eq> Eq for VeloVec<T> {}

/// The source vector stays alive but empty. Only the iterator owns the
/// elements in [front, back), including on early exit.
pub struct IntoIter<T> {
    storage: VeloVec<T>,
    front: usize,
    back: usize,
}
impl<T> IntoIterator for VeloVec<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;
    fn into_iter(mut self) -> Self::IntoIter {
        let back = std::mem::take(&mut self.len);
        IntoIter {
            storage: self,
            front: 0,
            back,
        }
    }
}
impl<T> Iterator for IntoIter<T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        if self.front == self.back {
            return None;
        }
        let index = self.front;
        self.front += 1;
        // SAFETY: index was the first initialized slot, now excluded.
        Some(unsafe { self.storage.ptr.as_ptr().add(index).read() })
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.back - self.front;
        (n, Some(n))
    }
}
impl<T> DoubleEndedIterator for IntoIter<T> {
    fn next_back(&mut self) -> Option<T> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        // SAFETY: back now names the last initialized slot, now excluded.
        Some(unsafe { self.storage.ptr.as_ptr().add(self.back).read() })
    }
}
impl<T> ExactSizeIterator for IntoIter<T> {}
impl<T> std::iter::FusedIterator for IntoIter<T> {}
impl<T> Drop for IntoIter<T> {
    fn drop(&mut self) {
        // SAFETY: only this range remains initialized. storage.len=0.
        unsafe {
            let start = self.storage.ptr.as_ptr().add(self.front);
            ptr::drop_in_place(ptr::slice_from_raw_parts_mut(start, self.back - self.front))
        }
    }
}
