//! 单独的测试二进制只有一个用例。只在这里给进程安装计数分配器，发行库没有计数开销。
//! 统计实际未释放的 Rust 分配，而不仅仅是 ARC 引用计数。
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};
use velo_rt::*;

struct Counting;
#[global_allocator]
static GLOBAL: Counting = Counting;
static BLOCKS: AtomicIsize = AtomicIsize::new(0);
static BYTES: AtomicIsize = AtomicIsize::new(0);
static ALLOCATIONS: AtomicIsize = AtomicIsize::new(0);

// SAFETY: 所有布局和指针原样转发，计数只做不分配内存的原子操作。
// 默认 realloc 通过这里的 alloc 和 dealloc 执行，失败时旧块保持有效。
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            ALLOCATIONS.fetch_add(1, SeqCst);
            BLOCKS.fetch_add(1, SeqCst);
            BYTES.fetch_add(layout.size() as isize, SeqCst);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        BLOCKS.fetch_sub(1, SeqCst);
        BYTES.fetch_sub(layout.size() as isize, SeqCst);
    }
}

fn outstanding() -> (isize, isize) {
    (BLOCKS.load(SeqCst), BYTES.load(SeqCst))
}

fn region_session() {
    let mark = velo_region_enter();
    let words = velo_region_words_new(0);
    assert!(mark > 0 && !words.is_null());
    // SAFETY: both marks are active on this thread. The inner scope owns
    // scratch storage only, and every pointer is dead before its mark exits.
    unsafe {
        for i in 0..16_384 {
            assert_eq!(velo_words_push(words, i), 0);
            assert!(!velo_region_alloc(32, 8).is_null());
        }
        let inner = velo_region_enter();
        assert!(!velo_region_words_filled(0, 64_000).is_null());
        assert_eq!(velo_region_exit(inner), 0);
        assert_eq!(velo_words_get(words, 16_383), 16_383);
        assert_eq!(velo_region_exit(mark), 0);
    }
}

fn region_and_unique_storage_is_reclaimed() {
    // A worker owns its TLS blocks. Repeating the same allocation stream at
    // the high-water mark must not allocate another chunk or vector buffer.
    let worker = || {
        std::thread::spawn(|| {
            region_session();
            let held = outstanding();
            let allocs = ALLOCATIONS.load(SeqCst);
            for _ in 0..8 {
                region_session();
            }
            assert_eq!(outstanding(), held);
            assert_eq!(ALLOCATIONS.load(SeqCst), allocs);
        })
        .join()
        .unwrap()
    };
    worker();
    clear_thread_cache();
    let before = outstanding();
    worker();
    assert_eq!(
        outstanding(),
        before,
        "region buffers survived TLS teardown"
    );
    // SAFETY: each scalar string belongs to exactly one vector slot. The
    // runtime disposes the owned tree directly and recycles the heap blocks.
    unsafe {
        let v = velo_words_new(1);
        for i in 0..256 {
            let text = velo_format_word(i, 0);
            assert!(!text.is_null());
            assert_eq!(velo_words_push(v, text as i64), 0);
        }
        assert_eq!(velo_unique_check(v.cast()), 1);
        assert_eq!(velo_unique_destroy(v.cast()), 0);
    }
    clear_thread_cache();
    assert_eq!(
        outstanding(),
        before,
        "unique destruction leaked child allocations"
    );
}

fn hot_paths_allocate_nothing_after_initialization() {
    // Include a key longer than the inline string representation. Retaining
    // an existing key must not allocate even when the bytes come from a new buffer.
    let key = b"game/level/desert/enemy/chasing";
    unsafe {
        let first = velo_str_intern(key.as_ptr(), key.len());
        assert!(!first.is_null());
        let copied = key.to_vec();
        let warm = ALLOCATIONS.load(SeqCst);
        for _ in 0..100_000 {
            let value = velo_str_intern(copied.as_ptr(), copied.len());
            assert_eq!(value, first);
            assert_eq!(velo_arc_release(value.cast()), 0);
        }
        assert_eq!(warm, ALLOCATIONS.load(SeqCst));
        assert_eq!(velo_arc_release(first.cast()), 0);
    }
    // Integer tokens span multiple full 64 KiB pages even before the long stream.
    let data = format!(
        "-{}9223372036854775808 18446744073709551615 {}",
        "0".repeat(2 * 65536),
        "-12345678 ".repeat(20_000)
    );
    let mut input = VeloScanner::new(data.as_bytes());
    let mut output = VeloWriter::new(std::io::sink());
    let start = ALLOCATIONS.load(SeqCst);
    assert_eq!(input.read_i64().unwrap(), Some(i64::MIN));
    assert_eq!(input.read_u64().unwrap(), Some(u64::MAX));
    for _ in 0..20_000 {
        let x = input.read_i64().unwrap().unwrap();
        assert_eq!(x, -12345678);
        output.writeln_i64(x).unwrap();
    }
    assert_eq!(input.read_i64().unwrap(), None);
    output.flush().unwrap();
    assert_eq!(ALLOCATIONS.load(SeqCst), start);

    clear_thread_cache();
    let before = outstanding();
    // SAFETY: one exclusive initialized payload per iteration, released exactly once.
    unsafe {
        let first = velo_arc_alloc(16, align_of::<ArcHeader>(), None);
        assert!(!first.is_null());
        first.write_bytes(0, 16);
        assert_eq!(velo_arc_release(first), 0);
        let warm = ALLOCATIONS.load(SeqCst);
        for _ in 0..10_000 {
            let p = velo_arc_alloc(16, align_of::<ArcHeader>(), None);
            assert_eq!(p, first);
            p.write_bytes(0, 16);
            assert_eq!(velo_arc_release(p), 0);
        }
        assert_eq!(ALLOCATIONS.load(SeqCst), warm);
    }
    clear_thread_cache();
    assert_eq!(outstanding(), before);
}

unsafe extern "C" fn increment(input: i64, out: *mut i64) -> i32 {
    unsafe { out.write(input + 1) };
    0
}

/// 一棵由记录、字典、向量和字符串构成的对象图，含共享的向量和被替换的值。
fn word_session() {
    // SAFETY: 每次插入接管一个强引用。两个父节点共享同一个向量，写入第二个
    // 槽前先增加计数。所有内部边均由根节点的递归析构负责释放。
    unsafe {
        let words = velo_words_new(1);
        let dict = velo_dict_new(1, 1);
        let key_bytes = b"long-text-key-to-exercise-owned-dictionary-storage";
        let key = velo_str_new(key_bytes.as_ptr(), key_bytes.len());
        assert!(!words.is_null() && !dict.is_null() && !key.is_null());
        for i in 0..32 {
            let value = velo_format_word(i, 0);
            assert!(!value.is_null());
            assert_eq!(velo_words_push(words, value as i64), 0);
        }
        let replacement = velo_format_word(-1, 0);
        assert!(!replacement.is_null());
        assert_eq!(velo_words_set(words, 0, replacement as i64), 0);
        let mut last = 0;
        assert_eq!(velo_words_pop(words, &mut last), 0);
        assert_eq!(velo_dict_insert(dict, key as i64, last), 0);
        assert_eq!(velo_arc_retain(words.cast()), 0);
        assert_eq!(velo_dict_insert(dict, key as i64, words as i64), 0);
        let mut borrowed = 0;
        assert_eq!(velo_dict_get(dict, key as i64, &mut borrowed), 0);
        assert_eq!(borrowed, words as i64);
        assert_eq!(velo_arc_strong_count(words.cast()), 2);
        assert_eq!(velo_arc_release(key.cast()), 0);

        let offsets = [0u32, 8];
        let child = velo_record_new(8, offsets.as_ptr().cast(), 1);
        let root = velo_record_new(17, offsets.as_ptr().cast(), 2);
        assert!(!child.is_null() && !root.is_null());
        child.add(16).cast::<*mut Dictionary>().write(dict);
        root.add(16).cast::<*mut u8>().write(child);
        root.add(24).cast::<*mut Words>().write(words);
        assert_eq!(velo_arc_release(root), 0);
    }
    assert_eq!(velo_error_code(), 0);
}

fn round() {
    let pool = velo_pool_new(2);
    let channel = velo_channel_new(1);
    let lock = velo_mutex_new(0);
    assert!(!pool.is_null() && !channel.is_null() && !lock.is_null());
    // SAFETY: 每个指针的来源、类型与释放配对都在本作用域内，退出前等待线程。
    unsafe {
        for i in 0..32 {
            let arena = velo_arena_new(512, 64 * 1024);
            let vector = velo_vec_new(0);
            let heap = velo_heap_new(1);
            let map = velo_map_new();
            let text_map = velo_map_str_f64_new();
            let text = velo_str_new(b"Velo".as_ptr(), 4);
            let name = velo_str_concat(text, text);
            assert!(!text.is_null() && !name.is_null());
            assert_eq!(velo_map_str_f64_insert(text_map, name, 1.5), 0);
            assert_eq!(velo_arc_retain(name.cast()), 0);
            assert_eq!(velo_arc_release(name.cast()), 0);
            for n in 0..96 {
                assert_eq!(velo_vec_push(vector, n), 0);
                assert_eq!(velo_map_insert(map, n, i), 0);
                assert_eq!(velo_heap_push(heap, n), 0);
                assert!(!velo_arena_alloc(arena, 127, 32).is_null());
            }
            let mut out = 0;
            assert_eq!(
                velo_vec_get(vector, 100, &mut out),
                ErrorKind::Bounds.code()
            );
            velo_error_clear();
            assert_eq!(velo_arena_reset(arena), 0);
            let task = velo_spawn(pool, Some(increment), i);
            assert_eq!(velo_task_join(task, &mut out), 0);
            assert_eq!(velo_channel_send(channel, out), 0);
            assert_eq!(velo_channel_recv(channel, &mut out), 0);
            assert_eq!(out, i + 1);
            for handle in [
                arena.cast(),
                vector.cast(),
                heap.cast(),
                map.cast(),
                text_map.cast(),
                text.cast(),
                name.cast(),
                task.cast(),
            ] {
                assert_eq!(velo_arc_release(handle), 0);
            }
        }
        assert_eq!(velo_pool_shutdown(pool), 0);
        assert_eq!(velo_channel_close(channel), 0);
        for handle in [pool.cast(), channel.cast(), lock.cast()] {
            assert_eq!(velo_arc_release(handle), 0);
        }
    }
    assert_eq!(velo_error_code(), 0);
}

#[test]
fn repeated_runtime_sessions_release_every_allocation() {
    hot_paths_allocate_nothing_after_initialization();
    region_and_unique_storage_is_reclaimed();
    round(); // 初始化 std 的一次性状态，包含线程、哈希种子和 TLS。
    word_session();
    let before = outstanding();
    let probe = velo_vec_new(512);
    assert!(!probe.is_null());
    let during = outstanding();
    assert!(during.0 > before.0 && during.1 >= before.1 + 4096);
    unsafe {
        assert_eq!(velo_arc_release(probe.cast()), 0);
    }
    assert_eq!(outstanding(), before);
    for _ in 0..8 {
        word_session();
        assert_eq!(outstanding(), before, "SSA runtime leaked blocks or bytes");
        round();
        assert_eq!(
            outstanding(),
            before,
            "runtime left blocks or bytes allocated"
        );
    }
    assert_eq!(velo_audit_finish(), 0);
}
