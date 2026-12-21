//! Velo 语法树。每个区间都是源文件中的 UTF-8 字节偏移，左闭右开。

mod cfg;
mod diagnostic;
mod expr;
mod item;
mod spans;
mod stmt;
pub use spans::{VisitSpans, map_spans};

pub use cfg::*;
pub use diagnostic::{Diagnostic, Language};
pub use expr::*;
pub use item::*;
pub use stmt::*;

pub type Span = std::ops::Range<usize>;
pub type Path = Vec<Name>;

/// Recursive semantic visitors must fit a normal worker thread even for
/// left-associative syntax and for trees assembled by macro expansion.
pub const MAX_EXPR_HEIGHT: usize = 64;

/// Source-backed prelude dependencies. The parser records these alongside
/// explicit std references so cfg pruning and file relocation apply equally.
/// Lexical name resolution (including shadowing) stays in velo-sema.
pub fn implicit_module(name: &str) -> Option<&'static str> {
    match name {
        "gcd" | "lcm" => Some("std.math"),
        "read_text" | "write_text" => Some("std.fs"),
        "sleep_ms" => Some("std.async"),
        "glob" | "rand_int" | "rand_float" | "clamp" | "lerp" => Some("std.prelude"),
        "input" | "input_int" | "input_float" | "input_ints" | "scan" | "sorted" | "sort"
        | "reversed" | "enumerate" | "zip" | "filter" | "map" | "range" | "swap" | "pow" => {
            Some("std.prelude")
        }
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Borrow {
    Value,
    Ref,
    RefMut,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
}

impl Type {
    /// f[i](x) 既可能是常量泛型，也可能是函数容器的下标调用。
    pub fn argument_expr(&self) -> Option<Expr> {
        match &self.kind {
            TypeKind::Const(e) => Some((**e).clone()),
            TypeKind::Named { path, args } if args.is_empty() => {
                let (name, rest) = path.split_first()?;
                let mut expr = Expr {
                    kind: ExprKind::Name(name.clone()),
                    span: name.span.clone(),
                };
                for field in rest {
                    expr = Expr {
                        span: expr.span.start..field.span.end,
                        kind: ExprKind::Member {
                            object: Box::new(expr),
                            field: field.clone(),
                        },
                    };
                }
                Some(expr)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TypeKind {
    Borrow {
        mode: Borrow,
        region: Option<Name>,
        inner: Box<Type>,
    },
    /// 常量泛型实参。单一标识符仍使用 Named，在解析形参种类后消歧。
    Const(Box<Expr>),
    Named {
        path: Path,
        args: Vec<Type>,
    },
    Function {
        params: Vec<ParamType>,
        result: Box<Type>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ParamType {
    pub mode: Borrow,
    pub ty: Type,
    pub span: Span,
}
