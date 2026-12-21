use super::*;
use crate::{take_error, velo_arc_release};
use std::{
    cell::Cell,
    collections::BTreeMap,
    hash::{Hash, Hasher},
    mem::MaybeUninit,
    ptr::{null, null_mut},
    rc::Rc,
};

#[test]
fn vector_starts_empty_and_doubles_only_when_full() {
    let mut v = VeloVec::new();
    assert!(v.is_empty());
    assert_eq!(v.capacity(), 0);
    assert_eq!(v.pop(), None);
    for n in 0..4097 {
        let full = v.len() == v.capacity();
        let before = v.capacity();
        v.push(n);
        assert_eq!(
            v.capacity(),
            if full { (before * 2).max(4) } else { before }
        );
    }
    let retained = v.capacity();
    for n in (0..4097).rev() {
        assert_eq!(v.pop(), Some(n));
    }
    assert_eq!(v.capacity(), retained);
}

#[test]
fn vector_requested_capacity_is_honored_and_data_is_contiguous() {
    let mut v = VeloVec::with_capacity(3);
    for i in 0..4 {
        v.push(i);
    }
    assert_eq!(v.capacity(), 6);
    v[1] = 17;
    let view = v.slice(1, 3).unwrap();
    assert_eq!(view, &[17, 2]);
    assert_eq!(view.as_ptr(), &v[1]);
    assert_eq!(v.slice(4, 4), Some(&[][..]));
    assert_eq!(v.slice(4, 3), None);
    assert_eq!(v.slice(0, usize::MAX), None);
    assert_eq!(v.into_iter().sum::<i32>(), 22);
}

#[test]
fn vector_storage_aligns_payloads_across_growth_and_partial_consumption() {
    #[repr(align(128))]
    #[derive(Clone, Copy)]
    struct OverAligned(u64);
    let mut aligned = VeloVec::with_capacity(1);
    let mut words = VeloVec::with_capacity(3);
    for i in 0u64..4097 {
        aligned.push(OverAligned(i));
        words.push(i);
        assert_eq!(aligned.as_ptr() as usize % 128, 0);
        assert_eq!(words.as_ptr() as usize % 64, 0);
    }
    assert!(aligned.iter().zip(words.iter()).all(|(a, b)| a.0 == *b));
    let dropped = Rc::new(Cell::new(0));
    let mut owned = VeloVec::new();
    for i in 0..16 {
        owned.push(Witness(i, dropped.clone()));
    }
    let mut it = owned.into_iter();
    assert_eq!(it.next().unwrap().0, 0);
    assert_eq!(it.next_back().unwrap().0, 15);
    assert_eq!(it.len(), 14);
    assert_eq!(dropped.get(), 2);
    drop(it);
    assert_eq!(dropped.get(), 16);
}

#[test]
fn vector_handles_zero_sized_values_and_impossible_capacities() {
    let mut v = VeloVec::default();
    for _ in 0..30 {
        v.push(());
    }
    assert_eq!(v.len(), 30);
    v.clear();
    assert!(v.is_empty());
    assert!(VeloVec::<u64>::try_with_capacity(usize::MAX).is_err());
}

#[derive(PartialEq, Eq)]
struct Collision(usize);
impl Hash for Collision {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u8(0);
    }
}

#[test]
fn constant_hash_deletion_preserves_remaining_keys() {
    let mut map = VeloMap::new();
    assert_eq!(map.remove(&Collision(0)), None);
    for n in 0..200 {
        assert_eq!(map.insert(Collision(n), n), None);
    }
    for n in (0..200).step_by(3) {
        assert_eq!(map.remove(&Collision(n)), Some(n));
    }
    for n in 0..200 {
        assert_eq!(map.get(&Collision(n)).copied(), (n % 3 != 0).then_some(n));
    }
    for n in (0..200).step_by(3) {
        assert_eq!(map.insert(Collision(n), n), None);
    }
    for n in (0..200).rev() {
        assert_eq!(map.remove(&Collision(n)), Some(n));
    }
    assert!(map.is_empty());
}

#[test]
fn overwrites_do_not_trigger_growth() {
    let mut map = VeloMap::default();
    map.insert(1, 1);
    let capacity = map.capacity();
    for k in 2..=capacity {
        map.insert(k, k);
    }
    for k in 1..=capacity {
        assert_eq!(map.insert(k, k * 2), Some(k));
    }
    assert_eq!(map.len(), capacity);
    assert_eq!(map.capacity(), capacity);
    map.insert(0, 0);
    assert_eq!(map.capacity(), capacity * 2);
    for k in 1..=capacity {
        map.remove(&k);
    }
    assert_eq!(map.capacity(), capacity);
    assert_eq!(map.get(&0), Some(&0));
}

#[test]
fn mixed_operations_match_an_independent_tree_map() {
    let mut map = VeloMap::new();
    let mut reference = BTreeMap::new();
    let mut state = 0x721d_b063_f5a9_203bu64;
    for step in 0..25_000 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let key = (state >> 32) % 2048;
        match state % 4 {
            0 => assert_eq!(map.remove(&key), reference.remove(&key)),
            1 => assert_eq!(map.get(&key), reference.get(&key)),
            _ => assert_eq!(map.insert(key, step), reference.insert(key, step)),
        }
        assert_eq!(map.len(), reference.len());
    }
    for (k, v) in map.clone().iter() {
        assert_eq!(reference.get(k), Some(v));
    }
}

#[test]
fn set_collisions_and_tombstone_churn_keep_a_terminating_empty_group() {
    let mut set = VeloSet::try_with_capacity(64).unwrap();
    for n in 0..64 {
        assert!(set.insert(Collision(n)));
    }
    for n in 0..4096 {
        assert!(set.remove(&Collision(n)));
        assert!(!set.contains(&Collision(n)));
        assert!(!set.insert(Collision(n + 63)));
        assert!(set.insert(Collision(n + 64)));
    }
    assert_eq!(set.len(), 64);
    assert_eq!(
        set.iter().map(|c| c.0).sum::<usize>(),
        (4096..4160).sum::<usize>()
    );
    let mut words = VeloSet::new();
    for i in 0u64..32768 {
        assert!(words.insert(i << 24));
        if i >= 127 {
            assert!(words.remove(&((i - 127) << 24)));
        }
    }
    assert_eq!(words.len(), 127);
}

#[test]
fn inline_text_owns_twenty_four_utf8_bytes_then_spills_and_hashes_by_content() {
    let mut short = VeloStr::from("界界界界").concat("界界界界");
    let start = std::ptr::addr_of!(short) as usize;
    let data = short.as_ptr() as usize;
    assert_eq!(short.len(), 24);
    assert!(short.is_inline());
    assert!(start <= data && data + 24 <= start + std::mem::size_of::<VeloStr>());
    let mut map = VeloMap::new();
    let prior = VeloStr::from(short.to_string());
    map.insert(prior, 1);
    assert_eq!(map.get(&short), Some(&1));
    short.push_str("!");
    assert_eq!(short.len(), 25);
    assert!(!short.is_inline());
    assert!(short.slice(0, 24).unwrap().is_inline());
    assert_eq!(short.as_str(), "界界界界界界界界!");
    assert!(VeloStr::from_utf8(&[0; 24]).unwrap().is_inline());
}

#[test]
fn owned_utf8_keys_can_be_queried_by_borrow() {
    let mut map = VeloMap::new();
    map.insert(VeloStr::from("语言"), 9.5);
    *map.get_mut("语言").unwrap() += 1.5;
    assert_eq!(map.get("语言"), Some(&11.0));
    assert_eq!(map.get("语"), None);
    assert_eq!(map.remove("语言"), Some(11.0));
}

#[test]
fn both_heap_orders_preserve_duplicates_and_extremes() {
    let mut expected = vec![i64::MAX, 0, i64::MIN, -1, -1, 1, 0];
    expected.extend((0..384).map(|n| n * 119 % 113));
    let mut small = VeloHeap::min();
    let mut large = VeloHeap::max();
    for &n in &expected {
        small.push(n);
        large.push(n);
    }
    expected.sort_unstable();
    assert_eq!(small.peek(), Some(&i64::MIN));
    assert_eq!(large.peek(), Some(&i64::MAX));
    for (&a, &b) in expected.iter().zip(expected.iter().rev()) {
        assert_eq!(small.pop(), Some(a));
        assert_eq!(large.pop(), Some(b));
    }
    assert!(small.is_empty());
    assert_eq!(large.pop(), None);
}

#[test]
fn heap_handles_interleaved_push_and_pop_of_owned_strings() {
    let mut heap = VeloHeap::min();
    heap.push(VeloStr::from("z"));
    heap.push(VeloStr::from("b"));
    assert_eq!(heap.pop().unwrap().as_str(), "b");
    heap.push(VeloStr::from("a"));
    assert_eq!(heap.pop().unwrap().as_str(), "a");
    assert_eq!(heap.pop().unwrap().as_str(), "z");
    assert!(heap.is_empty());
}

#[test]
fn text_slices_validate_bytes_and_are_independent_owned_values() {
    let source = String::from("a狐🦀\0");
    let original = source.as_ptr();
    let text = VeloStr::from(source);
    assert_eq!(original, text.as_ptr());
    assert_eq!(text.len(), 9);
    let part = text.slice(1, 8).unwrap();
    assert_eq!(text.slice(8, 8).unwrap().as_str(), "");
    for (start, end) in [(0, 2), (4, 3), (0, 10), (5, 8)] {
        assert_eq!(text.slice(start, end).unwrap_err().kind, ErrorKind::Bounds);
    }
    drop(text);
    assert_eq!(part.as_str(), "狐🦀");
}

#[test]
fn invalid_utf8_is_rejected() {
    for invalid in [&[0x80][..], &[0xc0, 0x80], &[0xe0, 0xa0], &[0xff]] {
        assert_eq!(
            VeloStr::from_utf8(invalid).unwrap_err().kind,
            ErrorKind::Utf8
        );
    }
}

#[test]
fn append_reuses_reserved_space_and_concat_keeps_inputs() {
    let mut s = VeloStr::from(String::with_capacity(128));
    let storage = s.as_ptr();
    for _ in 0..20 {
        s.try_push_str("猫").unwrap();
    }
    assert_eq!(s.as_ptr(), storage);
    let other = VeloStr::from("a");
    let combined = s.concat(&other);
    s.push_str("!");
    assert_eq!(combined.into_string(), "猫".repeat(20) + "a");
    assert_eq!(other.as_str(), "a");
    assert!(s.ends_with('!'));
}

#[derive(Debug)]
struct Witness(usize, Rc<Cell<usize>>);
impl Drop for Witness {
    fn drop(&mut self) {
        self.1.set(self.1.get() + 1);
    }
}
impl PartialEq for Witness {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl Eq for Witness {}
impl PartialOrd for Witness {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Witness {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}
impl Hash for Witness {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.0.hash(h);
    }
}

#[test]
fn moving_growing_and_clearing_a_vector_drops_each_element_once() {
    let count = Rc::new(Cell::new(0));
    let mut v = VeloVec::new();
    for i in 0..1000 {
        v.push(Witness(i, count.clone()));
    }
    assert_eq!(count.get(), 0);
    let popped = v.pop();
    v.clear();
    assert_eq!(count.get(), 999);
    drop(popped);
    assert_eq!(count.get(), 1000);
    assert_eq!(Rc::strong_count(&count), 1);
}

#[test]
fn map_rehash_remove_replace_and_release_drop_keys_and_values_once() {
    let count = Rc::new(Cell::new(0));
    let item = |n| Witness(n, count.clone());
    let mut map = VeloMap::new();
    for i in 0..2048 {
        map.insert(item(i), item(i));
    }
    assert_eq!(count.get(), 0);
    for i in 0..2048 {
        map.insert(item(i), item(i));
    }
    assert_eq!(count.get(), 4096);
    for i in 0..2000 {
        map.remove(&item(i));
    }
    assert_eq!(count.get(), 4096 + 6000);
    drop(map);
    assert_eq!(count.get(), 4096 * 2 + 2000);
    assert_eq!(Rc::strong_count(&count), 1);
}

#[test]
fn heap_releases_all_elements_after_partial_drain() {
    let count = Rc::new(Cell::new(0));
    let mut h = VeloHeap::max();
    for i in 0..128 {
        h.push(Witness(i, count.clone()));
    }
    for _ in 0..25 {
        h.pop();
    }
    assert_eq!(count.get(), 25);
    drop(h);
    assert_eq!(count.get(), 128);
    assert_eq!(Rc::strong_count(&count), 1);
}

#[test]
fn last_arc_release_drops_nested_containers_and_every_payload() {
    let dropped = Rc::new(Cell::new(0));
    let mut table = VeloMap::new();
    for key in 0..64 {
        let mut items = VeloVec::new();
        for i in 0..32 {
            items.push(Witness(i, dropped.clone()));
        }
        table.insert(key, items);
    }
    let handle = crate::memory::owned(table).unwrap().cast();
    unsafe {
        assert_eq!(crate::velo_arc_retain(handle), 0);
        assert_eq!(velo_arc_release(handle), 0);
        assert_eq!(dropped.get(), 0);
        assert_eq!(velo_arc_release(handle), 0);
    }
    assert_eq!(dropped.get(), 2048);
    assert_eq!(Rc::strong_count(&dropped), 1);
}

#[test]
fn abi_vector_has_borrowed_slice_and_bounds_checks() {
    unsafe {
        let v = velo_vec_new(1);
        assert!(!v.is_null());
        assert_eq!(velo_vec_push(v, 11), 0);
        assert_eq!(velo_vec_push(v, 22), 0);
        assert_eq!(velo_vec_len(v), 2);
        assert_eq!(velo_vec_capacity(v), 2);
        let mut view = MaybeUninit::<VeloSlice>::uninit();
        assert_eq!(velo_vec_slice(v, 1, 2, view.as_mut_ptr()), 0);
        let view = view.assume_init();
        assert_eq!(view.data, (*v).as_ptr().add(1));
        assert_eq!(view.len, 1);
        assert_eq!(*view.data, 22);
        let mut value = 0;
        assert_eq!(velo_vec_set(v, 1, 99), 0);
        assert_eq!(velo_vec_get(v, 1, &mut value), 0);
        assert_eq!(value, 99);
        assert_eq!(velo_vec_get(v, 2, &mut value), ErrorKind::Bounds.code());
        assert_eq!(value, 99);
        assert_eq!(velo_vec_pop(v, null_mut()), ErrorKind::Invalid.code());
        assert_eq!(velo_vec_pop(v, &mut value), 0);
        assert_eq!(value, 99);
        assert_eq!(velo_vec_pop(v, &mut value), 0);
        assert_eq!(value, 11);
        assert_eq!(velo_vec_pop(v, &mut value), 1);
        assert_eq!(value, 11);
        assert_eq!(velo_arc_release(v.cast()), 0);
    }
}

#[test]
fn abi_invalid_handles_and_extreme_capacities_return_error_codes() {
    unsafe {
        assert_eq!(velo_vec_len(null()), usize::MAX);
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        assert_eq!(velo_vec_push(null_mut(), 1), ErrorKind::Invalid.code());
        assert!(velo_vec_new(usize::MAX).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Allocation);
        assert!(velo_heap_new(255).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
        assert_eq!(velo_str_data(null()), null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Invalid);
    }
}

#[test]
fn abi_map_distinguishes_zero_values_and_absent_keys() {
    unsafe {
        let m = velo_map_new();
        let mut out = 5;
        assert_eq!(velo_map_get(m, -3, &mut out), 1);
        assert_eq!(out, 5);
        assert_eq!(velo_map_insert(m, -3, 0), 0);
        assert_eq!(velo_map_get(m, -3, &mut out), 0);
        assert_eq!(out, 0);
        assert_eq!(velo_map_insert(m, -3, -1), 0);
        assert_eq!(velo_map_len(m), 1);
        assert_eq!(
            velo_map_remove(m, -3, null_mut()),
            ErrorKind::Invalid.code()
        );
        assert_eq!(velo_map_remove(m, -3, &mut out), 0);
        assert_eq!(out, -1);
        assert_eq!(velo_map_remove(m, -3, &mut out), 1);
        assert_eq!(velo_map_len(m), 0);
        assert_eq!(velo_arc_release(m.cast()), 0);
    }
}

#[test]
fn abi_utf8_key_is_owned_by_map_and_remains_stable() {
    unsafe {
        let m = velo_map_str_f64_new();
        let text = "中文";
        let key = velo_str_new(text.as_ptr(), text.len());
        assert_eq!(velo_map_str_f64_insert(m, key, 1.5), 0);
        assert_eq!(velo_str_push_str(key, key), 0);
        assert_eq!(velo_arc_release(key.cast()), 0);
        let copy = velo_str_new(text.as_ptr(), text.len());
        let mut out = 0.0;
        assert_eq!(velo_map_str_f64_get(m, copy, &mut out), 0);
        assert_eq!(out, 1.5);
        assert_eq!(velo_map_str_f64_insert(m, copy, 2.5), 0);
        assert_eq!(velo_map_str_f64_len(m), 1);
        assert_eq!(velo_map_str_f64_remove(m, copy, &mut out), 0);
        assert_eq!(out, 2.5);
        assert_eq!(velo_map_str_f64_remove(m, copy, &mut out), 1);
        assert_eq!(velo_arc_release(copy.cast()), 0);
        assert_eq!(velo_arc_release(m.cast()), 0);
    }
}

#[test]
fn abi_heap_validates_out_before_mutating() {
    unsafe {
        for (mode, first) in [(0, -23), (1, 71)] {
            let h = velo_heap_new(mode);
            let mut out = 0;
            assert_eq!(velo_heap_peek(h, &mut out), 1);
            assert_eq!(velo_heap_push(h, 71), 0);
            assert_eq!(velo_heap_push(h, -23), 0);
            assert_eq!(velo_heap_peek(h, &mut out), 0);
            assert_eq!(out, first);
            assert_eq!(velo_heap_pop(h, null_mut()), ErrorKind::Invalid.code());
            assert_eq!(velo_heap_len(h), 2);
            assert_eq!(velo_heap_pop(h, &mut out), 0);
            assert_eq!(out, first);
            assert_eq!(velo_arc_release(h.cast()), 0);
        }
    }
}

#[test]
fn abi_string_validates_bytes_and_supports_self_append() {
    unsafe {
        assert!(velo_str_new(null(), 1).is_null());
        assert!(velo_str_new([255u8].as_ptr(), 1).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Utf8);
        let empty = velo_str_new(null(), 0);
        assert_eq!(velo_str_len(empty), 0);
        let text = "a\0兔";
        let s = velo_str_new(text.as_ptr(), text.len());
        assert_eq!(velo_str_push_str(s, s), 0);
        let doubled = velo_str_concat(s, empty);
        assert!(velo_str_slice(s, 0, 3).is_null());
        assert_eq!(take_error().unwrap().kind, ErrorKind::Bounds);
        let sub = velo_str_slice(s, 2, text.len());
        assert_eq!(velo_arc_release(s.cast()), 0);
        let read = |p| {
            std::str::from_utf8(std::slice::from_raw_parts(
                velo_str_data(p),
                velo_str_len(p),
            ))
            .unwrap()
        };
        assert_eq!(read(sub), "兔");
        assert_eq!(read(doubled), text.repeat(2));
        for p in [sub, empty, doubled] {
            assert_eq!(velo_arc_release(p.cast()), 0);
        }
    }
}
