use super::*;
use std::fmt;

/// Named 使用全限定路径；Param 是定义中的刚性类型参数，Var 只在单个函数推导中存在。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Ty {
    Int,
    UInt,
    Float,
    String,
    Bool,
    Char,
    Unit,
    Named(String, Vec<Ty>),
    Fn(Vec<(Borrow, Ty)>, Box<Ty>),
    Param(String),
    /// 已求值的 usize 泛型实参，不占用函数运行时形参槽。
    Const(usize),
    Var(usize),
    Error,
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(n, args) if n.starts_with("$Tuple") => {
                write!(
                    f,
                    "({})",
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            Self::Named(n, args) => f.write_str(&specialize(n, args)),
            Self::Var(i) => write!(f, "?{i}"),
            Self::Param(name) => f.write_str(name.trim_start_matches('#')),
            Self::Const(n) => write!(f, "{n}"),
            Self::Fn(args, result) => {
                write!(f, "fn(")?;
                for (i, (mode, ty)) in args.iter().enumerate() {
                    if i != 0 {
                        write!(f, ", ")?;
                    }
                    f.write_str(match mode {
                        Borrow::Ref => "ref ",
                        Borrow::RefMut => "ref var ",
                        Borrow::Value => "",
                    })?;
                    write!(f, "{ty}")?;
                }
                write!(f, ") -> {result}")
            }
            _ => write!(f, "{self:?}"),
        }
    }
}

pub(crate) fn specialize(name: &str, args: &[Ty]) -> String {
    if args.is_empty() {
        return name.into();
    }
    format!(
        "{}[{}]",
        name,
        args.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

pub(crate) type Subst = BTreeMap<String, Ty>;
pub(crate) fn named(name: &str, args: Vec<Ty>) -> Ty {
    if let Some(op) = name.strip_prefix("$dim.") {
        if let [Ty::Const(a), Ty::Const(b)] = args.as_slice() {
            if let Some(v) = dimensions::combine(op, *a, *b) {
                return Ty::Const(v);
            }
        }
    }
    Ty::Named(name.into(), args)
}

impl Ty {
    pub(crate) fn visit_params(&self, f: &mut impl FnMut(&str)) {
        match self {
            Ty::Param(n) => f(n),
            Ty::Named(_, args) => {
                for t in args {
                    t.visit_params(f);
                }
            }
            Ty::Fn(args, r) => {
                for (_, t) in args {
                    t.visit_params(f);
                }
                r.visit_params(f);
            }
            _ => {}
        }
    }
    pub(crate) fn args(&self, name: &str) -> Option<&[Ty]> {
        match self {
            Self::Named(n, a) if n == name => Some(a),
            _ => None,
        }
    }

    pub(crate) fn contains(&self, test: impl Fn(&Ty) -> bool + Copy) -> bool {
        if test(self) {
            return true;
        }
        match self {
            Self::Named(_, ts) => ts.iter().any(|t| t.contains(test)),
            Self::Fn(args, r) => args.iter().any(|(_, t)| t.contains(test)) || r.contains(test),
            _ => false,
        }
    }

    pub fn concrete(&self) -> bool {
        !self.contains(|t| matches!(t, Self::Var(_) | Self::Param(_) | Self::Error))
    }

    pub(crate) fn unresolved(&self) -> bool {
        self.contains(|t| matches!(t, Self::Var(_)))
    }

    fn transform(&self, f: impl Fn(&Ty) -> Option<Ty> + Copy) -> Ty {
        if let Some(value) = f(self) {
            return value;
        }
        match self {
            Self::Named(n, args) => named(n, args.iter().map(|t| t.transform(f)).collect()),
            Self::Fn(args, r) => Self::Fn(
                args.iter().map(|(b, t)| (*b, t.transform(f))).collect(),
                Box::new(r.transform(f)),
            ),
            t => t.clone(),
        }
    }

    pub(crate) fn subst(&self, params: &Subst) -> Ty {
        self.transform(|t| {
            if let Ty::Param(n) = t {
                params.get(n).cloned()
            } else {
                None
            }
        })
    }

    /// std.simd 以普通的 Float / Int 槽和外界交换数值，窄化只在向量边界发生。
    pub fn simd_scalar(&self) -> Option<Ty> {
        let Self::Named(name, args) = self else {
            return None;
        };
        if !args.is_empty() {
            return None;
        }
        match name.as_str() {
            "std.simd.f64x4" | "std.simd.f32x8" => Some(Self::Float),
            "std.simd.i64x4" | "std.simd.i32x8" | "std.simd.u8x16" => Some(Self::Int),
            _ => None,
        }
    }

    pub(crate) fn primitive(name: &str) -> Option<Ty> {
        Some(match name {
            "Int" | "i64" | "usize" => Ty::Int,
            "UInt" | "u64" => Ty::UInt,
            "Float" | "f64" | "f32" => Ty::Float,
            "Bool" | "bool" => Ty::Bool,
            "String" | "str" => Ty::String,
            "Unit" => Ty::Unit,
            "Char" | "char" => Ty::Char,
            _ => return None,
        })
    }
}

/// 匹配实现头，重复出现的同一形参必须绑定相同类型。
pub(crate) fn bind(pattern: &Ty, actual: &Ty, env: &mut Subst) -> bool {
    match (pattern, actual) {
        (Ty::Param(p), t) => {
            if let Some(prev) = env.get(p) {
                return prev == t;
            }
            env.insert(p.clone(), t.clone());
            true
        }
        (Ty::Named(n, a), Ty::Named(m, b)) => {
            n == m && a.len() == b.len() && a.iter().zip(b).all(|(a, b)| bind(a, b, env))
        }
        (Ty::Fn(a, r), Ty::Fn(b, s)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((m, a), (n, b))| m == n && bind(a, b, env))
                && bind(r, s, env)
        }
        _ => pattern == actual,
    }
}

/// 类型变量的代换表。变量只绑定到无环的类型，根变量优先指向较小编号。
#[derive(Clone, Default)]
pub(crate) struct Infer {
    values: Vec<Option<Ty>>,
    origins: Vec<Span>,
}

impl Infer {
    pub fn fresh(&mut self, span: &Span) -> Ty {
        self.origins.push(span.clone());
        self.values.push(None);
        Ty::Var(self.values.len() - 1)
    }

    pub fn unresolved(&self) -> impl Iterator<Item = &Span> {
        self.origins
            .iter()
            .enumerate()
            .filter_map(|(i, s)| self.values[i].is_none().then_some(s))
    }

    pub fn resolve(&self, t: &Ty) -> Ty {
        t.transform(|t| {
            let Ty::Var(mut id) = *t else { return None };
            loop {
                match &self.values[id] {
                    None => return Some(Ty::Var(id)),
                    Some(Ty::Var(next)) => id = *next,
                    Some(value) => return Some(self.resolve(value)),
                }
            }
        })
    }

    pub fn unify(&mut self, expected: &Ty, actual: &Ty) -> bool {
        let a = self.resolve(expected);
        let b = self.resolve(actual);
        if a == b {
            return true;
        }
        match (&a, &b) {
            (Ty::Var(x), Ty::Var(y)) => self.values[*x.max(y)] = Some(Ty::Var(*x.min(y))),
            (Ty::Var(i), ty) | (ty, Ty::Var(i)) => {
                if ty.contains(|v| v == &Ty::Var(*i)) {
                    return false;
                }
                self.values[*i] = Some(ty.clone());
            }
            (Ty::Error, _) | (_, Ty::Error) => (),
            (Ty::Named(n, x), Ty::Named(m, y)) if n == m && x.len() == y.len() => {
                // 即使内维不匹配也继续约束其它形参，诊断中给出完整的矩阵形状。
                let mut matched = true;
                for (lhs, rhs) in x.iter().zip(y) {
                    matched &= self.unify(lhs, rhs);
                }
                return matched;
            }
            (Ty::Fn(x, r), Ty::Fn(y, s)) if x.len() == y.len() => {
                return x
                    .iter()
                    .zip(y)
                    .all(|((p, x), (q, y))| p == q && self.unify(x, y))
                    && self.unify(r, s);
            }
            _ => return false,
        }
        true
    }
}
