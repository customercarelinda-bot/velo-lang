//! SSA 的块参数即 φ，入口块参数是形参。值槽为 64 位，浮点数保留 IEEE 位模式。
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Value = u32;
pub type BlockId = usize;
/// 只有此类失败块允许 --unchecked-bounds 删除。其它 guard 均保留。
pub const INDEX_BOUNDS_MESSAGE: &str = "vector index out of bounds";
/// Direct column access has no second runtime bounds check. Vectorized
/// versions may guard whole batches, but --unchecked-bounds must keep this.
pub const SOA_BOUNDS_MESSAGE: &str = "@soa index out of bounds";
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptLevel {
    O0,
    O1,
    O2,
    O3,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    pub functions: BTreeMap<String, Function>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Function {
    pub module: String,
    pub hints: velo_ast::Hints,
    /// 来自单态化后的 @inline，不能放宽副作用或递归检查。
    pub inline: bool,
    pub blocks: Vec<BasicBlock>,
    pub next_value: Value,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BasicBlock {
    pub cold: bool,
    pub params: Vec<Value>,
    pub insts: Vec<Inst>,
    pub term: Term,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Inst {
    pub id: Value,
    pub op: Op,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    UAdd,
    USub,
    UMul,
    UDiv,
    URem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Ult,
    Ule,
    Ugt,
    Uge,
    And,
    Or,
    FAdd,
    FSub,
    FMul,
    FDiv,
    FEq,
    FNe,
    FLt,
    FLe,
    FGt,
    FGe,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    U8,
    U32,
    I64,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ret {
    Void,
    I32,
    I64,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// 单次原子计数，槽编号属于优化前的程序。值结果恒为 0。
    Count(u32, Counter),
    /// 固定宽向量。地址是 64 位 SSA 值，通道在栈上紧凑排列。
    Simd(SimdKind, SimdOp, Vec<Value>),
    Const(i64),
    Data(Vec<u8>),
    Binary(Bin, Value, Value),
    Call(String, Vec<Value>),
    /// 运行时函数参数统一为 i64 或指针。i32 返回值符号扩展，void 产生 0。
    Runtime(String, Vec<Value>, Ret),
    FuncAddr(String),
    Indirect(Value, Vec<Value>),
    Stack {
        size: u32,
        align: u32,
    },
    Load(Value, i32, Width),
    Store(Value, i32, Value, Width),
    Retain(Value),
    Release(Value),
    /// Native C values must retain their declared width through optimization.
    Foreign(Box<COp>, Vec<Value>),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CScalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
}
impl CScalar {
    pub fn bytes(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            _ => 8,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CType {
    Void,
    Scalar(CScalar),
    /// Naturally aligned, recursively flattened members with byte offsets.
    Record {
        size: u32,
        fields: Vec<(u32, CScalar)>,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub enum COp {
    Read(CScalar, i32),
    Write(CScalar, i32),
    /// Operands: code address, arguments, optional aggregate destination.
    Call {
        params: Vec<CType>,
        result: CType,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Counter {
    Single,
    /// 非零选第一个槽，零选第二个槽。
    Branch(Value),
    /// 索引超出表长（含负数）时选最后一个槽。
    Switch(Value, u32),
}
impl Counter {
    pub fn slots(self) -> u64 {
        match self {
            Self::Single => 1,
            Self::Branch(_) => 2,
            Self::Switch(_, n) => u64::from(n) + 1,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Term {
    Return(Value),
    Jump(BlockId, Vec<Value>),
    Branch(Value, BlockId, Vec<Value>, BlockId, Vec<Value>),
    /// 索引从 0 开始，超界时跳至独立的 default。所有目标无参数。
    Switch {
        index: Value,
        targets: Vec<BlockId>,
        default: BlockId,
    },
    Unreachable,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimdKind {
    F64x4,
    F32x8,
    I64x4,
    I32x8,
    U8x16,
}
impl SimdKind {
    pub const fn lanes(self) -> usize {
        match self {
            Self::F64x4 | Self::I64x4 => 4,
            Self::F32x8 | Self::I32x8 => 8,
            Self::U8x16 => 16,
        }
    }
    pub const fn bytes(self) -> u32 {
        if matches!(self, Self::U8x16) { 16 } else { 32 }
    }
}

/// 普通运算写入第一个参数并返回该地址。规约和前缀扫描返回标量。
/// Load / Store 在 64 位的语言数组槽与紧凑通道之间转换。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimdOp {
    Load,
    Store,
    Copy,
    Splat,
    Add,
    Sub,
    Mul,
    Div,
    Fma,
    ReduceSum,
    /// 自动窄化前检查 8 个 Int 元素都在 [-32768, 32767] 中。
    FitsI16,
    /// 先并行计算乘积，再按索引顺序累加到参数 0，不改变浮点结合顺序。
    Dot,
    /// [初值, 输入地址]。有序浮点加法或逐项检查溢出的有符号整数加法。
    Accumulate,
    /// [初值, 输入地址, 输出地址]。同上，并写入每步的前缀和。
    /// 输入输出须同址或无重叠，返回最后一项作为下一组的初值。
    Scan,
}
impl SimdOp {
    pub const fn arity(self) -> usize {
        match self {
            Self::ReduceSum | Self::FitsI16 => 1,
            Self::Load | Self::Store | Self::Copy | Self::Splat | Self::Accumulate => 2,
            Self::Add | Self::Sub | Self::Mul | Self::Div | Self::Dot | Self::Scan => 3,
            Self::Fma => 4,
        }
    }
}
