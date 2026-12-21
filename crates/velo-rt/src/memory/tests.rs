use super::*;
use std::sync::{Arc, atomic::Ordering::SeqCst};

#[test]
fn raw_resize_preserves_the_prefix_and_alignment() {
    unsafe {
        let p = velo_alloc(33, 256);
        assert!(!p.is_null());
        assert_eq!(p.align_offset(256), 0);
        p.write_bytes(0xab, 33);
        let q = velo_realloc(p, 33, 4096, 256);
        assert!(!q.is_null());
        assert_eq!(q.align_offset(256), 0);
        assert_eq!(std::slice::from_raw_parts(q, 33), &[0xab; 33]);
        let failed = velo_realloc(q, 4096, usize::MAX, 256);
        assert!(failed.is_null());
        assert_eq!(crate::take_error().unwrap().kind, ErrorKind::Overflow);
        assert_eq!(q.read(), 0xab);
        assert_eq!(velo_dealloc(q, 4096, 256), 0);
        assert_eq!(velo_dealloc(ptr::null_mut(), 0, 0), 0);
    }
}

#[test]
fn invalid_alignment_and_unrepresentable_size_report_errors() {
    for align in [0, 3, 5, 31] {
        assert!(velo_alloc(10, align).is_null());
        assert_eq!(crate::take_error().unwrap().kind, ErrorKind::Invalid);
    }
    unsafe {
        assert!(velo_arc_alloc(isize::MAX as usize, 16, None).is_null());
        assert_eq!(crate::take_error().unwrap().kind, ErrorKind::Overflow);
        assert_eq!(velo_arc_retain(ptr::null_mut()), 0);
        assert_eq!(velo_arc_release(ptr::null_mut()), 0);
        assert_eq!(velo_arc_strong_count(ptr::null_mut()), 0);
    }
}

#[test]
fn aligned_arc_handles_zero_size_and_overaligned_payloads() {
    for size in [0, 1, 17, 129] {
        for align in [1, 2, 8, 64, 4096] {
            unsafe {
                let p = velo_arc_alloc(size, align, None);
                assert!(!p.is_null());
                assert_eq!(p.align_offset(align), 0);
                p.write_bytes(0x55, size);
                assert_eq!(velo_arc_strong_count(p), 1);
                assert_eq!(velo_arc_retain(p), 0);
                assert_eq!(velo_arc_strong_count(p), 2);
                assert_eq!(velo_arc_release(p), 0);
                assert_eq!(velo_arc_release(p), 0);
            }
        }
    }
}

#[test]
fn last_release_runs_generated_destructor_including_children() {
    struct Outer {
        child: *mut u8,
        calls: Arc<AtomicUsize>,
    }
    unsafe extern "C" fn destroy(p: *mut u8) {
        let outer = unsafe { p.cast::<Outer>().read() };
        unsafe { velo_arc_release(outer.child) };
        outer.calls.fetch_add(1, SeqCst);
    }
    let count = Arc::new(AtomicUsize::new(0));
    let child = Arc::new(5);
    unsafe {
        let p = velo_arc_alloc(size_of::<Outer>(), align_of::<Outer>(), Some(destroy));
        assert!(!p.is_null());
        p.cast::<Outer>().write(Outer {
            child: owned(child.clone()).unwrap().cast(),
            calls: count.clone(),
        });
        velo_arc_retain(p);
        velo_arc_release(p);
        assert_eq!(count.load(SeqCst), 0);
        assert_eq!(Arc::strong_count(&child), 2);
        velo_arc_release(p);
    }
    assert_eq!(count.load(SeqCst), 1);
    assert_eq!(Arc::strong_count(&child), 1);
}

#[test]
fn concurrent_retain_release_keeps_the_payload_alive() {
    struct Shared(*mut u8);
    // SAFETY: 只对头作原子操作；初始强引用在 scope 退出后才释放。
    unsafe impl Sync for Shared {}
    impl Shared {
        fn stress(&self) {
            for _ in 0..10_000 {
                unsafe {
                    assert_eq!(velo_arc_retain(self.0), 0);
                    assert!(velo_arc_strong_count(self.0) >= 2);
                    assert_eq!(velo_arc_release(self.0), 0);
                }
            }
        }
    }
    let token = Arc::new(());
    let shared = Shared(owned(token.clone()).unwrap().cast());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| shared.stress());
        }
    });
    unsafe {
        assert_eq!(velo_arc_strong_count(shared.0), 1);
        assert_eq!(velo_arc_release(shared.0), 0);
    }
    assert_eq!(Arc::strong_count(&token), 1);
}

#[test]
fn count_overflow_is_not_allowed_to_wrap() {
    unsafe {
        let p = velo_arc_alloc(1, 1, None);
        let h = header(p);
        h.strong.store(isize::MAX as usize, Relaxed);
        assert_eq!(velo_arc_retain(p), ErrorKind::Overflow.code());
        assert_eq!(velo_arc_strong_count(p), isize::MAX as usize);
        h.strong.store(1, Relaxed);
        velo_arc_release(p);
        crate::velo_error_clear();
    }
}

#[test]
fn a_rust_drop_panic_is_caught_before_crossing_the_abi() {
    struct Fails;
    impl Drop for Fails {
        fn drop(&mut self) {
            panic!("destructor failed")
        }
    }
    let p = owned(Fails).unwrap();
    assert_eq!(
        unsafe { velo_arc_release(p.cast()) },
        ErrorKind::Panic.code()
    );
    assert_eq!(crate::take_error().unwrap().message, "destructor failed");
}

#[test]
fn arena_stable_addresses_alignment_and_reserved_limit() {
    let mut arena = Arena::new(256, 8192).unwrap();
    let mut blocks = vec![];
    for i in 0..48u8 {
        let align = 1usize << (i % 7);
        let p = arena.alloc(31, align).unwrap().as_ptr();
        assert_eq!(p.align_offset(align), 0);
        unsafe { p.write_bytes(i, 31) };
        blocks.push(p);
    }
    for (i, p) in blocks.iter().enumerate() {
        assert_eq!(
            unsafe { std::slice::from_raw_parts(*p, 31) },
            &[i as u8; 31]
        );
    }
    let used = arena.used();
    assert!(used >= 31 * 48 && used <= arena.reserved());
    assert!(arena.reserved() <= 8192);
    assert_eq!(
        arena.alloc(8192, 1).unwrap_err().kind,
        ErrorKind::Allocation
    );
    assert_eq!(arena.used(), used);
    arena.reset();
    assert_eq!((arena.used(), arena.reserved()), (0, 256));
    arena.alloc(8192, 128).unwrap();
    assert_eq!(arena.reserved(), 8192);
    arena.reset();
    assert_eq!(arena.reserved(), 0);
}

#[test]
fn arena_reuses_small_blocks_and_rejects_bad_requests() {
    assert!(Arena::new(0, 1024).is_err());
    assert!(Arena::new(2048, 1024).is_err());
    unsafe {
        let a = velo_arena_new(128, 128);
        let p = velo_arena_alloc(a, 0, 1);
        assert!(!p.is_null());
        assert_ne!(p, velo_arena_alloc(a, 0, 1));
        assert_eq!(velo_arena_used(a), 2);
        assert!(velo_arena_alloc(a, 17, 3).is_null());
        assert_eq!(crate::take_error().unwrap().kind, ErrorKind::Invalid);
        assert_eq!(velo_arena_reset(a), 0);
        assert_eq!(velo_arena_alloc(a, 128, 1), p);
        assert_eq!(velo_arc_release(a.cast()), 0);
    }
}
