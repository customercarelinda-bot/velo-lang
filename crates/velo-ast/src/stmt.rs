use crate::{Expr, Function, Literal, Name, Path, Span, Type};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stmt {
    /// Some(true) 优先进入条件成立的分支，Some(false) 优先经过另一条边。
    pub likely: Option<bool>,
    pub cfg: Vec<crate::Cfg>,
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StmtKind {
    Region {
        name: Name,
        body: Block,
    },
    LocalFunction(Box<Function>),
    /// None 表示裸赋值，Some(false) 和 Some(true) 分别是 let、var 声明。
    Multi {
        mutable: Option<bool>,
        targets: Vec<Expr>,
        value: Expr,
    },
    Binding {
        mutable: bool,
        name: Name,
        ty: Option<Type>,
        value: Expr,
    },
    Assign {
        target: Expr,
        value: Expr,
    },
    Expr(Expr),
    Return(Option<Expr>),
    Yield(Expr),
    Break,
    Continue,
    If {
        branches: Vec<(Expr, Block)>,
        otherwise: Option<Block>,
    },
    Match {
        value: Expr,
        arms: Vec<MatchArm>,
    },
    While {
        condition: Expr,
        body: Block,
    },
    For {
        pattern: Pattern,
        iterable: Expr,
        body: Block,
    },
    Loop(Block),
    Defer(Block),
    Unsafe(Block),
    Try {
        body: Block,
        handlers: Vec<Handler>,
    },
    Raise(Expr),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Handler {
    pub pattern: Pattern,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PatternKind {
    Wildcard,
    Literal(Literal),
    Binding(Name),
    Constructor { path: Path, fields: Vec<Pattern> },
}
