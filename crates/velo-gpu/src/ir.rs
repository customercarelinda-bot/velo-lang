//! Typed, structured Velo device IR. Local indices are function-wide, even
//! when the source names shadow each other. Buffer order is the binding ABI.
use velo_ast::{BinaryOp, UnaryOp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scalar {
    F32,
    I32,
    U32,
    Bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ty {
    pub scalar: Scalar,
    pub lanes: u8,
}
impl Ty {
    pub const fn scalar(scalar: Scalar) -> Self {
        Self { scalar, lanes: 1 }
    }
}

#[derive(Clone, Debug)]
pub struct Buffer {
    pub name: String,
    pub ty: Ty,
    pub writable: bool,
}
#[derive(Clone, Debug)]
pub struct Shared {
    pub name: String,
    pub ty: Ty,
    pub len: u32,
}
#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: Ty,
}
#[derive(Clone, Debug)]
pub struct Kernel {
    pub name: String,
    pub workgroup: [u32; 3],
    pub buffers: Vec<Buffer>,
    pub shared: Vec<Shared>,
    pub locals: Vec<Local>,
    pub body: Block,
}

// Keep the source checker and direct IR clients on the same portable limits.
pub const MAX_STORAGE_BUFFERS: usize = 8;

pub fn valid_workgroup([x, y, z]: [u32; 3]) -> bool {
    (1..=256).contains(&x) && (1..=256).contains(&y) && (1..=64).contains(&z) && x * y * z <= 256
}

/// End offset including alignment padding. A vec3 uses the stride of a vec4.
pub fn shared_array_end(used: u32, ty: Ty, len: u32) -> Option<u32> {
    if ty.scalar == Scalar::Bool || !(1..=4).contains(&ty.lanes) || len == 0 {
        return None;
    }
    let stride = u32::from(ty.lanes.next_power_of_two()) * 4;
    let base = used.checked_next_multiple_of(stride)?;
    base.checked_add(len.checked_mul(stride)?)
        .filter(|end| *end <= 16384)
}

pub type Block = Vec<Stmt>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    GlobalId,
    LocalId,
    WorkgroupId,
    NumWorkgroups,
    LocalIndex,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Array {
    Buffer(usize),
    Shared(usize),
}
#[derive(Clone, Debug)]
pub struct Expr {
    pub ty: Ty,
    pub kind: ExprKind,
}
#[derive(Clone, Debug)]
pub enum ExprKind {
    U32(u32),
    I32(i32),
    F32(f32),
    Bool(bool),
    Builtin(Builtin),
    Local(usize),
    Read(Array, Box<Expr>),
    Len(usize),
    Component(Box<Expr>, u8),
    Swizzle(Box<Expr>, Vec<u8>),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Cast(Box<Expr>),
    Compose(Vec<Expr>),
    Splat(Box<Expr>),
}
#[derive(Clone, Debug)]
pub enum Stmt {
    Set(usize, Expr),
    Write(Array, Expr, Expr),
    If {
        condition: Expr,
        accept: Block,
        reject: Block,
    },
    While {
        condition: Expr,
        body: Block,
    },
    For {
        index: usize,
        start: Expr,
        end: Expr,
        inclusive: bool,
        body: Block,
    },
    Break,
    Continue,
    Return,
    Barrier,
}
