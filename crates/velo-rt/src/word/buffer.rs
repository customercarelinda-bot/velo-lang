//! Both owners expose the same slice ABI. Only the heap variant ever calls
//! Vec's allocator or takes ownership of reference elements.
use crate::{RtError, VeloVec, memory::RegionWords};
use std::ops::{Deref, DerefMut};

// The C tagged union has a word-aligned payload. Both variants begin
// with { base: NonNull<i64>, len: usize } checked in their definitions.
#[repr(C, u8)]
pub(crate) enum WordData {
    Heap(VeloVec<i64>),
    Region(RegionWords),
}

impl From<VeloVec<i64>> for WordData {
    fn from(v: VeloVec<i64>) -> Self {
        Self::Heap(v)
    }
}

impl From<RegionWords> for WordData {
    fn from(v: RegionWords) -> Self {
        Self::Region(v)
    }
}

impl WordData {
    pub(super) fn is_region(&self) -> bool {
        matches!(self, Self::Region(_))
    }
    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        match self {
            Self::Heap(v) => v.capacity(),
            Self::Region(v) => v.capacity(),
        }
    }
    pub(crate) fn try_push(&mut self, x: i64) -> Result<(), RtError> {
        match self {
            Self::Heap(v) => v.try_push(x),
            Self::Region(v) => v.try_push(x),
        }
    }
    pub(super) fn pop(&mut self) -> Option<i64> {
        match self {
            Self::Heap(v) => v.pop(),
            Self::Region(v) => v.pop(),
        }
    }
}

impl Deref for WordData {
    type Target = [i64];
    fn deref(&self) -> &[i64] {
        match self {
            Self::Heap(v) => v,
            Self::Region(v) => v.as_slice(),
        }
    }
}

impl DerefMut for WordData {
    fn deref_mut(&mut self) -> &mut [i64] {
        match self {
            Self::Heap(v) => v,
            Self::Region(v) => v.as_mut_slice(),
        }
    }
}
