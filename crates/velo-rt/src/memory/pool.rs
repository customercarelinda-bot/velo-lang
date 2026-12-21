//! Owned blocks are cached on the thread performing the final release.
//! No pointer to a previous owner/thread is kept in the object header.
use super::{ArcHeader, Block, Layout, RtError, allocate, layout};
use std::cell::RefCell;

const SIZES: [usize; 7] = [64, 96, 128, 192, 256, 384, 512];
const DEPTH: usize = 32;

struct Bucket {
    blocks: [Option<Block>; DEPTH],
    len: usize,
}

impl Bucket {
    const fn new() -> Self {
        Self {
            blocks: [const { None }; DEPTH],
            len: 0,
        }
    }

    fn pop(&mut self) -> Option<Block> {
        self.len = self.len.checked_sub(1)?;
        self.blocks[self.len].take()
    }

    fn push(&mut self, block: Block) {
        if self.len < DEPTH {
            self.blocks[self.len] = Some(block);
            self.len += 1;
        }
        // Full buckets simply drop the surplus block.
    }
}

thread_local! {
    static CACHE: RefCell<[Bucket; SIZES.len()]> =
        const { RefCell::new([const { Bucket::new() }; SIZES.len()]) };
}

#[inline]
fn class(request: Layout) -> Option<usize> {
    if request.align() != align_of::<ArcHeader>() || request.size() > SIZES[SIZES.len() - 1] {
        return None;
    }
    SIZES.iter().position(|&n| n >= request.size())
}

pub(super) fn take(mut request: Layout) -> Result<Block, RtError> {
    if let Some(i) = class(request) {
        let cached = CACHE.try_with(|cache| cache.try_borrow_mut().ok()?[i].pop());
        if let Ok(Some(block)) = cached {
            return Ok(block);
        }
        request = layout(SIZES[i], request.align())?;
    }
    Ok(Block {
        base: allocate(request)?,
        layout: request,
    })
}

pub(super) fn recycle(block: Block) {
    if let Some(i) = class(block.layout) {
        debug_assert_eq!(block.layout.size(), SIZES[i]);
        // A recursive allocator or a late TLS destructor can bypass this cache.
        let _ = CACHE.try_with(|cache| {
            if let Ok(mut buckets) = cache.try_borrow_mut() {
                buckets[i].push(block);
            }
        });
    }
}

/// Release the current thread's cached ARC storage without affecting live objects.
/// Thread exit drops these same owning Blocks automatically.
pub fn clear_thread_cache() {
    let _ = CACHE.try_with(|cache| {
        if let Ok(mut buckets) = cache.try_borrow_mut() {
            for bucket in buckets.iter_mut() {
                *bucket = Bucket::new();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{velo_arc_alloc, velo_arc_release, velo_arc_strong_count};

    fn cached() -> usize {
        CACHE.with(|c| c.borrow().iter().map(|b| b.len).sum())
    }

    #[test]
    fn bounded_cache_reinitializes_headers_and_skips_large_and_aligned_blocks() {
        clear_thread_cache();
        unsafe {
            for (size, align) in [(513, 8), (8, 64)] {
                let p = velo_arc_alloc(size, align, None);
                assert!(!p.is_null());
                assert_eq!(p.align_offset(align), 0);
                p.write_bytes(0, size);
                assert_eq!(velo_arc_release(p), 0);
            }
            assert_eq!(cached(), 0);
            let blocks: Vec<_> = (0..DEPTH * 2)
                .map(|_| velo_arc_alloc(9, align_of::<ArcHeader>(), None))
                .collect();
            for &p in &blocks {
                assert!(!p.is_null());
                p.write_bytes(0, 9);
                assert_eq!(velo_arc_release(p), 0);
            }
            assert_eq!(cached(), DEPTH);
            let reused = velo_arc_alloc(9, align_of::<ArcHeader>(), None);
            assert_eq!(reused, blocks[DEPTH - 1]);
            reused.write_bytes(0, 9);
            assert_eq!(velo_arc_strong_count(reused), 1);
            clear_thread_cache();
            assert_eq!(cached(), 0);
            assert_eq!(velo_arc_release(reused), 0);
            assert_eq!(cached(), 1);
        }
    }

    #[test]
    fn final_release_migrates_empty_storage_to_releasing_thread() {
        clear_thread_cache();
        unsafe {
            let p = velo_arc_alloc(8, align_of::<ArcHeader>(), None);
            assert!(!p.is_null());
            p.cast::<i64>().write(123);
            let owner = p as usize;
            std::thread::spawn(move || {
                let data = owner as *mut u8;
                assert_eq!(data.cast::<i64>().read(), 123);
                assert_eq!(velo_arc_release(data), 0);
                assert_eq!(cached(), 1);
                let reused = velo_arc_alloc(8, align_of::<ArcHeader>(), None);
                assert_eq!(reused, data);
                reused.write_bytes(0, 8);
                assert_eq!(velo_arc_release(reused), 0);
            })
            .join()
            .unwrap();
        }
        assert_eq!(cached(), 0);
    }
}
