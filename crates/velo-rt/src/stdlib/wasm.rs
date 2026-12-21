//! Host model of std.wasm for the native runner. Byte offsets survive Vec
//! relocation. No host pointers are exposed to user code.
use super::*;
use std::cell::RefCell;

const PAGE: usize = 65536;
thread_local! {
    static MEMORY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn allocate(bytes: i64) -> Result<i64, RtError> {
    let size = usize::try_from(bytes).map_err(|_| invalid("negative linear memory allocation"))?;
    MEMORY.with_borrow_mut(|data| {
        let offset = data.len().max(8).next_multiple_of(8);
        let end = offset
            .checked_add(size.max(1))
            .filter(|n| *n <= u32::MAX as usize)
            .ok_or_else(|| invalid("wasm32 address space exhausted"))?;
        data.try_reserve(end - data.len())
            .map_err(|_| invalid("linear memory allocation failed"))?;
        data.resize(end, 0);
        Ok(offset as i64)
    })
}
std_exports! {
    fn velo_std_wasm_alloc(bytes) { allocate(bytes) }
    fn velo_std_wasm_memory_pages() { Ok(MEMORY.with_borrow(|data|data.len().div_ceil(PAGE).max(1) as i64)) }
}
