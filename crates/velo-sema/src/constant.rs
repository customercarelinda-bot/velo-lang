//! 模块级常量和静态存储的初始化。按依赖求值，缓存成功与失败两种结果。

mod aggregate;
mod comptime;
mod control;
use crate::{Sig, Ty, package::Names};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use velo_ast::{
    BinaryOp as B, Diagnostic, Expr, ExprKind as E, Function, ItemKind, Literal as L, Module, Span,
    Storage, StringPart, UnaryOp as U,
};

#[derive(Clone, Debug, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
pub enum ConstValue {
    Int(i64),
    UInt(u64),
    Float(f64),
    Bool(bool),
    Char(char),
    String(String),
    /// 只在写入一份共享常量的局部副本时分离其存储。
    Array(Ty, Arc<Vec<ConstValue>>),
    Struct(Ty, Arc<Vec<ConstValue>>),
    Unit,
    None,
}

use ConstValue as V;
type Result<T> = std::result::Result<T, Diagnostic>;
pub(crate) type Uses = BTreeMap<(String, Vec<Ty>), Span>;
type Functions<'a> = BTreeMap<String, (Sig, &'a Function)>;
type Records<'a> = BTreeMap<String, crate::Def<'a>>;

impl ConstValue {
    // none 字面量的元素类型只能由上下文提供。
    pub fn ty(&self) -> Option<Ty> {
        Some(match self {
            V::Int(_) => Ty::Int,
            V::UInt(_) => Ty::UInt,
            V::Float(_) => Ty::Float,
            V::Bool(_) => Ty::Bool,
            V::Char(_) => Ty::Char,
            V::String(_) => Ty::String,
            V::Array(ty, _) | V::Struct(ty, _) => ty.clone(),
            V::Unit => Ty::Unit,
            V::None => return None,
        })
    }
}

/// 词法阶段已经检查过分隔符。保留绝对值直到确定符号，允许 -2⁶³。
pub(crate) fn magnitude(text: &str) -> Option<u64> {
    let (radix, digits) = match text.get(..2) {
        Some("0x") => (16, &text[2..]),
        Some("0o") => (8, &text[2..]),
        Some("0b") => (2, &text[2..]),
        _ => (10, text),
    };
    u64::from_str_radix(&digits.replace('_', ""), radix).ok()
}

fn error(at: &Span, message: &'static str, help: &'static str) -> Diagnostic {
    Diagnostic {
        span: at.clone(),
        message: message.into(),
        help,
    }
}

fn overflow(at: &Span) -> Diagnostic {
    error(
        at,
        "常量整数溢出 / Constant integer overflow",
        "检查整数范围和中间结果 / Check the integer range and intermediate results",
    )
}

fn mismatch(at: &Span) -> Diagnostic {
    error(
        at,
        "常量类型不匹配 / Constant type mismatch",
        "检查声明与操作数类型，不进行隐式数值转换 / Match the declared and operand types without implicit numeric conversions",
    )
}

fn conflict(at: &Span, expected: &Ty, actual: &Ty) -> Diagnostic {
    Diagnostic {
        message: format!(
            "常量类型不匹配，期望 {expected}，实际为 {actual} / Constant type mismatch, expected {expected}, found {actual}"
        ).into(),
        ..mismatch(at)
    }
}

fn collection(at: &Span) -> Diagnostic {
    error(
        at,
        "动态容器不能用作编译期常量 / Dynamic vectors and maps are not compile-time constants",
        "在函数中用 let 或 var 构造容器 / Create the collection in a function with let or var",
    )
}

fn non_constant(at: &Span) -> Diagnostic {
    error(
        at,
        "初始化器不是常量表达式 / Initializer is not a constant expression",
        "使用字面量、const 名称、纯内建运算或 comptime 函数 / Use literals, constants, pure operations or comptime functions",
    )
}

pub(crate) type Definitions<'a> = BTreeMap<String, (Storage, &'a Expr)>;

pub(crate) fn definitions<'a>(module: &'a Module, names: &Names) -> Definitions<'a> {
    let mut defs = BTreeMap::new();
    for item in &module.items {
        if let ItemKind::Global {
            storage,
            name,
            value,
            ..
        } = &item.kind
        {
            let key = names.qualify(name.span.start, &name.text);
            defs.entry(key).or_insert((*storage, value));
        }
    }
    defs
}

pub fn evaluate(
    defs: &Definitions<'_>,
    types: &BTreeMap<String, Ty>,
    names: &Names,
    functions: &Functions<'_>,
    records: &Records<'_>,
    uses: &mut Uses,
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeMap<String, ConstValue> {
    let mut evaluator = Evaluator::new(names, types, functions, records, defs, uses);
    for (key, (_, value)) in defs {
        if !matches!(types.get(key), None | Some(Ty::Error)) {
            let _ = evaluator.resolve(key, &value.span, 0);
        }
    }
    let mut values = BTreeMap::new();
    let mut reported = BTreeSet::new();
    for (key, result) in evaluator.cache {
        match result {
            Ok(value) => {
                values.insert(key, value);
            }
            Err(d) if reported.insert(d.span.start) => diagnostics.push(d),
            Err(_) => {}
        }
    }
    values
}

pub(crate) fn default_value(w: &mut crate::World<'_>, expr: &Expr, ty: &Ty) -> Result<V> {
    let mut uses = Uses::new();
    let result = Evaluator::from_world(w, &mut uses).initializer(expr, ty, 0);
    w.validate_comptime_calls(uses);
    result
}

pub(crate) fn dimension(
    w: &crate::World<'_>,
    e: &Expr,
    types: &crate::types::Subst,
) -> Option<usize> {
    usize::try_from(integer_constant(w, e, types)?).ok()
}

/// 保留负值区间，供定长数组区分越界常量和动态索引。
pub(crate) fn integer_constant(
    w: &crate::World<'_>,
    e: &Expr,
    types: &crate::types::Subst,
) -> Option<i128> {
    let mut uses = Uses::new();
    let mut evaluator = Evaluator::from_world(w, &mut uses);
    evaluator.frame.types = types.clone();
    match evaluator.expr(e, false, true, 0).ok()? {
        V::Int(n) => Some(i128::from(n)),
        V::UInt(n) => Some(i128::from(n)),
        _ => None,
    }
}

pub(crate) fn block_value(
    w: &mut crate::World<'_>,
    body: &velo_ast::Block,
    expected: Option<&Ty>,
    types: &crate::types::Subst,
    runtime_names: BTreeSet<String>,
) -> Result<V> {
    let mut uses = Uses::new();
    let mut evaluator = Evaluator::from_world(w, &mut uses);
    evaluator.frame.types = types.clone();
    evaluator.frame.runtime_names = runtime_names;
    let result = evaluator.run_block(body, expected, 0);
    w.validate_comptime_calls(uses);
    result
}

/// 普通表达式中的可选折叠。动态实参、非纯语句或求值失败保留运行时调用，
/// 避免在未执行分支提前触发算术陷阱。调用本身仍按正常流程校验并单态化。
pub(crate) fn fold_call(
    body: &crate::body::Body<'_, '_>,
    callee: &Expr,
    args: &[velo_ast::Argument],
    types: &[velo_ast::Type],
    result: &Ty,
    at: &Span,
) -> Option<V> {
    // 有运行时绑定的实参不得被同名的模块常量替换。
    if args
        .iter()
        .any(|a| body.names.range(a.value.span.clone()).next().is_some())
    {
        return None;
    }
    let mut uses = Uses::new();
    let mut interpreter = Evaluator::from_world(body.w, &mut uses);
    interpreter.frame.types = body.scope.types.clone();
    let value = interpreter.call(callee, args, types, true, 1, at).ok()?;
    (value.ty().as_ref() == Some(result)).then_some(value)
}

struct Evaluator<'a> {
    trace: Option<&'a std::cell::RefCell<BTreeSet<String>>>,
    functions: &'a Functions<'a>,
    records: &'a Records<'a>,
    uses: &'a mut Uses,
    frame: comptime::Frame,
    steps: usize,
    names: &'a Names,
    types: &'a BTreeMap<String, Ty>,
    defs: &'a Definitions<'a>,
    active: BTreeSet<String>,
    cache: BTreeMap<String, Result<ConstValue>>,
    bytes_left: usize,
}

fn path(expr: &Expr) -> Option<String> {
    match &expr.kind {
        E::Name(n) => Some(n.text.clone()),
        E::Member { object, field } => {
            let mut base = path(object)?;
            base.push('.');
            base.push_str(&field.text);
            Some(base)
        }
        _ => None,
    }
}

impl<'a> Evaluator<'a> {
    fn from_world(w: &'a crate::World<'a>, uses: &'a mut Uses) -> Self {
        let mut evaluator = Self::new(
            &w.names,
            &w.globals,
            &w.funcs,
            &w.defs,
            &w.initializers,
            uses,
        );
        evaluator.trace = w.trace.as_ref().map(|_| &w.ctfe_reads);
        evaluator
    }

    fn new(
        names: &'a Names,
        types: &'a BTreeMap<String, Ty>,
        functions: &'a Functions<'a>,
        records: &'a Records<'a>,
        defs: &'a Definitions<'a>,
        uses: &'a mut Uses,
    ) -> Self {
        Self {
            trace: None,
            functions,
            records,
            uses,
            frame: Default::default(),
            steps: 1_000_000,
            names,
            types,
            defs,
            active: BTreeSet::new(),
            cache: BTreeMap::new(),
            // 字符串、表、结构体和写时复制共用一份内存预算。
            bytes_left: 64 * 1024 * 1024,
        }
    }
    fn resolve(&mut self, key: &str, at: &Span, depth: usize) -> Result<()> {
        if self.cache.contains_key(key) {
            return Ok(());
        }
        let Some(&(_, value)) = self.defs.get(key) else {
            return Err(non_constant(at));
        };
        // 类型声明中的数组长度可能先于后面的整型常量进行解析。
        let ty = self.types.get(key).unwrap_or(&Ty::Int);
        if !self.active.insert(key.into()) {
            return Err(error(
                at,
                "常量存在循环依赖 / Cyclic constant dependency",
                "移除导致循环的常量引用 / Break the cycle of constant references",
            ));
        }
        // 常量依赖在其声明模块求值，不得读取当前 comptime 调用的局部变量。
        let outer = std::mem::take(&mut self.frame);
        let result = self.initializer(value, ty, depth);
        self.frame = outer;
        self.active.remove(key);
        self.cache.insert(key.into(), result);
        Ok(())
    }

    fn initializer(&mut self, e: &Expr, expected: &Ty, depth: usize) -> Result<V> {
        if matches!(expected, Ty::Named(n, _) if n == "Vec" || n == "Map") {
            return Err(collection(&e.span));
        }
        let value = match &e.kind {
            E::Comptime(body) => self.run_block(body, Some(expected), depth + 1)?,
            E::Group(inner) => return self.initializer(inner, expected, depth + 1),
            _ if self.array_literal(e, expected) => self.array(e, Some(expected), depth + 1)?,
            _ => self.expr(e, *expected == Ty::UInt, true, depth)?,
        };
        // 引用值即使为 none，也必须保留原声明的 Option 元素类型。
        let actual = value.ty().or_else(|| self.declared_type(e).cloned());
        match actual {
            Some(ty) if ty != *expected => Err(conflict(&e.span, expected, &ty)),
            None if !matches!(expected, Ty::Named(n, a) if n == "Option" && a.len() == 1) => {
                Err(mismatch(&e.span))
            }
            _ => Ok(value),
        }
    }

    fn reference(&self, e: &Expr) -> Result<String> {
        let key = self
            .names
            .resolve(e.span.start, &path(e).ok_or_else(|| non_constant(&e.span))?)?;
        if matches!(self.defs.get(&key), Some((Storage::Static, _))) {
            return Err(error(
                &e.span,
                "常量表达式不能读取 static / Static storage is not a constant",
                "将可复用的初始化值声明为 const / Declare the shared initializer as const",
            ));
        }
        Ok(key)
    }

    fn declared_type(&self, mut e: &Expr) -> Option<&Ty> {
        while let E::Group(inner) = &e.kind {
            e = inner;
        }
        self.types.get(&self.reference(e).ok()?)
    }

    // 比较式和插值不能提供整数类型，由两侧的显式类型共同决定。
    fn has_uint(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Name(n) if self.frame.locals.contains_key(&n.text) => {
                matches!(self.frame.locals.get(&n.text), Some(V::UInt(_)))
            }
            E::Name(_) | E::Member { .. } => self.declared_type(e) == Some(&Ty::UInt),
            E::Group(x)
            | E::Unary {
                op: U::Plus,
                operand: x,
            } => self.has_uint(x),
            E::Binary {
                op: B::Add | B::Sub | B::Mul | B::Div | B::Rem,
                left,
                right,
            } => self.has_uint(left) || self.has_uint(right),
            _ => false,
        }
    }

    fn reserve(&mut self, len: usize, at: &Span) -> Result<()> {
        self.bytes_left = self.bytes_left.checked_sub(len).ok_or_else(|| {
            error(
                at,
                "常量求值超过内存预算 / Constant memory budget exceeded",
                "缩小数组或字符串 / Reduce array or string size",
            )
        })?;
        Ok(())
    }

    fn tick(&mut self, at: &Span, depth: usize) -> Result<()> {
        self.steps = self.steps.checked_sub(1).ok_or_else(|| {
            error(
                at,
                "编译期求值超过步骤预算 / Compile-time evaluation budget exceeded",
                "简化常量表达式或减少递归 / Simplify the constant or reduce recursion",
            )
        })?;
        if depth >= 96 {
            return Err(error(
                at,
                "常量求值嵌套过深 / Constant evaluation depth exceeded",
                "简化表达式和常量依赖链 / Simplify the expression or dependency chain",
            ));
        }
        Ok(())
    }

    /// 短路右侧仍检查名字、类型、环依赖和纯度，但不触发计算陷阱。
    fn expr(&mut self, e: &Expr, unsigned: bool, run: bool, depth: usize) -> Result<V> {
        let at = &e.span;
        self.tick(at, depth)?;
        let depth = depth + 1;
        match &e.kind {
            E::Comptime(body) => self.run_block(body, None, depth),
            E::Index { object, index } => self.index(object, index, run, depth),
            E::Member { object, field } if self.reference(e).is_err() => {
                let value = self.expr(object, false, run, depth)?;
                self.field(&value, field)
            }
            E::Call {
                callee,
                args,
                type_args,
            } => self.call(callee, args, type_args, run, depth, at),
            E::Name(n) if self.frame.locals.contains_key(&n.text) => {
                if let V::String(s) = &self.frame.locals[&n.text] {
                    if !run {
                        return Ok(V::String(String::new()));
                    }
                    self.reserve(s.len(), at)?;
                }
                Ok(self.frame.locals[&n.text].clone())
            }
            E::Name(n) if self.frame.runtime_names.contains(&n.text) => Err(error(
                at,
                "编译期块不能读取运行时局部变量 / Runtime binding in comptime block",
                "使用模块常量或在块内初始化局部变量 / Use a module constant or initialize the value in the block",
            )),
            E::Name(n) if self.frame.types.contains_key(&format!("#{}", n.text)) => {
                let Ty::Const(k) = self.frame.types[&format!("#{}", n.text)] else {
                    return Err(non_constant(at));
                };
                i64::try_from(k).map(V::Int).map_err(|_| overflow(at))
            }
            E::Name(_) | E::Member { .. } => {
                let name = self.reference(e)?;
                self.resolve(&name, at, depth)?;
                if let Ok(V::String(s)) = &self.cache[&name] {
                    if !run {
                        return Ok(V::String(String::new()));
                    }
                    self.reserve(s.len(), at)?;
                }
                self.cache[&name].clone()
            }
            E::Group(x) => self.expr(x, unsigned, run, depth),
            E::Literal(lit) => Ok(match lit {
                L::Integer(text) => {
                    let n = magnitude(text).ok_or_else(|| overflow(at))?;
                    if unsigned {
                        V::UInt(n)
                    } else {
                        V::Int(i64::try_from(n).map_err(|_| overflow(at))?)
                    }
                }
                L::Float(text) => {
                    V::Float(text.replace('_', "").parse().map_err(|_| mismatch(at))?)
                }
                L::Bool(v) => V::Bool(*v),
                L::Char(v) => V::Char(*v),
                L::String(_) if !run => V::String(String::new()),
                L::String(s) => {
                    self.reserve(s.len(), at)?;
                    V::String(s.clone())
                }
                L::Unit => V::Unit,
                L::None => V::None,
            }),
            E::Unary { op, operand } => {
                if let (U::Minus, E::Literal(L::Integer(text))) = (op, &operand.kind) {
                    let n = magnitude(text).ok_or_else(|| overflow(at))?;
                    return i64::try_from(-i128::from(n))
                        .map(V::Int)
                        .map_err(|_| overflow(at));
                }
                match (op, self.expr(operand, unsigned, run, depth)?) {
                    (U::Not, V::Bool(b)) => Ok(V::Bool(!b)),
                    (U::Plus, n @ (V::Int(_) | V::UInt(_) | V::Float(_))) => Ok(n),
                    (U::Minus, V::Int(i)) => i
                        .checked_neg()
                        .or((!run).then_some(0))
                        .map(V::Int)
                        .ok_or_else(|| overflow(at)),
                    (U::Minus, V::Float(f)) => Ok(V::Float(-f)),
                    (U::Await | U::Spawn | U::Move, _) => Err(non_constant(at)),
                    _ => Err(mismatch(at)),
                }
            }
            E::Binary {
                op: B::Mul, left, ..
            } if matches!(&left.kind, E::Vector(_)) => self.array(e, None, depth),
            E::Binary { op, left, right } => {
                let hint = match op {
                    B::And | B::Or => false,
                    B::Add | B::Sub | B::Mul | B::Div | B::Rem if unsigned => true,
                    _ => self.has_uint(left) || self.has_uint(right),
                };
                let a = self.expr(left, hint, run, depth)?;
                let skip = matches!((op, &a), (B::And, V::Bool(false)) | (B::Or, V::Bool(true)));
                let b = self.expr(right, hint, run && !skip, depth)?;
                binary(*op, a, b, run, at, &right.span)
            }
            E::Comparison {
                operands,
                operators,
            } => {
                use velo_ast::CompareOp;
                let hint = operands.iter().any(|item| self.has_uint(item));
                let mut left = self.expr(&operands[0], hint, run, depth)?;
                let mut result = true;
                for (op, item) in operators.iter().zip(&operands[1..]) {
                    // The skipped tail is checked for type errors and purity
                    // but must not execute a division or other trapping op.
                    let active = run && result;
                    let right = self.expr(item, hint, active, depth)?;
                    result &= match op {
                        CompareOp::Binary(op) => {
                            match binary(*op, left, right.clone(), active, at, &item.span)? {
                                V::Bool(value) => value,
                                _ => return Err(mismatch(at)),
                            }
                        }
                        CompareOp::In | CompareOp::NotIn => {
                            let found = match (&left, &right) {
                                (V::String(s), V::String(text)) => text.contains(s),
                                (needle, V::Array(ty, values))
                                    if ty.args("Array").and_then(|args| args.first())
                                        == needle.ty().as_ref() =>
                                {
                                    values.contains(needle)
                                }
                                _ => return Err(mismatch(at)),
                            };
                            found != (*op == CompareOp::NotIn)
                        }
                    };
                    left = right;
                }
                Ok(V::Bool(result))
            }
            E::Coalesce { left, right } => {
                if self.expr(left, unsigned, run, depth)? != V::None {
                    return Err(mismatch(&left.span));
                }
                self.expr(right, unsigned, run, depth)
            }
            E::Interpolated(parts) => {
                let mut text = String::new();
                for part in parts {
                    let value = match part {
                        StringPart::Text(_, _) if !run => continue,
                        StringPart::Text(s, _) => {
                            self.reserve(s.len(), at)?;
                            text.push_str(s);
                            continue;
                        }
                        StringPart::Expr(x) => match self.expr(x, false, run, depth)? {
                            V::Bool(b) => b.to_string(),
                            V::Int(n) => n.to_string(),
                            V::UInt(n) => n.to_string(),
                            V::Float(n) => n.to_string(),
                            V::Char(c) => c.to_string(),
                            V::String(s) => s,
                            _ => return Err(mismatch(&x.span)),
                        },
                    };
                    if run {
                        self.reserve(value.len(), at)?;
                        text.push_str(&value);
                    }
                }
                Ok(V::String(text))
            }
            E::Slice { object, start, end } => {
                let V::String(s) = self.expr(object, false, run, depth)? else {
                    return Err(mismatch(at));
                };
                let mut bound = |value: &Option<Box<Expr>>, default: usize| {
                    let Some(x) = value else { return Ok(default) };
                    let V::Int(n) = self.expr(x, false, run, depth)? else {
                        return Err(mismatch(&x.span));
                    };
                    Ok(usize::try_from(n).unwrap_or(usize::MAX))
                };
                let (l, r) = (bound(start, 0)?, bound(end, s.len())?);
                if !run {
                    return Ok(V::String(String::new()));
                }
                s.get(l..r).map(|v| V::String(v.into())).ok_or_else(|| {
                    error(
                        at,
                        "常量切片越界或拆分了 UTF-8 字符 / Invalid constant string slice",
                        "使用有序且位于字符边界的字节索引 / Use ordered byte offsets on UTF-8 boundaries",
                    )
                })
            }
            E::Vector(_) => self.array(e, None, depth),
            _ => Err(non_constant(at)),
        }
    }
}

fn binary(op: B, a: V, b: V, run: bool, at: &Span, rhs: &Span) -> Result<V> {
    let (Some(left), Some(right)) = (a.ty(), b.ty()) else {
        return Err(mismatch(at));
    };
    if left != right {
        return Err(conflict(rhs, &left, &right));
    }
    if left == Ty::Unit {
        return Err(mismatch(at));
    }
    match op {
        B::Eq => return Ok(V::Bool(a == b)),
        B::Ne => return Ok(V::Bool(a != b)),
        B::Lt | B::Le | B::Gt | B::Ge if left != Ty::Bool => {
            return Ok(V::Bool(match op {
                B::Lt => a < b,
                B::Le => a <= b,
                B::Gt => a > b,
                _ => a >= b,
            }));
        }
        B::Div | B::Rem if run && matches!(b, V::Int(0) | V::UInt(0)) => {
            return Err(error(
                rhs,
                "常量整数除数为零 / Division by zero in constant",
                "检查除法或取余的右操作数 / Use a nonzero divisor for division or remainder",
            ));
        }
        _ => {}
    }
    macro_rules! integer {
        ($variant:ident, $x:ident, $y:ident) => {{
            let n = match op {
                B::Add => $x.checked_add($y),
                B::Sub => $x.checked_sub($y),
                B::Mul => $x.checked_mul($y),
                B::Div => $x.checked_div($y),
                B::Rem => $x.checked_rem($y),
                _ => return Err(mismatch(at)),
            };
            n.or((!run).then_some(0))
                .map(V::$variant)
                .ok_or_else(|| overflow(at))
        }};
    }
    match (a, b) {
        (V::Int(x), V::Int(y)) => integer!(Int, x, y),
        (V::UInt(x), V::UInt(y)) => integer!(UInt, x, y),
        (V::Float(x), V::Float(y)) => Ok(V::Float(match op {
            B::Add => x + y,
            B::Sub => x - y,
            B::Mul => x * y,
            B::Div => x / y,
            _ => return Err(mismatch(at)),
        })),
        (V::Bool(x), V::Bool(y)) if op == B::And => Ok(V::Bool(x && y)),
        (V::Bool(x), V::Bool(y)) if op == B::Or => Ok(V::Bool(x || y)),
        (V::String(mut x), V::String(y)) if op == B::Add => {
            x.push_str(&y);
            Ok(V::String(x))
        }
        _ => Err(mismatch(at)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_ast::{Type, TypeKind};

    fn ty(node: &Type) -> Ty {
        let TypeKind::Named { path, args } = &node.kind else {
            panic!("expected a named type")
        };
        let name = &path[0].text;
        Ty::primitive(name)
            .unwrap_or_else(|| Ty::Named(name.clone(), args.iter().map(ty).collect()))
    }

    fn check(src: &str, modules: &[(usize, String)]) -> (BTreeMap<String, V>, Vec<Diagnostic>) {
        let module = velo_parser::parse(src).unwrap();
        let mut diagnostics = Vec::new();
        let names = Names::collect(&module, modules, &mut diagnostics);
        let mut types = BTreeMap::new();
        for item in &module.items {
            if let ItemKind::Global { name, ty: node, .. } = &item.kind {
                types.insert(names.qualify(name.span.start, &name.text), ty(node));
            }
        }
        (
            evaluate(
                &definitions(&module, &names),
                &types,
                &names,
                &Functions::new(),
                &Records::new(),
                &mut Uses::new(),
                &mut diagnostics,
            ),
            diagnostics,
        )
    }

    fn ok(src: &str) -> BTreeMap<String, V> {
        let (values, diagnostics) = check(src, &[(0, String::new())]);
        assert!(diagnostics.is_empty(), "{src}\n{diagnostics:#?}");
        values
    }

    fn error_at(src: &str, message: &str) -> Span {
        let (_, diagnostics) = check(src, &[(0, String::new())]);
        assert_eq!(diagnostics.len(), 1, "{src}\n{diagnostics:#?}");
        let d = &diagnostics[0];
        assert!(d.message.contains(message), "{src}\n{d:?}");
        assert!(d.message.contains(" / ") && d.help.contains(" / "));
        d.span.clone()
    }

    #[test]
    fn forward_dependencies_initialize_static_storage() {
        let values = ok("static A: i64 = B * 2\nconst B: Int = C + 1\nconst C: Int = 20");
        assert_eq!(values["A"], V::Int(42));
        assert_eq!(values["B"], V::Int(21));
        assert_eq!(values["C"], V::Int(20));
    }

    #[test]
    fn imports_refer_to_qualified_constants() {
        let src =
            "mod math\nfrom math import A as B\nconst K: Int = B + math.A\npub const A: Int = 21";
        let (values, errors) = check(
            src,
            &[
                (0, String::new()),
                (src.find("pub").unwrap(), "math".into()),
            ],
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(values["K"], V::Int(42));
        assert_eq!(values["math.A"], V::Int(21));
    }

    #[test]
    fn cycles_are_reported_once_with_the_reference_span() {
        let src = "const A: Int = B\nconst B: Int = A\nconst Other: Int = A";
        let span = error_at(src, "Cyclic");
        assert_eq!(&src[span], "A");
        error_at("const X: Bool = true or X", "Cyclic");
    }

    #[test]
    fn one_bad_initializer_does_not_erase_other_values() {
        let src = "const A: Int = B\nconst B: Int = 3 / (1 - 1)\nconst Good: Int = 42";
        let span = error_at(src, "Division by zero");
        assert_eq!(&src[span], "(1 - 1)");
        let (values, _) = check(src, &[(0, String::new())]);
        assert_eq!(values, BTreeMap::from([("Good".into(), V::Int(42))]));
    }

    #[test]
    fn signed_and_unsigned_integer_domains() {
        let values = ok("const A: Int = -0x8000_0000_0000_0000\n\
             const B: u64 = 18_446_744_073_709_551_615\n\
             const C: UInt = 0o10 + 0b1_000 + 0x1a\n\
             const D: Bool = 1 + C < B and 42 == C\n\
             const Q: Int = -5 / 2\n\
             const R: Int = -5 % 2");
        assert_eq!(values["A"], V::Int(i64::MIN));
        assert_eq!(values["B"], V::UInt(u64::MAX));
        assert_eq!(values["C"], V::UInt(42));
        assert_eq!(values["D"], V::Bool(true));
        assert_eq!(values["Q"], V::Int(-2));
        assert_eq!(values["R"], V::Int(-1));
    }

    #[test]
    fn overflow_and_zero_divisors_are_checked() {
        for expr in [
            "9223372036854775808",
            "-9223372036854775809",
            "9223372036854775807 + 1",
            "0x7fff_ffff_ffff_ffff * 2",
            "-(-9223372036854775808)",
            "-9223372036854775808 / -1",
        ] {
            error_at(&format!("const X: Int = {expr}"), "overflow");
        }
        for expr in ["18446744073709551616", "0 - 1", "0xffff_ffff_ffff_ffff + 1"] {
            error_at(&format!("const X: UInt = {expr}"), "overflow");
        }
        error_at("static X: UInt = 1 % 0", "Division by zero");
    }

    #[test]
    fn floating_point_uses_ieee_arithmetic() {
        let values = ok(
            "const I: Float = 1.0 / 0.0\nconst N: f64 = 0.0 / 0.0\nconst C: Bool = N != N and I > 2.4e+9",
        );
        assert_eq!(values["I"], V::Float(f64::INFINITY));
        assert_eq!(values["C"], V::Bool(true));
    }

    #[test]
    fn short_circuit_avoids_traps_but_checks_types_and_purity() {
        let values = ok(
            "const A: Bool = false and 3 / 0 > 1\nconst B: Bool = not A or 9223372036854775807 + 1 == 0",
        );
        assert_eq!(values["A"], V::Bool(false));
        assert_eq!(values["B"], V::Bool(true));
        error_at("const X: Bool = true or f()", "not a constant expression");
        error_at("const X: Bool = false and 1", "type mismatch");
        error_at("const X: Bool = true or missing", "Undefined");
    }

    #[test]
    fn constants_cannot_read_static_or_runtime_values() {
        error_at("static A: Int = 1\nconst X: Int = A", "Static storage");
        error_at("static X: Int = runtime()", "not a constant expression");
        error_at("const V: Vec[Int] = [1, 2]", "vector");
        error_at("static M: Map[str, f64] = Map.new()", "maps");
    }

    #[test]
    fn none_keeps_the_declared_type_across_references() {
        let values =
            ok("const X: Option[Int] = none\nconst Y: Option[Int] = (X)\nstatic Z: Unit = ()");
        assert_eq!(values["Y"], V::None);
        assert_eq!(values["Z"], V::Unit);
        error_at(
            "const A: Option[Int] = none\nconst B: Option[String] = A",
            "expected Option[String], found Option[Int]",
        );
        error_at("const X: Bool = none == none", "type mismatch");
    }

    #[test]
    fn mismatched_types_do_not_coerce() {
        for src in [
            "const X: Bool = 1",
            "const X: Float = 1.0 + 2",
            "const X: UInt = -1",
            "const X: Bool = 1 == true",
            "const X: Float = 1.0 % 2.0",
            "const X: Bool = true >= false",
        ] {
            error_at(src, "type mismatch");
        }
    }

    #[test]
    fn interpolation_and_utf8_slices() {
        let values = ok(r#"const C: Char = '界'
const S: str = r"\n" + f"{{{C}}} = {7 * 6}"
const U: String = S[3:6]
const L: Bool = U[:] == "界" and '世' < C"#);
        assert_eq!(values["S"], V::String("\\n{界} = 42".into()));
        assert_eq!(values["L"], V::Bool(true));
        let values = ok("const N: UInt = 41\nconst S: String = f\"{N + 1}\"");
        assert_eq!(values["S"], V::String("42".into()));
        for range in ["0:2", "-1:", "3:0", ":4"] {
            error_at(
                &format!("const X: String = \"界\"[{range}]"),
                "Invalid constant string slice",
            );
        }
    }

    #[test]
    fn excessive_depth_is_bounded() {
        let mut src = String::new();
        for i in 0..125 {
            src.push_str(&format!("const N{i:03}: Int = N{:03}\n", i + 1));
        }
        src.push_str("const N125: Int = 1");
        error_at(&src, "depth exceeded");
    }
}
