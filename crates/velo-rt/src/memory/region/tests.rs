use super::{CHUNK, REGIONS};
use crate::memory::ARC_OPERATIONS;
use crate::*;
use std::{cell::RefCell, ptr};

fn ops() -> usize {
    ARC_OPERATIONS.with(|n| n.get())
}

#[test]
fn regions_are_lifo_and_reject_inactive_or_stale_marks() {
    let mut r = RegionAllocator::new();
    assert_eq!(r.alloc(1, 1).unwrap_err().kind, ErrorKind::Invalid);
    assert!(r.reset().is_err());
    let a = r.enter().unwrap();
    assert!(r.alloc(2, 3).is_err());
    assert!(r.alloc(usize::MAX, 8).is_err());
    let outer = r.alloc(9, 16).unwrap();
    unsafe {
        outer.as_ptr().write(47);
    }
    let b = r.enter().unwrap();
    assert!(r.exit(a).is_err());
    let inner = r.alloc(1030, 4096).unwrap();
    assert_eq!(inner.as_ptr().align_offset(4096), 0);
    assert_ne!(inner, outer);
    r.exit(b).unwrap();
    assert!(r.exit(b).is_err());
    let c = r.enter().unwrap();
    assert_ne!(b, c);
    assert!(r.exit(b).is_err());
    assert_eq!(r.alloc(1030, 4096).unwrap(), inner);
    r.exit(c).unwrap();
    assert_eq!(unsafe { outer.as_ptr().read() }, 47);
    r.exit(a).unwrap();
}

#[test]
fn reset_and_exit_rewind_all_chunks_and_reuse_zeroed_memory() {
    let mut r = RegionAllocator::new();
    let a = r.enter().unwrap();
    let blocks: Vec<_> = (0..35)
        .map(|_| {
            let p = r.alloc(CHUNK, 64).unwrap();
            unsafe {
                p.as_ptr().write_bytes(0xab, CHUNK);
            }
            p
        })
        .collect();
    r.reset().unwrap();
    assert_eq!(r.levels[0].blocks.len(), blocks.len());
    for &p in &blocks {
        let reused = r.alloc(CHUNK, 64).unwrap();
        assert_eq!(p, reused);
        let bytes = unsafe { std::slice::from_raw_parts(reused.as_ptr(), CHUNK) };
        assert!(bytes.iter().all(|b| *b == 0));
    }
    r.exit(a).unwrap();
    let a = r.enter().unwrap();
    assert_eq!(r.alloc(CHUNK, 64).unwrap(), blocks[0]);
    let huge = r.alloc(CHUNK * 2, 8192).unwrap();
    assert_eq!(huge.as_ptr().align_offset(8192), 0);
    let last = r.alloc(0, 16).unwrap();
    assert_ne!(last, r.alloc(0, 16).unwrap());
    r.exit(a).unwrap();
}

#[test]
fn tls_state_is_private_and_bad_requests_do_not_corrupt_it() {
    let mark = velo_region_enter();
    assert!(mark > 0);
    let p = velo_region_alloc(16, 16);
    assert!(!p.is_null());
    unsafe {
        p.write(0x5a);
    }
    std::thread::spawn(|| {
        assert!(velo_region_alloc(8, 8).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        let alt = velo_region_enter();
        assert!(velo_region_words_with_capacity(0, usize::MAX).is_null());
        assert!(take_error().is_some());
        assert!(!velo_region_alloc(1, 16).is_null());
        assert_eq!(unsafe { velo_region_exit(alt) }, 0);
    })
    .join()
    .unwrap();
    unsafe {
        assert_eq!(p.read(), 0x5a);
        assert_eq!(velo_region_reset(), 0);
        let q = velo_region_alloc(16, 16);
        assert_eq!(q, p);
        assert_eq!(q.read(), 0);
        assert_eq!(velo_region_exit(mark), 0);
        assert_ne!(velo_region_exit(mark), 0);
    }
    assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
    assert!(velo_region_words_new(0).is_null());
    assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
}

#[test]
fn growing_an_outer_vector_in_inner_scopes_preserves_the_correct_lifetime() {
    let before = ops();
    let outer = velo_region_enter();
    let v = velo_region_words_with_capacity(0, 1);
    assert!(!v.is_null());
    unsafe {
        let inner = velo_region_enter();
        let zero = velo_region_words_filled(0, 8193);
        assert_eq!(velo_words_len(zero), 8193);
        assert_eq!(velo_words_get(zero, 8192), 0);
        for i in 0..30_000 {
            assert_eq!(velo_words_push(v, i), 0);
        }
        assert_eq!(velo_region_exit(inner), 0);
        let overwrite = velo_region_enter();
        let xs = velo_region_words_filled(-7, 150_000);
        assert_eq!(velo_words_get(xs, 120_000), -7);
        assert_eq!(velo_region_exit(overwrite), 0);
        assert_eq!(velo_words_len(v), 30_000);
        let p = velo_words_data(v);
        assert!(!p.is_null());
        for i in 0..30_000 {
            assert_eq!(p.add(i).read(), i as i64);
        }
        assert_eq!(velo_words_set(v, 29_999, 81), 0);
        let mut value = 0;
        assert_eq!(velo_words_pop(v, &mut value), 0);
        assert_eq!(value, 81);
        assert_eq!(velo_region_exit(outer), 0);
    }
    assert_eq!(ops(), before);
    REGIONS.with(|r| assert_eq!(r.borrow().depth, 0));
}

#[test]
fn region_reference_slots_only_borrow_and_never_release() {
    let before = ops();
    let mark = velo_region_enter();
    let src = velo_region_words_new(1);
    let first = velo_region_alloc(32, 8);
    let second = velo_region_alloc(32, 8);
    unsafe {
        assert_eq!(velo_words_push(src, first as i64), 0);
        assert_eq!(velo_unique_words_set(src, 0, second as i64), 0);
        assert_eq!(velo_words_get(src, 0), second as i64);
        assert_eq!(velo_words_set(src, 0, first as i64), 0);
        assert_eq!(velo_words_get(src, 0), first as i64);
        assert_eq!(velo_region_exit(mark), 0);
    }
    assert_eq!(ops(), before);
}

thread_local! {
    static DROPS: RefCell<Vec<u64>> = const {RefCell::new(Vec::new())};
}
unsafe extern "C" fn record_drop(slot: i64) -> i64 {
    let id = unsafe { (*(slot as *mut *mut u8)).add(16).cast::<u64>().read() };
    DROPS.with(|log| log.borrow_mut().push(id));
    0
}

fn tracked(id: u64, children: &[*mut u8]) -> *mut u8 {
    let offsets: Vec<_> = (1..=children.len()).map(|n| 8 * n as u32).collect();
    unsafe {
        let p = velo_record_new_with_drop(
            8 * (1 + children.len()),
            offsets.as_ptr().cast(),
            children.len(),
            Some(record_drop),
        );
        assert!(!p.is_null());
        p.add(16).cast::<u64>().write(id);
        for (i, &child) in children.iter().enumerate() {
            p.add(24 + i * 8).cast::<*mut u8>().write(child);
        }
        p
    }
}

#[test]
fn unique_destroy_calls_raii_once_and_recurses_without_arc() {
    DROPS.with(|log| log.borrow_mut().clear());
    let before = ops();
    unsafe {
        let words = velo_words_new(1);
        assert_eq!(velo_words_push(words, tracked(1, &[]) as i64), 0);
        assert_eq!(velo_words_push(words, tracked(2, &[]) as i64), 0);
        assert_eq!(velo_unique_words_set(words, 0, tracked(3, &[]) as i64), 0);
        let dict = velo_dict_new(0, 1);
        assert_eq!(velo_unique_dict_insert(dict, 7, tracked(4, &[]) as i64), 0);
        assert_eq!(velo_unique_dict_insert(dict, 7, tracked(5, &[]) as i64), 0);
        let owner = tracked(6, &[words.cast(), dict.cast(), ptr::null_mut()]);
        assert_eq!(velo_unique_check(owner), 1);
        assert_eq!(velo_unique_destroy(owner), 0);
        assert_eq!(velo_unique_destroy(ptr::null_mut()), 0);
    }
    DROPS.with(|log| assert_eq!(&*log.borrow(), &[1, 4, 6, 5, 2, 3]));
    assert_eq!(ops(), before);
}

#[test]
fn transfer_checks_shared_descendants_before_exclusive_destruction() {
    DROPS.with(|log| log.borrow_mut().clear());
    unsafe {
        let child = tracked(10, &[]);
        let words = velo_words_new(1);
        assert_eq!(velo_words_push(words, child as i64), 0);
        let dict = velo_dict_new(0, 1);
        assert_eq!(velo_dict_insert(dict, 7, words as i64), 0);
        let owner = tracked(11, &[dict.cast()]);
        assert_eq!(velo_arc_retain(child), 0);
        assert_eq!(velo_unique_check(owner), 0);
        assert_eq!(velo_arc_release(child), 0);
        assert_eq!(velo_unique_check(owner), 1);
        assert_eq!(velo_arc_retain(owner), 0);
        assert_eq!(velo_unique_check(owner), 0);
        assert_eq!(velo_arc_release(owner), 0);
        assert_eq!(velo_unique_check(owner), 1);
        let before = ops();
        assert_eq!(velo_unique_destroy(owner), 0);
        assert_eq!(ops(), before);
    }
    DROPS.with(|log| assert_eq!(&*log.borrow(), &[11, 10]));
}

#[test]
fn ordinary_arc_still_drops_only_after_the_last_alias() {
    DROPS.with(|log| log.borrow_mut().clear());
    let before = ops();
    unsafe {
        let child = tracked(7, &[]);
        let owner = tracked(8, &[child]);
        assert_eq!(velo_arc_retain(child), 0);
        assert_eq!(velo_arc_release(owner), 0);
        DROPS.with(|log| assert_eq!(&*log.borrow(), &[8]));
        assert_eq!(velo_arc_strong_count(child), 1);
        assert_eq!(velo_arc_release(child), 0);
        DROPS.with(|log| assert_eq!(&*log.borrow(), &[8, 7]));
    }
    assert!(ops() > before);
}
