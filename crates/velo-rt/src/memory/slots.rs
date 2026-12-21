//! Safe integer indices for graph and tree nodes. Each bump allocation fills an
//! entire page. The Arena's block list is also our random access page table.
use super::{Arena, ErrorKind, RtError};

const WORD: usize = size_of::<i64>();

pub(crate) struct Slots {
    memory: Arena,
    used: usize,
}

// SAFETY: All underlying allocations belong to this value. No address escapes
// Slots and the Velo side shares it through a mutex. Pages contain only i64.
unsafe impl Send for Slots {}

fn bytes(n: i64) -> Result<usize, RtError> {
    usize::try_from(n)
        .ok()
        .and_then(|x| x.checked_mul(WORD))
        .ok_or_else(|| RtError::new(ErrorKind::Overflow, "invalid arena slot count"))
}

impl Slots {
    pub(crate) fn new(chunk: i64, limit: i64) -> Result<Self, RtError> {
        Ok(Self {
            memory: Arena::new(bytes(chunk)?, bytes(limit)?)?,
            used: 0,
        })
    }

    pub(crate) fn used(&self) -> i64 {
        self.used as i64
    }

    pub(crate) fn reserved(&self) -> i64 {
        (self.memory.reserved() / WORD) as i64
    }

    pub(crate) fn alloc(&mut self, count: i64) -> Result<i64, RtError> {
        if count <= 0 || count > (self.memory.limit / WORD - self.used) as i64 {
            return Err(RtError::new(
                ErrorKind::Allocation,
                "arena requires a positive count within the slot limit",
            ));
        }
        let first = self.used;
        let end = self.used + count as usize;
        while self.memory.used() / WORD < end {
            let n = self
                .memory
                .chunk
                .min(self.memory.limit - self.memory.used());
            let page = self.memory.alloc(n, align_of::<i64>())?;
            // SAFETY: This is a new exclusive page of n bytes, including when
            // a reset retained the first page. Zero is a valid i64.
            unsafe { page.as_ptr().write_bytes(0, n) };
        }
        self.used = end;
        Ok(first as i64)
    }

    pub(crate) fn at(&mut self, index: i64) -> Result<&mut i64, RtError> {
        if index < 0 || index >= self.used() {
            return Err(RtError::new(ErrorKind::Bounds, "arena slot out of bounds"));
        }
        let i = index as usize;
        let slots = self.memory.chunk / WORD;
        let page = &mut self.memory.blocks[i / slots];
        // SAFETY: all pages up to self.used are aligned and initialized, with
        // only the final page possibly shorter. This borrow excludes reset.
        Ok(unsafe { &mut *page.base.cast::<i64>().as_ptr().add(i % slots) })
    }

    pub(crate) fn reset(&mut self) {
        self.memory.reset();
        self.used = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_cover_short_final_page_and_reset_zeroes_retained_storage() {
        assert!(Slots::new(0, 8).is_err());
        assert!(Slots::new(9, 8).is_err());
        assert!(Slots::new(4, i64::MAX).is_err());
        let mut a = Slots::new(4, 11).unwrap();
        assert!(a.alloc(-1).is_err());
        assert!(a.alloc(0).is_err());
        assert_eq!(a.alloc(3).unwrap(), 0);
        assert_eq!(a.reserved(), 4);
        assert_eq!(a.alloc(8).unwrap(), 3);
        assert_eq!(a.used(), 11);
        assert_eq!(a.reserved(), 11);
        for i in 0..11 {
            assert_eq!(*a.at(i).unwrap(), 0);
            *a.at(i).unwrap() = i + 10;
        }
        assert!(a.alloc(1).is_err());
        assert!(a.at(11).is_err());
        assert!(a.at(-1).is_err());
        for i in 0..11 {
            assert_eq!(*a.at(i).unwrap(), i + 10);
        }
        a.reset();
        assert_eq!(a.used(), 0);
        assert_eq!(a.reserved(), 4);
        assert!(a.at(0).is_err());
        assert_eq!(a.alloc(6).unwrap(), 0);
        for i in 0..6 {
            assert_eq!(*a.at(i).unwrap(), 0);
        }
    }
}
