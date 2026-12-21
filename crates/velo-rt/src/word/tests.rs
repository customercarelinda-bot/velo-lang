use super::*;

fn text(s: &str) -> *mut VeloStr {
    // SAFETY: 字节区间在调用期间有效，返回值拥有一份独立的副本。
    let p = unsafe { velo_str_new(s.as_ptr(), s.len()) };
    assert!(!p.is_null());
    p
}

#[test]
fn native_integer_parse_borrows_the_range_and_transfers_exactly_one_error() {
    let sample = "λ -9223372036854775808 ";
    let s = text(sample);
    let mut out = [31, 37];
    unsafe {
        for (lo, hi) in [(1, 2), (0, 1), (2, 1), (0, usize::MAX)] {
            assert_eq!(velo_str_try_parse_i64(s, lo, hi, out.as_mut_ptr()), 0);
            assert_eq!(out, [31, 37]);
        }
        assert_eq!(
            velo_str_try_parse_i64(s, 2, sample.len(), out.as_mut_ptr()),
            1
        );
        assert_eq!(out, [1, i64::MIN]);
        assert_eq!(
            velo_str_try_parse_i64(s, 0, sample.len(), out.as_mut_ptr()),
            1
        );
        assert_eq!(out[0], 0);
        let error = out[1] as *mut VeloStr;
        assert_eq!(
            (*error).as_str(),
            "invalid integer: invalid digit found in string"
        );
        assert_eq!(velo_arc_strong_count(error.cast()), 1);
        velo_arc_release(error.cast());
        assert_eq!(velo_arc_strong_count(s.cast()), 1);
        velo_arc_release(s.cast());
    }
}

#[test]
fn native_word_prefix_matches_both_owners_across_growth() {
    let mark = velo_region_enter();
    let heap = velo_words_filled(23, 3);
    let region = velo_region_words_filled(23, 3);
    // Each allocation stays live while inspecting the same slots as
    // native code. Pointers are reacquired after each possible growth.
    unsafe {
        for words in [heap, region] {
            assert!(!words.is_null());
            for n in 3..18 {
                let base = words.cast::<u8>();
                let addr = base.add(WORDS_BASE as usize).cast::<*mut i64>().read();
                let len = base.add(WORDS_LEN as usize).cast::<usize>().read();
                assert_eq!(len, n);
                assert_eq!(addr, velo_words_data(words));
                assert_eq!((addr as usize) % 64, 0);
                assert_eq!(addr.read(), 23);
                assert_eq!(velo_words_push(words, 7), 0);
            }
        }
        velo_arc_release(heap.cast());
        assert_eq!(velo_region_exit(mark), 0);
    }
}

#[test]
fn cursor_borrows_elements_and_exhaustion_is_stable() {
    let mut data = VeloVec::with_capacity(1);
    let value = text("retained").cast::<u8>();
    // SAFETY: the cursor owns one strong reference. The extra reference stays
    // live while we inspect the count before and after the snapshot is dropped.
    unsafe {
        assert_eq!(velo_arc_retain(value), 0);
        data.try_push(value as i64).unwrap();
        let it = WordIterator::new(Words {
            data: data.into(),
            refs: true,
        });
        assert_eq!(velo_iter_next(&it, ptr::null_mut()), -1);
        assert!(take_error().is_some());
        assert_eq!(it.remaining(), 1);
        let mut out = 0;
        assert_eq!(velo_iter_next(&it, &mut out), 0);
        assert_eq!(out, value as i64);
        assert_eq!(it.remaining(), 0);
        assert_eq!(velo_arc_strong_count(value), 2);
        out = 17;
        assert_eq!(velo_iter_next(&it, &mut out), 1);
        assert_eq!(velo_iter_next(&it, &mut out), 1);
        assert_eq!(out, 17);
        drop(it);
        assert_eq!(velo_arc_strong_count(value), 1);
        assert_eq!(velo_arc_release(value), 0);
    }
}

#[test]
fn reserve_once_for_a_full_comprehension_and_release_all_values() {
    unsafe {
        let seq = velo_words_with_capacity(1, 17);
        let dict = velo_dict_with_capacity(0, 1, 17);
        assert!(!seq.is_null() && !dict.is_null());
        let (vec_cap, map_cap) = ((*seq).data.capacity(), (*dict).data.capacity());
        assert!(vec_cap >= 17 && map_cap >= 17);
        let value = text("shared").cast();
        for i in 0..17 {
            assert_eq!(velo_arc_retain(value), 0);
            assert_eq!(velo_words_push(seq, value as i64), 0);
            assert_eq!(velo_arc_retain(value), 0);
            assert_eq!(velo_dict_insert(dict, i, value as i64), 0);
        }
        assert_eq!((*seq).data.capacity(), vec_cap);
        assert_eq!((*dict).data.capacity(), map_cap);
        assert_eq!(velo_arc_release(seq.cast()), 0);
        assert_eq!(velo_arc_release(dict.cast()), 0);
        assert_eq!(velo_arc_strong_count(value), 1);
        assert_eq!(velo_arc_release(value), 0);
    }
}

#[test]
fn fill_accepts_negative_counts_and_reservation_rejects_overflow() {
    unsafe {
        let empty = velo_words_filled(42, -99);
        assert_eq!(velo_words_len(empty), 0);
        assert_eq!(velo_arc_release(empty.cast()), 0);
        let xs = velo_words_filled(i64::MIN, 128);
        assert_eq!(velo_words_len(xs), 128);
        assert_eq!(velo_words_get(xs, 127), i64::MIN);
        assert_eq!(velo_arc_release(xs.cast()), 0);
        assert!(velo_dict_with_capacity(0, 0, usize::MAX).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Overflow);
        assert!(velo_words_with_capacity(0, usize::MAX).is_null());
        assert!(take_error().is_some());
    }
}

#[test]
fn dictionary_cursor_returns_owned_string_keys_and_borrowed_values() {
    unsafe {
        let d = velo_dict_with_capacity(1, 1, 2);
        let key = text("cursor");
        let val = text("borrowed");
        assert_eq!(velo_dict_insert(d, key as i64, val as i64), 0);
        let (mut cursor, mut k, mut v) = (0, 0, 0);
        assert_eq!(velo_dict_next(d, &mut cursor, &mut k, &mut v), 0);
        assert_eq!(velo_str_compare(key, k as *const VeloStr), 0);
        assert_eq!(velo_arc_strong_count(k as *mut u8), 1);
        assert_eq!(v, val as i64);
        assert_eq!(velo_arc_strong_count(val.cast()), 1);
        assert_eq!(velo_dict_next(d, &mut cursor, &mut k, &mut v), 1);
        assert_eq!(velo_arc_release(d.cast()), 0);
        assert_eq!(velo_str_compare(key, k as *const VeloStr), 0);
        assert_eq!(velo_arc_release(k as *mut u8), 0);
        assert_eq!(velo_arc_release(key.cast()), 0);
    }
}

#[test]
fn scalar_format_and_utf8_comparison() {
    unsafe {
        for (word, kind, expected) in [
            (-42, 0, "-42"),
            (-1, 1, "18446744073709551615"),
            (3.125f64.to_bits() as i64, 2, "3.125"),
            (0, 3, "false"),
            (1, 3, "true"),
            ('速' as i64, 4, "速"),
        ] {
            let formatted = velo_format_word(word, kind);
            assert!(!formatted.is_null());
            let copy = text(expected);
            assert_eq!(velo_str_compare(copy, formatted), 0);
            assert_eq!(velo_arc_release(copy.cast()), 0);
            assert_eq!(velo_arc_release(formatted.cast()), 0);
        }
        let a = text("闪");
        let b = text("闪电");
        assert_eq!(velo_str_compare(a, b), -1);
        assert_eq!(velo_str_compare(b, a), 1);
        assert_eq!(velo_arc_release(a.cast()), 0);
        assert_eq!(velo_arc_release(b.cast()), 0);
        assert!(velo_format_word(0xd800, 4).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        assert_eq!(velo_print_word(0, 99), ErrorKind::Invalid.code());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
    }
}

#[test]
fn scalar_words_preserve_bits_and_validate_output_before_pop() {
    unsafe {
        let v = velo_words_new(0);
        assert!(!v.is_null());
        for i in 0..257 {
            assert_eq!(velo_words_push(v, i64::MIN + i), 0);
        }
        assert_eq!(velo_words_get(v, 256), i64::MIN + 256);
        assert_eq!(velo_words_set(v, 256, i64::MAX), 0);
        assert_eq!(velo_words_get(v, 257), 0);
        assert_eq!(take_error().unwrap().kind, ErrorKind::Bounds);
        assert_eq!(velo_words_pop(v, ptr::null_mut()), -1);
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        assert_eq!(velo_words_len(v), 257);
        let mut out = 0;
        for i in (0..257).rev() {
            assert_eq!(velo_words_pop(v, &mut out), 0);
            assert_eq!(out, if i == 256 { i64::MAX } else { i64::MIN + i });
        }
        assert_eq!(velo_words_pop(v, &mut out), 1);
        assert_eq!(out, i64::MIN);
        assert_eq!(velo_words_len(v), 0);
        assert_eq!(velo_arc_release(v.cast()), 0);
    }
}

#[test]
fn reference_words_transfer_on_success_borrow_on_get_and_release_on_replace() {
    unsafe {
        let v = velo_words_new(1);
        assert!(!v.is_null());
        let a = text("a");
        let b = text("b");
        // 两个外部引用用于在替换、弹出和容器析构后检查引用计数。
        assert_eq!(velo_arc_retain(a.cast()), 0);
        assert_eq!(velo_words_push(v, a as i64), 0);
        assert_eq!(velo_words_get(v, 0), a as i64);
        assert_eq!(velo_arc_strong_count(a.cast()), 2);
        assert_eq!(velo_arc_retain(b.cast()), 0);
        assert_eq!(velo_words_set(v, 1, b as i64), ErrorKind::Bounds.code());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Bounds);
        assert_eq!(velo_arc_strong_count(b.cast()), 2);
        assert_eq!(velo_words_set(v, 0, b as i64), 0);
        assert_eq!(velo_arc_strong_count(a.cast()), 1);
        let mut out = 0;
        assert_eq!(velo_words_pop(v, &mut out), 0);
        assert_eq!(out, b as i64);
        assert_eq!(velo_arc_strong_count(b.cast()), 2);
        assert_eq!(velo_words_push(v, out), 0);
        assert_eq!(velo_arc_release(v.cast()), 0);
        assert_eq!(velo_arc_strong_count(b.cast()), 1);
        assert_eq!(velo_arc_release(a.cast()), 0);
        assert_eq!(velo_arc_release(b.cast()), 0);
    }
}

#[test]
fn dictionary_add_handles_extreme_words_and_copies_only_new_string_keys() {
    unsafe {
        let words = velo_dict_new(0, 0);
        for key in [0, i64::MAX, i64::MIN] {
            assert_eq!(velo_dict_add_i64(words, key, i64::MIN), 0);
            assert_eq!(velo_dict_add_i64(words, key, i64::MAX), 0);
            let mut out = 0;
            assert_eq!(velo_dict_get(words, key, &mut out), 0);
            assert_eq!(out, -1);
        }
        assert_eq!(velo_dict_len(words), 3);
        velo_arc_release(words.cast());
        let labels = velo_dict_new(1, 0);
        for name in [
            "",
            "键",
            "123456789012345678901234",
            "a name larger than the short inline string",
        ] {
            let key = text(name);
            assert_eq!(velo_dict_add_i64(labels, key as i64, 18), 0);
            assert_eq!(velo_arc_strong_count(key.cast()), 1);
            velo_arc_release(key.cast());
            let other = text(name);
            assert_eq!(velo_dict_add_i64(labels, other as i64, -20), 0);
            let mut out = 0;
            assert_eq!(velo_dict_get(labels, other as i64, &mut out), 0);
            assert_eq!(out, -2);
            assert_eq!(velo_arc_strong_count(other.cast()), 1);
            velo_arc_release(other.cast());
        }
        assert_eq!(velo_dict_len(labels), 4);
        assert_eq!(velo_dict_add_i64(labels, 0, 7), ErrorKind::Invalid.code());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        velo_arc_release(labels.cast());
    }
}

#[test]
fn dictionary_add_rejects_references_without_replacing_them() {
    unsafe {
        let d = velo_dict_new(0, 1);
        let payload = text("payload");
        assert_eq!(velo_dict_insert(d, 1, payload as i64), 0);
        for key in [1, 2] {
            assert_eq!(velo_dict_add_i64(d, key, 3), ErrorKind::Invalid.code());
            assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        }
        let mut out = 0;
        assert_eq!(velo_dict_len(d), 1);
        assert_eq!(velo_dict_get(d, 1, &mut out), 0);
        assert_eq!(out, payload as i64);
        assert_eq!(velo_arc_strong_count(payload.cast()), 1);
        velo_arc_release(d.cast());
    }
}

#[test]
fn dictionary_add_reports_signed_overflow() {
    const CHILD: &str = "VELO_DICT_ADD_OVERFLOW_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let d = velo_dict_new(0, 0);
        unsafe {
            assert_eq!(velo_dict_add_i64(d, 5, i64::MAX), 0);
            velo_dict_add_i64(d, 5, 1);
        }
        panic!("unexpected return after overflow");
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "word::tests::dictionary_add_reports_signed_overflow",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(101), "{stderr}");
    assert!(
        stderr.contains("Velo Panic (-10): integer overflow"),
        "{stderr}"
    );
}

#[test]
fn dictionary_scalar_keys_and_values_use_all_bits() {
    unsafe {
        let d = velo_dict_new(0, 0);
        assert!(!d.is_null());
        for key in [0, -1, 1 << 32, i64::MIN] {
            assert_eq!(velo_dict_insert(d, key, !key), 0);
        }
        assert_eq!(velo_dict_len(d), 4);
        for key in [0, -1, 1 << 32, i64::MIN] {
            let mut out = 0;
            assert_eq!(velo_dict_get(d, key, &mut out), 0);
            assert_eq!(out, !key);
        }
        let mut out = 7;
        assert_eq!(velo_dict_get(d, 42, &mut out), 1);
        assert_eq!(out, 7);
        assert_eq!(velo_dict_get(d, 0, ptr::null_mut()), -1);
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        assert_eq!(velo_arc_release(d.cast()), 0);
    }
}

#[test]
fn text_dictionary_copies_the_key_and_owns_only_the_current_value() {
    unsafe {
        let d = velo_dict_new(1, 1);
        assert!(!d.is_null());
        let name = "一段超过短字符串内联容量的字典键";
        let key = text(name);
        let a = text("old");
        let b = text("new");
        assert_eq!(velo_arc_retain(a.cast()), 0);
        assert_eq!(velo_dict_insert(d, key as i64, a as i64), 0);
        assert_eq!(velo_arc_strong_count(key.cast()), 1);
        assert_eq!(velo_str_push_str(key, key), 0);
        assert_eq!(velo_arc_release(key.cast()), 0);
        let copy = text(name);
        let mut out = 0;
        assert_eq!(velo_dict_get(d, copy as i64, &mut out), 0);
        assert_eq!(out, a as i64);
        assert_eq!(velo_arc_strong_count(a.cast()), 2);
        assert_eq!(velo_arc_retain(b.cast()), 0);
        assert_eq!(velo_dict_insert(d, copy as i64, b as i64), 0);
        assert_eq!(velo_dict_len(d), 1);
        assert_eq!(velo_arc_strong_count(a.cast()), 1);
        assert_eq!(velo_dict_get(d, copy as i64, &mut out), 0);
        assert_eq!(out, b as i64);
        assert_eq!(velo_arc_strong_count(b.cast()), 2);
        assert_eq!(velo_arc_release(copy.cast()), 0);
        assert_eq!(velo_arc_release(d.cast()), 0);
        assert_eq!(velo_arc_strong_count(b.cast()), 1);
        assert_eq!(velo_arc_release(a.cast()), 0);
        assert_eq!(velo_arc_release(b.cast()), 0);
    }
}

#[test]
fn nested_record_releases_each_live_slot_including_shared_references() {
    unsafe {
        // 尾部偏移表不要求对齐。载荷内的指针槽总是 8 字节对齐。
        let child = velo_record_new(9, 0u32.to_ne_bytes().as_ptr(), 1);
        let offsets = [0u32, 8, 16];
        let parent = velo_record_new(25, offsets.as_ptr().cast(), offsets.len());
        assert!(!child.is_null() && !parent.is_null());
        assert_eq!(parent.cast::<u64>().read(), 25);
        assert_eq!(parent.add(8).cast::<u64>().read(), 3);
        assert_eq!(std::slice::from_raw_parts(parent.add(16), 25), &[0; 25]);
        let shared = text("shared");
        assert_eq!(velo_arc_retain(shared.cast()), 0);
        child.add(16).cast::<*mut VeloStr>().write(shared);
        parent.add(16).cast::<*mut u8>().write(child);
        assert_eq!(velo_arc_retain(shared.cast()), 0);
        parent.add(24).cast::<*mut VeloStr>().write(shared);
        // 未写入的第三个槽保留空指针。
        assert_eq!(velo_arc_strong_count(shared.cast()), 3);
        assert_eq!(velo_arc_release(parent), 0);
        assert_eq!(velo_arc_strong_count(shared.cast()), 1);
        assert_eq!(velo_arc_release(shared.cast()), 0);
    }
}

#[test]
fn record_rejects_invalid_offsets_and_size_overflow() {
    unsafe {
        for offset in [1u32, 16] {
            assert!(velo_record_new(16, offset.to_ne_bytes().as_ptr(), 1).is_null());
            assert_eq!(take_error().unwrap().kind, ErrorKind::Bounds);
        }
        assert!(velo_record_new(usize::MAX, ptr::null(), 0).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Overflow);
    }
}

#[test]
fn record_user_destructor_is_taken_once_and_precedes_field_release() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn destroy(slot: i64) -> i64 {
        unsafe {
            let record = *(slot as *const *mut u8);
            let child = record.add(16).cast::<*mut u8>().read();
            if velo_arc_strong_count(record) == 1 && velo_arc_strong_count(child) == 2 {
                // 模拟读取 self 时产生的短期强引用。
                velo_arc_retain(record);
                velo_arc_release(record);
                CALLS.fetch_add(1, Ordering::Relaxed);
            }
        }
        0
    }
    unsafe {
        assert_eq!(velo_record_begin_drop(std::ptr::null_mut()), 0);
        for direct in [true, false] {
            let child = velo_record_new(8, std::ptr::null(), 0);
            let mut record =
                velo_record_new_with_drop(8, 0u32.to_ne_bytes().as_ptr(), 1, Some(destroy));
            assert!(!child.is_null() && !record.is_null());
            velo_arc_retain(child);
            record.add(16).cast::<*mut u8>().write(child);
            velo_arc_retain(record);
            assert_eq!(velo_record_begin_drop(record), 0);
            velo_arc_release(record);
            if direct {
                assert_eq!(velo_record_begin_drop(record), 1);
                assert_eq!(velo_record_begin_drop(record), 0);
                destroy((&raw mut record) as i64);
            }
            assert_eq!(velo_arc_release(record), 0);
            assert_eq!(velo_arc_strong_count(child), 1);
            velo_arc_release(child);
        }
        assert_eq!(CALLS.load(Ordering::Relaxed), 2);
    }
}

#[test]
fn simd_slots_borrow_scalar_data_and_fallback_rounds_once() {
    unsafe {
        let words = velo_words_filled(5, 8);
        let ptr = velo_words_data(words);
        assert!(!ptr.is_null());
        ptr.add(7).write(99);
        assert_eq!(velo_words_get(words, 7), 99);
        assert_eq!(velo_arc_release(words.cast()), 0);
        let refs = velo_words_new(1);
        assert!(velo_words_data(refs).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Bounds);
        assert_eq!(velo_arc_release(refs.cast()), 0);
    }
    let a = 1.0 + f64::EPSILON;
    let b = 1.0 - f64::EPSILON;
    let [x, y, z] = [a, b, -1.0].map(|x| x.to_bits() as i64);
    assert_eq!(
        velo_fma_f64(x, y, z),
        (-f64::EPSILON.powi(2)).to_bits() as i64
    );
    let [x, y, z] = [1.0 + f32::EPSILON, 1.0 - f32::EPSILON, -1.0].map(|x| x.to_bits() as i64);
    assert_eq!(
        velo_fma_f32(x, y, z),
        (-f32::EPSILON.powi(2)).to_bits() as i64
    );
}
