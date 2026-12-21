use crate::{Borrow, Name, Path, Pattern, Span, Type};

/// 数字保留原始拼写，类型确定后再检查符号、精度和值域。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Literal {
    Integer(String),
    Float(String),
    Char(char),
    String(String),
    Bool(bool),
    None,
    Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
    Move,
    Ref,
    RefMut,
    Await,
    Spawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Is,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CompareOp {
    Binary(BinaryOp),
    In,
    NotIn,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ExprKind {
    /// 块内的 return 仅退出编译期解释器。
    Comptime(crate::Block),
    Literal(Literal),
    Name(Name),
    Group(Box<Expr>),
    Tuple(Vec<Expr>),
    Vector(Vec<Expr>),
    Dictionary(Vec<(Expr, Expr)>),
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
    },
    /// key 仅在字典推导式中出现。pattern 只在 filter 和产出表达式中可见。
    Comprehension {
        key: Option<Box<Expr>>,
        value: Box<Expr>,
        pattern: Pattern,
        iterable: Box<Expr>,
        filter: Option<Box<Expr>>,
    },
    Interpolated(Vec<StringPart>),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Member {
        object: Box<Expr>,
        field: Name,
    },
    /// 单个具名类型实参的调用可以在名字解析后重解释为索引调用。
    /// 显式分组 (a[i])(x) 始终保留为 Group(Index(...))。
    Call {
        callee: Box<Expr>,
        type_args: Vec<Type>,
        args: Vec<Argument>,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Slice {
        object: Box<Expr>,
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
    },
    Propagate(Box<Expr>),
    Lambda {
        moved: bool,
        params: Vec<LambdaParam>,
        body: Box<Expr>,
    },
    Pipe {
        input: Box<Expr>,
        stage: Box<Stage>,
    },
    /// One more operand than operators. Intermediates are evaluated once.
    Comparison {
        operands: Vec<Expr>,
        operators: Vec<CompareOp>,
    },
    OptionalField {
        object: Box<Expr>,
        field: Name,
    },
    Coalesce {
        left: Box<Expr>,
        right: Box<Expr>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StringPart {
    Text(String, Span),
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LambdaParam {
    pub name: Name,
    pub ty: Option<Type>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Argument {
    pub name: Option<Name>,
    pub mode: Borrow,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stage {
    pub path: Path,
    pub type_args: Vec<Type>,
    pub args: Vec<Argument>,
    pub propagate: bool,
    pub span: Span,
}
