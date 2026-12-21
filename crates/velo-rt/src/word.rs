//! 64 位 SSA 调用约定。类型、字段偏移、容器元素的所有权均在编译期确定。
//! 记录体前两个字分别保存载荷大小和尾部 ARC 字段偏移表的长度。
use crate::*;
use std::io::{Write, stdout};
use std::ptr;
mod buffer;
mod generator;
use buffer::WordData;
pub use generator::{velo_generator_new, velo_generator_yield};

#[cfg(test)]
mod tests;

/// # Safety
/// The record header and the validated offset table must remain live during iteration.
pub(crate) unsafe fn record_children(p: *mut u8) -> impl DoubleEndedIterator<Item = *mut u8> {
    unsafe {
        let n = p.cast::<u64>().read() as usize;
        let count = p.add(8).cast::<u64>().read() as usize;
        let data = p.add(16);
        (0..count).map(move |i| {
            let offset = data.add(n + 4 * i).cast::<u32>().read_unaligned() as usize;
            data.add(offset).cast::<*mut u8>().read()
        })
    }
}

/// # Safety
/// offsets 包含 count 个可读且互不重复的原生字节序 u32。count 为 0 时允许空指针。
/// 每个偏移量指定一个 ARC 槽，越界或未按 8 字节对齐时报告 Bounds 并返回空指针。
/// 写入这些槽的每个非空指针都必须转移一个强引用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_record_new(n: usize, offsets: *const u8, count: usize) -> *mut u8 {
    unsafe { velo_record_new_with_drop(n, offsets, count, None) }
}

/// # Safety
/// 布局约定同 velo_record_new。drop 必须是与此布局匹配且在最后一次释放前有效的
/// 原生 fn __drop__(mut self) 入口。它不能展开、复活 self 或手动释放该槽。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_record_new_with_drop(
    n: usize,
    offsets: *const u8,
    count: usize,
    drop: Option<RecordDestructor>,
) -> *mut u8 {
    ffi(
        || {
            let overflow = || RtError::new(ErrorKind::Overflow, "record layout overflow");
            let table = unsafe { bytes(offsets, count.checked_mul(4).ok_or_else(overflow)?)? };
            let total = n
                .checked_add(16)
                .and_then(|len| len.checked_add(table.len()))
                .ok_or_else(overflow)?;
            for word in table.chunks_exact(4) {
                let off = u32::from_ne_bytes(word.try_into().unwrap()) as usize;
                if off % 8 != 0 || off + 8 > n {
                    return Err(RtError::new(
                        ErrorKind::Bounds,
                        "invalid record reference offset",
                    ));
                }
            }
            unsafe {
                let p = memory::record(total, drop)?;
                if !p.is_null() {
                    p.cast::<u64>().write(n as u64);
                    p.add(8).cast::<u64>().write(count as u64);
                    p.add(16).write_bytes(0, n);
                    p.add(16 + n)
                        .copy_from_nonoverlapping(table.as_ptr(), table.len());
                }
                Ok(p)
            }
        },
        ptr::null_mut(),
    )
}

fn show(word: i64, kind: i64) -> Result<String, RtError> {
    Ok(match kind {
        0 => word.to_string(),
        1 => (word as u64).to_string(),
        2 => f64::from_bits(word as u64).to_string(),
        3 => (word != 0).to_string(),
        4 => char::from_u32(word as u32)
            .ok_or_else(invalid_pointer)?
            .to_string(),
        _ => return Err(RtError::new(ErrorKind::Invalid, "unsupported display type")),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_format_word(word: i64, kind: i64) -> *mut VeloStr {
    ffi(
        || memory::owned(VeloStr::from(show(word, kind)?)),
        ptr::null_mut(),
    )
}

/// # Safety
/// kind 为 5 时 word 为可读 VeloStr 句柄，其余种类为无引用的标量。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_print_word(word: i64, kind: i64) -> i32 {
    status(|| {
        let mut writer = stdout().lock();
        if kind == 5 {
            writeln!(
                writer,
                "{}",
                unsafe { get(word as *const VeloStr)? }.as_str()
            )?;
        } else {
            writeln!(writer, "{}", show(word, kind)?)?;
        }
        Ok(())
    })
}

/// # Safety
/// 两个参数都是活的只读字符串句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_compare(a: *const VeloStr, b: *const VeloStr) -> i64 {
    ffi(|| Ok(unsafe { get(a)?.cmp(get(b)?) } as i64), 0)
}

/// Fill an unaliased caller slot with a token and return its length in bytes.
/// # Safety
/// The slot provides 32 writable bytes aligned to eight. Each successful
/// call must be paired with exactly one velo_token_drop before reuse.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_input_token_into(slot: *mut VeloStr) -> i64 {
    const {
        assert!(size_of::<VeloStr>() <= 32 && align_of::<VeloStr>() <= 8);
    }
    match protect(crate::stdlib::next_token_value) {
        Ok(token) => {
            let len = token.len();
            unsafe { slot.write(token) };
            len as i64
        }
        Err(e) => unsafe { velo_panic(e.message.as_ptr(), e.message.len()) },
    }
}

/// # Safety
/// The slot must be initialized by velo_input_token_into and exclusively owned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_token_drop(slot: *mut VeloStr) {
    unsafe { slot.drop_in_place() };
}

/// Native specialization for a Result consumed immediately by `?`. The
/// caller provides the two return words, and owns the error string on Err.
/// No reference to the borrowed input is retained in either case.
///
/// # Safety
/// `s` is a live string. `out` holds two aligned writable i64 slots, disjoint
/// from the string. A zero return leaves both output slots untouched.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_str_try_parse_i64(
    s: *const VeloStr,
    start: usize,
    end: usize,
    out: *mut i64,
) -> i64 {
    match protect(|| {
        let text = unsafe { get(s)? }.as_str();
        if out.is_null() || !out.is_aligned() {
            return Err(invalid_pointer());
        }
        let Some(slice) = text.get(start..end) else {
            return Ok(0);
        };
        let (tag, value) = match slice.trim().parse::<i64>() {
            Ok(value) => (1, value),
            Err(cause) => {
                let error = VeloStr::from(format!("invalid integer: {cause}"));
                (0, memory::owned(error)? as i64)
            }
        };
        unsafe {
            out.write(tag);
            out.add(1).write(value);
        }
        Ok(1)
    }) {
        Ok(status) => status,
        Err(e) => unsafe { velo_panic(e.message.as_ptr(), e.message.len()) },
    }
}

#[repr(C)]
pub struct Words {
    pub(crate) data: WordData,
    pub(crate) refs: bool,
}

/// A snapshot owns its elements until the last cursor handle is released.
/// The cursor advances monotonically, including when a loop exits early.
pub struct WordIterator {
    words: Words,
    next: std::sync::atomic::AtomicUsize,
    generator: Option<Box<std::sync::Mutex<generator::Generator>>>,
}

impl WordIterator {
    pub(crate) fn new(words: Words) -> Self {
        Self {
            words,
            next: 0.into(),
            generator: None,
        }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.words.data.len() - self.next.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// # Safety
/// `items` must be a live cursor and `out` an aligned writable slot. A zero
/// result borrows one word from the snapshot. Exhaustion returns one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_iter_next(items: *const WordIterator, out: *mut i64) -> i32 {
    use std::sync::atomic::Ordering::Relaxed;
    ffi(
        || {
            if out.is_null() || !out.is_aligned() {
                return Err(invalid_pointer());
            }
            let items = unsafe { get(items)? };
            if let Some(state) = &items.generator {
                let mut state = state
                    .lock()
                    .map_err(|_| RtError::new(ErrorKind::Poisoned, "iterator poisoned"))?;
                return match state.advance()? {
                    Some(word) => {
                        unsafe { out.write(word) };
                        Ok(0)
                    }
                    None => Ok(1),
                };
            }
            let mut pos = items.next.load(Relaxed);
            while let Some(value) = items.words.data.get(pos) {
                match items
                    .next
                    .compare_exchange_weak(pos, pos + 1, Relaxed, Relaxed)
                {
                    Ok(_) => {
                        unsafe { out.write(*value) };
                        return Ok(0);
                    }
                    Err(actual) => pos = actual,
                }
            }
            Ok(1)
        },
        -1,
    )
}

impl Drop for Words {
    fn drop(&mut self) {
        if self.refs && !self.data.is_region() {
            for &x in self.data.iter().rev() {
                unsafe {
                    velo_arc_release(x as *mut u8);
                }
            }
        }
    }
}

/// # Safety
/// refs 非零时所有元素都是拥有一个强引用的 ARC 指针。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_words_new(refs: i64) -> *mut Words {
    velo_words_with_capacity(refs, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_words_with_capacity(refs: i64, capacity: usize) -> *mut Words {
    ffi(
        || {
            memory::owned(Words {
                data: VeloVec::try_with_capacity(capacity)?.into(),
                refs: refs != 0,
            })
        },
        ptr::null_mut(),
    )
}

/// 只接收无引用的标量。含 ARC 字段的值由编译器按类型逐项复制。
#[unsafe(no_mangle)]
pub extern "C" fn velo_words_filled(value: i64, count: i64) -> *mut Words {
    ffi(
        || {
            memory::owned(Words {
                data: VeloVec::try_filled(value, count.max(0) as usize)?.into(),
                refs: false,
            })
        },
        ptr::null_mut(),
    )
}
/// # Safety
/// v 是有效向量。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_words_len(v: *const Words) -> usize {
    ffi(|| Ok(unsafe { get(v)? }.data.len()), usize::MAX)
}

/// 仅供编译器的数值向量内核借用连续槽。空向量返回不可解引用的起始地址。
/// # Safety
/// v 必须存活，所有访问都须在长度以内。取得地址后到最后一次访问之间
/// 不得释放或调整容器大小，不得与并发写入重叠。禁止写入引用类型。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_words_data(v: *mut Words) -> *mut i64 {
    ffi(
        || {
            let words = unsafe { get_mut(v)? };
            if words.refs {
                return Err(RtError::new(
                    ErrorKind::Bounds,
                    "SIMD requires scalar elements",
                ));
            }
            Ok(words.data.as_mut_ptr())
        },
        ptr::null_mut(),
    )
}

/// 缺少硬件 FMA 时仍执行 IEEE 单次舍入。边界上传输原始位以统一 JIT/AOT ABI。
#[unsafe(no_mangle)]
pub extern "C" fn velo_fma_f64(a: i64, b: i64, c: i64) -> i64 {
    let [x, y, z] = [a, b, c].map(|x| f64::from_bits(x as u64));
    x.mul_add(y, z).to_bits() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_fma_f32(a: i64, b: i64, c: i64) -> i64 {
    let [x, y, z] = [a, b, c].map(|x| f32::from_bits(x as u32));
    x.mul_add(y, z).to_bits() as i64
}
/// # Safety
/// v 是独占向量，x 类型与创建参数相符。成功时向量接管 x，失败时调用方仍持有 x。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_words_push(v: *mut Words, x: i64) -> i32 {
    status(|| unsafe { get_mut(v)? }.data.try_push(x))
}
/// # Safety
/// v 是可读向量，返回的引用只在借用期间有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_words_get(v: *const Words, i: usize) -> i64 {
    ffi(
        || unsafe { get(v)? }.data.get(i).copied().ok_or_else(bounds),
        0,
    )
}
fn bounds() -> RtError {
    RtError::new(ErrorKind::Bounds, "vector index out of bounds")
}
/// # Safety
/// v 是独占向量，成功时接管 x 的所有权。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_words_set(v: *mut Words, i: usize, x: i64) -> i32 {
    unsafe { set_word::<false>(v, i, x) }
}

/// # Safety
/// For an owned reference vector both the old and new elements must be unique.
/// A region vector only borrows its elements and never destroys them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_unique_words_set(v: *mut Words, i: usize, x: i64) -> i32 {
    unsafe { set_word::<true>(v, i, x) }
}

unsafe fn set_word<const UNIQUE: bool>(v: *mut Words, i: usize, x: i64) -> i32 {
    status(|| {
        let v = unsafe { get_mut(v)? };
        let old = std::mem::replace(v.data.get_mut(i).ok_or_else(bounds)?, x);
        if v.refs && !v.data.is_region() {
            unsafe {
                memory::dispose::<UNIQUE>(old as *mut u8);
            }
        }
        Ok(())
    })
}
/// # Safety
/// v 是独占向量，非空 out 是独占输出槽。成功返回 0 并转移所有权，向量为空返回 1。
/// 空输出指针返回 -1，向量保持原状。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_words_pop(v: *mut Words, out: *mut i64) -> i32 {
    ffi(
        || {
            if out.is_null() || !out.is_aligned() {
                return Err(invalid_pointer());
            }
            if let Some(value) = unsafe { get_mut(v)? }.data.pop() {
                unsafe { out.write(value) };
                Ok(0)
            } else {
                Ok(1)
            }
        },
        -1,
    )
}

pub(crate) enum Key<'a> {
    Word(&'a i64),
    Text(&'a VeloStr),
}
// Keep the key type once per dictionary. Integer maps have no string
// padding or per-key enum tag. Text lookups borrow the existing bytes.
pub(crate) enum DictData {
    Words(VeloMap<i64, i64>),
    Text(VeloMap<VeloStr, i64>),
}

impl DictData {
    #[cfg(test)]
    fn capacity(&self) -> usize {
        match self {
            Self::Words(map) => map.capacity(),
            Self::Text(map) => map.capacity(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Words(map) => map.len(),
            Self::Text(map) => map.len(),
        }
    }

    fn next_entry(&self, cursor: &mut usize) -> Option<(Key<'_>, &i64)> {
        match self {
            Self::Words(map) => map.next_entry(cursor).map(|(k, v)| (Key::Word(k), v)),
            Self::Text(map) => map.next_entry(cursor).map(|(k, v)| (Key::Text(k), v)),
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (Key<'_>, &i64)> {
        let mut cursor = 0;
        std::iter::from_fn(move || self.next_entry(&mut cursor))
    }
}

pub struct Dictionary {
    pub(crate) data: DictData,
    pub(crate) refs: bool,
}
impl Drop for Dictionary {
    fn drop(&mut self) {
        if self.refs {
            for (_, &v) in self.data.iter() {
                unsafe {
                    velo_arc_release(v as *mut u8);
                }
            }
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn velo_dict_new(text: i64, refs: i64) -> *mut Dictionary {
    velo_dict_with_capacity(text, refs, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_dict_with_capacity(
    text: i64,
    refs: i64,
    capacity: usize,
) -> *mut Dictionary {
    ffi(
        || {
            memory::owned(Dictionary {
                data: if text != 0 {
                    DictData::Text(VeloMap::try_with_capacity(capacity)?)
                } else {
                    DictData::Words(VeloMap::try_with_capacity(capacity)?)
                },
                refs: refs != 0,
            })
        },
        ptr::null_mut(),
    )
}
/// # Safety
/// dict 必须为可读映射。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_dict_len(dict: *const Dictionary) -> usize {
    ffi(|| Ok(unsafe { get(dict)? }.data.len()), usize::MAX)
}

/// # Safety
/// dict 在整个遍历期间保持只读。三个输出槽必须分别有效且不重叠，cursor 从零开始。
/// 成功返回 0，字符串键转移一份强引用，值只借出。到达末尾返回 1，异常返回 -1。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_dict_next(
    dict: *const Dictionary,
    cursor: *mut usize,
    key: *mut i64,
    value: *mut i64,
) -> i32 {
    ffi(
        || {
            if key.is_null() || !key.is_aligned() || value.is_null() || !value.is_aligned() {
                return Err(invalid_pointer());
            }
            let dict = unsafe { get(dict)? };
            let cursor = unsafe { get_mut(cursor)? };
            let Some((k, &v)) = dict.data.next_entry(cursor) else {
                return Ok(1);
            };
            let k = match k {
                Key::Word(word) => *word,
                Key::Text(s) => memory::owned(s.clone())? as i64,
            };
            unsafe {
                key.write(k);
                value.write(v);
            }
            Ok(0)
        },
        -1,
    )
}

/// # Safety
/// dict 独占写入，键为标量或借用的字符串。成功时接管值，失败时调用方仍持有值。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_dict_insert(dict: *mut Dictionary, k: i64, v: i64) -> i32 {
    unsafe { insert_word::<false>(dict, k, v) }
}

/// Apply a checked signed increment, or insert the increment on a miss.
/// The common hit path probes once and never clones a string key.
///
/// # Safety
/// `dict` must be an exclusive live dictionary of signed integer values.
/// For a text dictionary `k` borrows a live VeloStr for this call only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_dict_add_i64(dict: *mut Dictionary, k: i64, delta: i64) -> i32 {
    status(|| {
        let dict = unsafe { get_mut(dict)? };
        if dict.refs {
            return Err(RtError::new(
                ErrorKind::Invalid,
                "integer addition requires scalar dictionary values",
            ));
        }
        let slot = match &mut dict.data {
            DictData::Words(map) => match map.get_mut(&k) {
                Some(slot) => slot,
                None => return map.try_insert(k, delta).map(|_| ()),
            },
            DictData::Text(map) => {
                let key = unsafe { get(k as *const VeloStr)? }.as_str();
                match map.get_mut(key) {
                    Some(slot) => slot,
                    None => {
                        return map
                            .try_insert(VeloStr::try_from_str(key)?, delta)
                            .map(|_| ());
                    }
                }
            }
        };
        let Some(sum) = slot.checked_add(delta) else {
            let message = b"integer overflow";
            unsafe { velo_panic(message.as_ptr(), message.len()) }
        };
        *slot = sum;
        Ok(())
    })
}

/// # Safety
/// Same ABI as velo_dict_insert, but the caller guarantees unique reference values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_unique_dict_insert(dict: *mut Dictionary, k: i64, v: i64) -> i32 {
    unsafe { insert_word::<true>(dict, k, v) }
}

unsafe fn insert_word<const UNIQUE: bool>(dict: *mut Dictionary, k: i64, v: i64) -> i32 {
    status(|| {
        let dict = unsafe { get_mut(dict)? };
        let previous = match &mut dict.data {
            DictData::Words(map) => map.try_insert(k, v)?,
            DictData::Text(map) => {
                let key = unsafe { get(k as *const VeloStr)? };
                if let Some(old) = map.get_mut(key.as_str()) {
                    Some(std::mem::replace(old, v))
                } else {
                    map.try_insert(VeloStr::try_from_str(key)?, v)?
                }
            }
        };
        if let Some(old) = previous {
            if dict.refs {
                unsafe {
                    memory::dispose::<UNIQUE>(old as *mut u8);
                }
            }
        }
        Ok(())
    })
}
/// # Safety
/// dict 和键可读，非空 out 必须为独占输出槽。成功返回 0 并借出值，键不存在返回 1。
/// 空输出指针返回 -1。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_dict_get(dict: *const Dictionary, k: i64, out: *mut i64) -> i32 {
    ffi(
        || {
            if out.is_null() || !out.is_aligned() {
                return Err(invalid_pointer());
            }
            let d = unsafe { get(dict)? };
            let value = match &d.data {
                DictData::Words(map) => map.get(&k),
                DictData::Text(map) => map.get(unsafe { get(k as *const VeloStr)? }.as_str()),
            };
            if let Some(&v) = value {
                unsafe { out.write(v) };
                Ok(0)
            } else {
                Ok(1)
            }
        },
        -1,
    )
}
