use super::{RtError, allocation, overflow};
use std::borrow::Borrow;
use std::hash::{BuildHasher, Hash, Hasher, RandomState};
use std::mem::MaybeUninit;

const WIDTH: usize = 16;
const EMPTY: u8 = 0xff;
const DELETED: u8 = 0x80;

// FxHash's single-word path. A rotate spreads the high bits of the product
// over the group index even when all keys share many low zero bits.
// Byte streams (including strings) still use a per-table randomized hasher.
struct KeyHasher<'a> {
    state: &'a RandomState,
    word: u64,
}

impl Hasher for KeyHasher<'_> {
    #[inline]
    fn finish(&self) -> u64 {
        self.word.rotate_left(26)
    }

    #[inline]
    fn write_u64(&mut self, word: u64) {
        self.word = (self.word.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_i64(&mut self, word: i64) {
        self.write_u64(word as u64)
    }
    #[inline]
    fn write_u32(&mut self, word: u32) {
        self.write_u64(word as u64)
    }
    #[inline]
    fn write_u8(&mut self, word: u8) {
        self.write_u64(word as u64)
    }
    #[inline]
    fn write_u16(&mut self, word: u16) {
        self.write_u64(word as u64)
    }
    #[inline]
    fn write_i8(&mut self, word: i8) {
        self.write_u64(word as u64)
    }
    #[inline]
    fn write_i16(&mut self, word: i16) {
        self.write_u64(word as u64)
    }
    #[inline]
    fn write_i32(&mut self, word: i32) {
        self.write_u64(word as u64)
    }
    #[inline]
    fn write_usize(&mut self, word: usize) {
        self.write_u64(word as u64)
    }

    fn write(&mut self, bytes: &[u8]) {
        self.write_u64(self.state.hash_one(bytes));
    }
}

// Compare all control bytes before touching the larger key/value payloads.
// Aligned group starts also avoid a mirrored tail and wraparound SIMD loads.
#[derive(Clone, Debug)]
#[repr(C, align(16))]
struct Group([u8; WIDTH]);

impl Group {
    #[inline]
    fn matches(&self, tag: u8) -> u16 {
        #[cfg(target_arch = "x86_64")]
        {
            use std::arch::x86_64::*;
            // SAFETY: x86-64 guarantees SSE2. A group owns exactly 16
            // initialized bytes and is aligned to a 128-bit register.
            unsafe {
                let ctrl = _mm_load_si128(self.0.as_ptr().cast());
                _mm_movemask_epi8(_mm_cmpeq_epi8(ctrl, _mm_set1_epi8(tag as i8))) as u16
            }
        }
        #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
        {
            use std::arch::aarch64::*;
            const LANES: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128];
            // SAFETY: both loads cover exactly 16 initialized bytes.
            unsafe {
                let ctrl = vld1q_u8(self.0.as_ptr());
                let mask = vandq_u8(vceqq_u8(ctrl, vdupq_n_u8(tag)), vld1q_u8(LANES.as_ptr()));
                u16::from_le_bytes([vaddv_u8(vget_low_u8(mask)), vaddv_u8(vget_high_u8(mask))])
            }
        }
        #[cfg(not(any(
            target_arch = "x86_64",
            all(target_arch = "aarch64", target_feature = "neon")
        )))]
        {
            self.0
                .iter()
                .enumerate()
                .fold(0, |m, (i, &b)| m | ((b == tag) as u16) << i)
        }
    }
}

#[derive(Clone, Debug)]
struct Entry<K, V> {
    key: K,
    value: V,
}

// The control byte is the sole occupancy bit. Never create a reference to
// an inactive slot. In particular, growth does not zero the payload pages.
#[derive(Debug)]
struct Table<K, V> {
    groups: Vec<Group>,
    slots: Vec<MaybeUninit<Entry<K, V>>>,
}
impl<K, V> Table<K, V> {
    fn allocate(count: usize) -> Result<Self, RtError> {
        let buckets = count.checked_mul(WIDTH).ok_or_else(overflow)?;
        let mut groups = Vec::new();
        let mut slots = Vec::new();
        groups.try_reserve_exact(count).map_err(allocation)?;
        slots.try_reserve_exact(buckets).map_err(allocation)?;
        groups.resize(count, Group([EMPTY; WIDTH]));
        slots.resize_with(buckets, MaybeUninit::uninit);
        Ok(Self { groups, slots })
    }

    #[inline]
    fn is_full(&self, pos: usize) -> bool {
        self.groups[pos / WIDTH].0[pos % WIDTH] < DELETED
    }

    #[inline]
    fn occupied(&self) -> impl Iterator<Item = (usize, &Entry<K, V>)> {
        self.slots.iter().enumerate().filter_map(|(i, slot)| {
            // SAFETY: metadata marks initialized slots only.
            self.is_full(i)
                .then(|| (i, unsafe { slot.assume_init_ref() }))
        })
    }

    #[inline]
    fn write(&mut self, pos: usize, tag: u8, entry: Entry<K, V>) {
        debug_assert!(tag < DELETED && !self.is_full(pos));
        self.slots[pos].write(entry);
        self.groups[pos / WIDTH].0[pos % WIDTH] = tag;
    }
}

impl<K: Clone, V: Clone> Clone for Table<K, V> {
    fn clone(&self) -> Self {
        let mut dst = Self::allocate(self.groups.len()).expect("VeloMap clone");
        // Publish each occupied byte only after both clones succeed.
        for (i, entry) in self.occupied() {
            dst.write(i, self.groups[i / WIDTH].0[i % WIDTH], entry.clone());
        }
        dst.groups.clone_from_slice(&self.groups);
        dst
    }
}

impl<K, V> Drop for Table<K, V> {
    fn drop(&mut self) {
        if std::mem::needs_drop::<Entry<K, V>>() {
            for (i, slot) in self.slots.iter_mut().enumerate() {
                if self.groups[i / WIDTH].0[i % WIDTH] < DELETED {
                    // SAFETY: each live payload occurs once in this owned table.
                    unsafe {
                        slot.assume_init_drop();
                    }
                }
            }
        }
    }
}

/// Grouped open addressing. Probe triangular offsets in a power-of-two
/// number of groups. An empty byte terminates the search, a tombstone never does.
#[derive(Clone, Debug)]
pub struct VeloMap<K, V> {
    table: Table<K, V>,
    len: usize,
    deleted: usize,
    state: RandomState,
}

impl<K, V> Default for VeloMap<K, V> {
    fn default() -> Self {
        Self {
            table: Table {
                groups: Vec::new(),
                slots: Vec::new(),
            },
            len: 0,
            deleted: 0,
            state: RandomState::new(),
        }
    }
}

impl<K, V> VeloMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_with_capacity(entries: usize) -> Result<Self, RtError> {
        let mut map = Self::new();
        if entries != 0 {
            let groups = entries
                .div_ceil(14)
                .checked_next_power_of_two()
                .ok_or_else(overflow)?;
            map.table = Table::allocate(groups)?;
        }
        Ok(map)
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn capacity(&self) -> usize {
        self.table.groups.len() * 14
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.table.occupied().map(|(_, e)| (&e.key, &e.value))
    }

    pub(crate) fn next_entry(&self, cursor: &mut usize) -> Option<(&K, &V)> {
        while let Some(slot) = self.table.slots.get(*cursor) {
            let pos = *cursor;
            *cursor += 1;
            if self.table.is_full(pos) {
                // SAFETY: the control byte confirms initialization.
                let e = unsafe { slot.assume_init_ref() };
                return Some((&e.key, &e.value));
            }
        }
        None
    }

    #[inline]
    fn hash<Q: Hash + ?Sized>(&self, key: &Q) -> u64 {
        let mut h = KeyHasher {
            state: &self.state,
            word: 0,
        };
        key.hash(&mut h);
        h.finish()
    }

    #[inline]
    fn tag(h: u64) -> u8 {
        (h >> 57) as u8
    }

    // A lookup never needs to scan tombstones. The compiler removes that
    // path completely for get/get_mut/remove through the const parameter.
    #[inline]
    fn probe<const INSERT: bool>(
        &self,
        hash: u64,
        equals: impl Fn(&K) -> bool,
    ) -> Result<usize, usize> {
        let mask = self.table.groups.len() - 1;
        let mut index = hash as usize & mask;
        let mut step = 0;
        let mut hole = None;
        loop {
            let group = &self.table.groups[index];
            let base = index * WIDTH;
            let mut candidates = group.matches(Self::tag(hash));
            while candidates != 0 {
                let pos = base + candidates.trailing_zeros() as usize;
                // SAFETY: each group has exactly WIDTH corresponding slots.
                // The loop only visits set bits in a nonzero u16 mask and
                // that mask matched an occupied tag, never EMPTY/DELETED.
                let slot = unsafe { self.table.slots.get_unchecked(pos) };
                // SAFETY: only occupied tags reach this block.
                let entry = unsafe { slot.assume_init_ref() };
                if equals(&entry.key) {
                    return Ok(pos);
                }
                candidates &= candidates - 1;
            }
            if INSERT && self.deleted != 0 && hole.is_none() {
                let deleted = group.matches(DELETED);
                if deleted != 0 {
                    hole = Some(base + deleted.trailing_zeros() as usize);
                }
            }
            let empty = group.matches(EMPTY);
            if empty != 0 {
                return Err(hole.unwrap_or(base + empty.trailing_zeros() as usize));
            }
            step += 1;
            index = (index + step) & mask;
        }
    }

    #[cold]
    fn resize<Q: Hash + ?Sized>(&mut self, count: usize) -> Result<(), RtError>
    where
        K: Borrow<Q>,
    {
        debug_assert!(count.is_power_of_two());
        let mut new = Table::allocate(count)?;
        // Precompute the hashes before transferring any ownership. Either
        // allocation failure or a panic in a user Hash leaves self untouched.
        // The scratch space is transient, never fetched on the lookup path.
        let mut hashes = Vec::new();
        hashes.try_reserve_exact(self.len).map_err(allocation)?;
        for (_, entry) in self.table.occupied() {
            hashes.push(self.hash(entry.key.borrow()));
        }
        let mut hashes = hashes.into_iter();
        for pos in 0..self.table.slots.len() {
            if !self.table.is_full(pos) {
                continue;
            }
            let hash = hashes.next().expect("one hash per live slot");
            let mut index = hash as usize & (count - 1);
            let mut step = 0;
            loop {
                let empty = new.groups[index].matches(EMPTY);
                if empty != 0 {
                    self.table.groups[pos / WIDTH].0[pos % WIDTH] = EMPTY;
                    // SAFETY: this element was full and its ownership now
                    // moves to new. The source table will skip it on drop.
                    let entry = unsafe { self.table.slots[pos].assume_init_read() };
                    new.write(
                        index * WIDTH + empty.trailing_zeros() as usize,
                        Self::tag(hash),
                        entry,
                    );
                    break;
                }
                step += 1;
                index = (index + step) & (count - 1);
            }
        }
        self.table = new;
        self.deleted = 0;
        Ok(())
    }

    #[inline]
    fn position<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
    {
        if self.len == 0 {
            return None;
        }
        self.probe::<false>(self.hash(key), |k| k.borrow() == key)
            .ok()
    }
    pub fn get<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let pos = self.position(key)?;
        // SAFETY: position succeeds only on a matching occupied slot.
        Some(unsafe { &self.table.slots.get_unchecked(pos).assume_init_ref().value })
    }
    pub fn get_mut<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let pos = self.position(key)?;
        // SAFETY: as in get, with exclusive access.
        Some(unsafe { &mut self.table.slots[pos].assume_init_mut().value })
    }

    pub fn try_insert(&mut self, key: K, value: V) -> Result<Option<V>, RtError>
    where
        K: Hash + Eq,
    {
        let hash = self.hash(&key);
        if self.table.groups.is_empty() {
            self.table = Table::allocate(1)?;
        }
        let pos = match self.probe::<true>(hash, |k| *k == key) {
            Ok(pos) => {
                // SAFETY: a matching control byte denotes a live entry.
                let e = unsafe { self.table.slots[pos].assume_init_mut() };
                return Ok(Some(std::mem::replace(&mut e.value, value)));
            }
            Err(pos)
                if self.len + self.deleted >= self.capacity()
                    && self.table.groups[pos / WIDTH].0[pos % WIDTH] != DELETED =>
            {
                let groups = self.table.groups.len();
                // Rebuild in place if tombstones consume a substantial part
                // of the growth budget. Otherwise double for amortized O(1).
                self.resize::<K>(if self.deleted >= self.capacity() / 8 {
                    groups
                } else {
                    groups.checked_mul(2).ok_or_else(overflow)?
                })?;
                self.probe::<true>(hash, |_| false).unwrap_err()
            }
            Err(pos) => pos,
        };
        self.deleted -= usize::from(self.table.groups[pos / WIDTH].0[pos % WIDTH] == DELETED);
        self.table.write(pos, Self::tag(hash), Entry { key, value });
        self.len += 1;
        Ok(None)
    }
    pub fn insert(&mut self, key: K, value: V) -> Option<V>
    where
        K: Hash + Eq,
    {
        self.try_insert(key, value).expect("VeloMap growth")
    }

    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let pos = self.position(key)?;
        self.len -= 1;
        let group = &mut self.table.groups[pos / WIDTH];
        // No probe can have crossed a group already containing an empty byte.
        group.0[pos % WIDTH] = if group.matches(EMPTY) != 0 {
            EMPTY
        } else {
            self.deleted += 1;
            DELETED
        };
        // SAFETY: position found a live slot; metadata has now been cleared.
        let removed = unsafe { self.table.slots[pos].assume_init_read() };
        if self.table.groups.len() > 1 && self.len <= self.table.slots.len() / 8 {
            let _ = self.resize::<Q>(self.table.groups.len() / 2);
        }
        Some(removed.value)
    }
}

/// The language Set[T] uses Map[T, Bool]. The Rust API needs no payload.
#[derive(Clone, Debug)]
pub struct VeloSet<K>(VeloMap<K, ()>);
impl<K> Default for VeloSet<K> {
    fn default() -> Self {
        Self(VeloMap::new())
    }
}
impl<K: Eq + Hash> VeloSet<K> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn try_with_capacity(n: usize) -> Result<Self, RtError> {
        Ok(Self(VeloMap::try_with_capacity(n)?))
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn insert(&mut self, k: K) -> bool {
        self.0.insert(k, ()).is_none()
    }
    pub fn contains<Q: Eq + Hash + ?Sized>(&self, k: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.0.get(k).is_some()
    }
    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, k: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.0.remove(k).is_some()
    }
    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.0.iter().map(|(k, _)| k)
    }
}

#[test]
fn compact_integer_slots_and_failed_growth_preserve_old_entries() {
    assert_eq!(std::mem::size_of::<MaybeUninit<Entry<i64, i64>>>(), 16);
    let mut map = VeloMap::new();
    for n in 0_i64..220 {
        map.insert(n, n + 1);
    }
    let before = map.capacity();
    let impossible = 1_usize << (usize::BITS - 1);
    assert!(map.resize::<i64>(impossible).is_err());
    assert_eq!(map.capacity(), before);
    for n in 0_i64..220 {
        assert_eq!(map.get(&n), Some(&(n + 1)));
    }
}

#[test]
fn growth_panic_never_moves_or_drops_existing_owned_payloads() {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;
    #[derive(Clone, PartialEq, Eq)]
    struct Key(u64, Rc<Cell<bool>>);
    impl Hash for Key {
        fn hash<H: Hasher>(&self, h: &mut H) {
            assert!(!(self.0 == 3 && self.1.get()), "interrupted user hash");
            h.write_u64(self.0);
        }
    }
    let fail = Rc::new(Cell::new(false));
    let token = Rc::new(());
    let key = |n| Key(n, fail.clone());
    let mut map = VeloMap::try_with_capacity(1).unwrap();
    let capacity = map.capacity();
    for n in 0..capacity {
        map.insert(key(n as u64), token.clone());
    }
    fail.set(true);
    let result = catch_unwind(AssertUnwindSafe(|| map.insert(key(1000), token.clone())));
    assert!(result.is_err());
    fail.set(false);
    assert_eq!(map.len(), capacity);
    assert_eq!(Rc::strong_count(&token), capacity + 1);
    for n in 0..capacity {
        assert!(map.get(&key(n as u64)).is_some());
    }
    map.insert(key(1000), token.clone());
    assert_eq!(map.len(), capacity + 1);
    drop(map);
    assert_eq!(Rc::strong_count(&token), 1);
}

#[test]
fn deletion_preserves_wrapping_clusters_and_keys_already_at_home() {
    let mut map = VeloMap::try_with_capacity(48).unwrap();
    let cluster: Vec<_> = (0u64..).filter(|k| map.hash(k) & 3 == 3).take(36).collect();
    for &k in &cluster {
        map.insert(k, k);
    }
    assert_eq!(map.position(&cluster[0]), Some(48));
    assert_eq!(map.position(&cluster[16]), Some(0));
    assert_eq!(map.position(&cluster[32]), Some(32));
    assert_eq!(map.remove(&cluster[1]), Some(cluster[1]));
    assert_eq!(map.insert(cluster[35], 5), Some(cluster[35]));
    assert_eq!(map.len(), 35);
    assert_eq!(map.insert(cluster[1], 6), None);
    assert_eq!(map.position(&cluster[1]), Some(49));
    assert_eq!(map.get(&cluster[35]), Some(&5));
}
