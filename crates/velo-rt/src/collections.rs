//! 集合的 Rust 泛型接口与原生代码使用的具体 ABI。同一份算法供两者调用。
mod abi;
mod heap;
pub(crate) mod intern;
mod map;
pub(crate) mod pdqsort;
mod string;
mod vector;

pub use abi::*;
pub use heap::{HeapOrder, VeloHeap};
pub use map::{VeloMap, VeloSet};
pub use string::VeloStr;
pub use vector::VeloVec;

use crate::{ErrorKind, RtError};

fn allocation(_: std::collections::TryReserveError) -> RtError {
    RtError::new(ErrorKind::Allocation, "无法为集合分配内存")
}

fn overflow() -> RtError {
    RtError::new(ErrorKind::Overflow, "集合容量超出地址空间")
}

fn bounds() -> RtError {
    RtError::new(ErrorKind::Bounds, "下标或切片范围越界")
}

#[cfg(test)]
mod tests;
