//! Expressions are side-effect free. Stores and barriers are statements only.
use super::*;

fn mismatch(e: &ast::Expr) -> Diagnostic {
    error(
        &e.span,
        "GPU 表达式类型不匹配 / GPU type mismatch",
        "检查分量类型与宽度，必要时用 f32(x)、i32(x) 或 u32(x) 转换 / Check lane types and widths or use an explicit numeric conversion",
    )
}

fn dynamic(e: &ast::Expr) -> Diagnostic {
    error(
        &e.span,
        "GPU 内核中禁止动态分配与 ARC / Dynamic allocation and ARC are forbidden in GPU kernels",
        HEAP_HELP,
    )
}

/// Only integer literal trees are deferred. This permits `2 * x` when x
/// is floating-point, without implicitly changing a bound integer's type.
fn abstract_int(e: &ast::Expr) -> Option<Scalar> {
    match &e.kind {
        E::Literal(Literal::Integer(_)) => Some(Scalar::U32),
        E::Group(x)
        | E::Unary {
            op: UnaryOp::Plus,
            operand: x,
        } => abstract_int(x),
        E::Unary {
            op: UnaryOp::Minus,
            operand: x,
        } => abstract_int(x).map(|_| Scalar::I32),
        E::Binary {
            op: Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem,
            left,
            right,
        } => match (abstract_int(left)?, abstract_int(right)?) {
            (Scalar::U32, Scalar::U32) => Some(Scalar::U32),
            _ => Some(Scalar::I32),
        },
        _ => None,
    }
}

fn numeric_cast(expr: Expr, scalar: Scalar, e: &ast::Expr) -> Checked<Expr> {
    if expr.ty.scalar == scalar {
        return Ok(expr);
    }
    if scalar == Scalar::Bool || expr.ty.scalar == Scalar::Bool {
        return Err(mismatch(e));
    }
    Ok(Expr {
        ty: Ty {
            scalar,
            lanes: expr.ty.lanes,
        },
        kind: K::Cast(Box::new(expr)),
    })
}

fn splat(expr: Expr, lanes: u8) -> Expr {
    Expr {
        ty: Ty { lanes, ..expr.ty },
        kind: K::Splat(Box::new(expr)),
    }
}

impl Checker {
    pub(super) fn binding(&self, e: &ast::Expr) -> Option<Binding> {
        match &e.kind {
            E::Name(n) => self.lookup(&n.text),
            E::Group(x) => self.binding(x),
            _ => None,
        }
    }

    pub(super) fn intrinsic<'a>(&self, e: &'a ast::Expr) -> Option<&'a str> {
        let E::Member { object, field } = &e.kind else {
            return None;
        };
        let recognized = match &object.kind {
            E::Name(n) => n.text == "gpu" && self.lookup("gpu").is_none(),
            E::Member { object, field } => {
                field.text == "gpu"
                    && matches!(&object.kind,E::Name(n) if n.text=="std" && self.lookup("std").is_none())
            }
            _ => false,
        };
        recognized.then_some(&field.text)
    }

    pub(super) fn expect(&self, e: &ast::Expr, ty: Ty) -> Checked<Expr> {
        let result = self.expr(e, Some(ty))?;
        if result.ty == ty {
            Ok(result)
        } else {
            Err(mismatch(e))
        }
    }

    pub(super) fn pair(
        &self,
        left: &ast::Expr,
        right: &ast::Expr,
        hint: Option<Ty>,
    ) -> Checked<(Expr, Expr)> {
        let mut expected = hint;
        if let Some(lhs) = abstract_int(left) {
            let Some(rhs) = abstract_int(right) else {
                let b = self.expr(right, hint)?;
                return Ok((self.expr(left, Some(b.ty))?, b));
            };
            if lhs == Scalar::I32 || rhs == Scalar::I32 {
                expected.get_or_insert(Ty::scalar(Scalar::I32));
            }
        }
        let a = self.expr(left, expected)?;
        let b = self.expr(right, Some(a.ty))?;
        Ok((a, b))
    }

    pub(super) fn index(&self, id: Array, e: &ast::Expr) -> Checked<Expr> {
        let idx = self.expr(e, None)?;
        if !types::integer(idx.ty) {
            return Err(error(
                &e.span,
                "GPU 数组下标必须是整数 / GPU index must be an integer",
                "使用 i32 或 u32 下标 / Index with i32 or u32",
            ));
        }
        if abstract_int(e).is_some()
            && types::const_size(e).is_none_or(|n| match id {
                Array::Shared(i) => n >= self.kernel.shared[i].len,
                Array::Buffer(_) => false,
            })
        {
            return Err(error(
                &e.span,
                "GPU 常量下标越界 / GPU constant index out of bounds",
                "下标必须在数组长度范围内 / Use an index within the array length",
            ));
        }
        Ok(idx)
    }

    pub(super) fn expr(&self, e: &ast::Expr, hint: Option<Ty>) -> Checked<Expr> {
        let (ty, kind) = match &e.kind {
            E::Literal(Literal::Integer(s)) => return types::number(e, s, false, hint),
            E::Literal(Literal::Float(s)) => {
                let n = s
                    .replace('_', "")
                    .parse::<f32>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| {
                        error(
                            &e.span,
                            "超出 GPU 浮点数值范围 / GPU floating-point literal out of range",
                            "使用有限 f32 数值 / Use a finite f32 value",
                        )
                    })?;
                (Ty::scalar(Scalar::F32), K::F32(n))
            }
            E::Literal(Literal::Bool(v)) => (Ty::scalar(Scalar::Bool), K::Bool(*v)),
            E::Group(x) => return self.expr(x, hint),
            E::Name(n) => match self.lookup(&n.text) {
                Some(Binding::Local { slot, .. }) => (self.kernel.locals[slot].ty, K::Local(slot)),
                Some(Binding::Array { .. }) => {
                    return Err(error(
                        &e.span,
                        "GPU 数组不可复制 / GPU arrays cannot be copied",
                        "使用 arr[i] 访问单个元素 / Access one element with arr[i]",
                    ));
                }
                None => {
                    return Err(Diagnostic {
                        span: e.span.clone(),
                        message: format!(
                            "内核中未知变量 {} / Unknown GPU variable {}",
                            n.text, n.text
                        )
                        .into(),
                        help: "内核不能捕获宿主变量，请声明局部量或传入缓冲区 / Declare a local or pass a buffer instead of capturing host data",
                    });
                }
            },
            E::Index { object, index } => {
                if let Some(Binding::Array { id, .. }) = self.binding(object) {
                    (
                        self.array_ty(id),
                        K::Read(id, Box::new(self.index(id, index)?)),
                    )
                } else {
                    let base = self.expr(object, None)?;
                    let lane=types::const_size(index).filter(|&i|base.ty.lanes>1 && i<u32::from(base.ty.lanes))
                        .ok_or_else(||error(&index.span,"向量分量索引无效 / Invalid vector component index",
                            "使用合法常量下标或 .x、.y 等 / Use an in-range constant or a component such as .x"))?;
                    (
                        Ty::scalar(base.ty.scalar),
                        K::Component(Box::new(base), lane as u8),
                    )
                }
            }
            E::Member { object, field } => {
                let base = self.expr(object, None)?;
                let bad = || {
                    error(
                        &field.span,
                        "GPU 向量分量无效 / Invalid GPU vector swizzle",
                        "按向量宽度选择 xyzw 或 rgba 中的分量 / Choose components in range from xyzw or rgba",
                    )
                };
                if base.ty.lanes == 1 || !(1..=4).contains(&field.text.len()) {
                    return Err(bad());
                }
                let lanes = ["xyzw", "rgba"]
                    .into_iter()
                    .find_map(|set| {
                        field
                            .text
                            .chars()
                            .map(|c| set.find(c).map(|i| i as u8))
                            .collect::<Option<Vec<_>>>()
                    })
                    .filter(|xs| xs.iter().all(|&x| x < base.ty.lanes))
                    .ok_or_else(bad)?;
                let ty = Ty {
                    scalar: base.ty.scalar,
                    lanes: lanes.len() as u8,
                };
                let kind = if lanes.len() == 1 {
                    K::Component(Box::new(base), lanes[0])
                } else {
                    K::Swizzle(Box::new(base), lanes)
                };
                (ty, kind)
            }
            E::Unary { op, operand } => {
                if matches!(
                    op,
                    UnaryOp::Ref
                        | UnaryOp::RefMut
                        | UnaryOp::Move
                        | UnaryOp::Spawn
                        | UnaryOp::Await
                ) {
                    return Err(error(
                        &e.span,
                        "GPU 内核不支持借用、移动或异步操作 / GPU kernels cannot use host borrows, moves or async operations",
                        HEAP_HELP,
                    ));
                }
                if *op == UnaryOp::Minus {
                    if let E::Literal(Literal::Integer(s)) = &operand.kind {
                        return types::number(e, s, true, hint);
                    }
                }
                let x = self.expr(operand, hint)?;
                match (*op, x.ty.scalar) {
                    (UnaryOp::Not, Scalar::Bool) | (UnaryOp::Minus, Scalar::I32 | Scalar::F32) => {}
                    (UnaryOp::Plus, s) if s != Scalar::Bool => return Ok(x),
                    _ => return Err(mismatch(e)),
                }
                (x.ty, K::Unary(*op, Box::new(x)))
            }
            E::Binary { op, left, right } => {
                let compare = matches!(
                    op,
                    Bin::Eq | Bin::Ne | Bin::Ge | Bin::Le | Bin::Lt | Bin::Gt
                );
                let (mut a, mut b) = self.pair(left, right, if compare { None } else { hint })?;
                if a.ty.scalar != b.ty.scalar {
                    return Err(mismatch(e));
                }
                if a.ty.lanes != b.ty.lanes {
                    if a.ty.lanes == 1 {
                        a = splat(a, b.ty.lanes);
                    } else if b.ty.lanes == 1 {
                        b = splat(b, a.ty.lanes);
                    } else {
                        return Err(mismatch(e));
                    }
                }
                let boolean = a.ty.scalar == Scalar::Bool;
                let valid = match op {
                    Bin::Is => false,
                    Bin::And | Bin::Or => boolean,
                    Bin::Eq | Bin::Ne => true,
                    _ => !boolean,
                };
                if !valid {
                    return Err(mismatch(e));
                }
                let ty = if compare {
                    Ty {
                        scalar: Scalar::Bool,
                        ..a.ty
                    }
                } else {
                    a.ty
                };
                (ty, K::Binary(*op, Box::new(a), Box::new(b)))
            }
            E::Call {
                callee,
                args,
                type_args,
            } => return self.call(e, callee, args, type_args, hint),
            E::Tuple(_)
            | E::Vector(_)
            | E::Dictionary(_)
            | E::Comprehension { .. }
            | E::Lambda { .. }
            | E::Slice { .. }
            | E::Interpolated(_)
            | E::Literal(Literal::String(_)) => return Err(dynamic(e)),
            _ => {
                return Err(error(
                    &e.span,
                    "GPU 不支持该表达式 / Unsupported GPU expression",
                    VALUE_HELP,
                ));
            }
        };
        Ok(Expr { ty, kind })
    }

    fn call(
        &self,
        e: &ast::Expr,
        callee: &ast::Expr,
        args: &[ast::Argument],
        types: &[Type],
        hint: Option<Ty>,
    ) -> Checked<Expr> {
        let arity = || {
            error(
                &e.span,
                "GPU 内建参数不匹配 / Invalid GPU intrinsic arguments",
                "检查参数个数、类型与向量宽度 / Check arity, argument types and vector width",
            )
        };
        if args
            .iter()
            .any(|a| a.name.is_some() || a.mode != Borrow::Value)
        {
            return Err(arity());
        }
        if let E::Name(n) = &callee.kind {
            if n.text == self.kernel.name {
                return Err(error(
                    &callee.span,
                    "GPU 内核禁止递归 / GPU recursion is forbidden",
                    "将递归改为循环 / Replace recursion with a loop",
                ));
            }
            if let Some(scalar) = types::scalar(&n.text) {
                let [arg] = args else { return Err(arity()) };
                if !types.is_empty() {
                    return Err(arity());
                }
                let x = self.expr(&arg.value, None)?;
                if x.ty.lanes != 1 {
                    return Err(mismatch(e));
                }
                return numeric_cast(x, scalar, e);
            }
            if let Some(lanes) = types::width(&n.text) {
                let component = match types {
                    [] => hint
                        .filter(|t| t.lanes == lanes)
                        .map_or(Scalar::F32, |t| t.scalar),
                    [t] => types::component(t)?,
                    _ => return Err(arity()),
                };
                let ty = Ty {
                    scalar: component,
                    lanes,
                };
                let mut parts = Vec::new();
                let mut count = 0;
                for arg in args {
                    let v = self.expr(&arg.value, Some(ty))?;
                    count += usize::from(v.ty.lanes);
                    parts.push(numeric_cast(v, component, &arg.value)?);
                }
                if count == 1 {
                    return Ok(splat(parts.remove(0), lanes));
                }
                if count != usize::from(lanes) {
                    return Err(arity());
                }
                if parts.len() == 1 {
                    return Ok(parts.remove(0));
                }
                return Ok(Expr {
                    ty,
                    kind: K::Compose(parts),
                });
            }
        }
        if let Some(op) = self.intrinsic(callee) {
            let builtin = match op {
                "global_id" => Builtin::GlobalId,
                "local_id" => Builtin::LocalId,
                "local_index" => Builtin::LocalIndex,
                "workgroup_id" => Builtin::WorkgroupId,
                "num_workgroups" => Builtin::NumWorkgroups,
                "barrier" => {
                    return Err(error(
                        &e.span,
                        "工作组屏障不能用作表达式 / GPU barrier is a statement",
                        "单独调用 gpu.barrier() / Call gpu.barrier() on its own line",
                    ));
                }
                "shared" => {
                    return Err(error(
                        &e.span,
                        "工作组共享内存必须直接声明 / GPU shared memory requires a declaration",
                        "使用 let tile = gpu.shared[f32](256) / Declare let tile = gpu.shared[f32](256)",
                    ));
                }
                _ => {
                    return Err(error(
                        &callee.span,
                        "未知 GPU 内建函数 / Unknown GPU intrinsic",
                        "检查 gpu.global_id() 等内建名称 / Check intrinsic names such as gpu.global_id()",
                    ));
                }
            };
            if !types.is_empty() {
                return Err(arity());
            }
            let lanes = if builtin == Builtin::LocalIndex { 1 } else { 3 };
            let value = Expr {
                ty: Ty {
                    scalar: Scalar::U32,
                    lanes,
                },
                kind: K::Builtin(builtin),
            };
            return match args {
                [] => Ok(value),
                [arg] if lanes == 3 => {
                    let axis = types::const_size(&arg.value)
                        .filter(|n| *n < 3)
                        .ok_or_else(arity)?;
                    Ok(Expr {
                        ty: Ty::scalar(Scalar::U32),
                        kind: K::Component(Box::new(value), axis as u8),
                    })
                }
                _ => Err(arity()),
            };
        }
        if let E::Member { object, field } = &callee.kind {
            if field.text == "len" && args.is_empty() && types.is_empty() {
                if let Some(Binding::Array { id, .. }) = self.binding(object) {
                    let kind = match id {
                        Array::Buffer(i) => K::Len(i),
                        Array::Shared(i) => K::U32(self.kernel.shared[i].len),
                    };
                    return Ok(Expr {
                        ty: Ty::scalar(Scalar::U32),
                        kind,
                    });
                }
            }
        }
        let name = match &callee.kind {
            E::Name(n) | E::Member { field: n, .. } => n.text.as_str(),
            _ => "",
        };
        if matches!(
            name,
            "new"
                | "alloc"
                | "filled"
                | "push"
                | "with_capacity"
                | "retain"
                | "release"
                | "clone"
                | "Vec"
                | "Map"
                | "String"
                | "str"
        ) {
            return Err(dynamic(e));
        }
        if matches!(
            name,
            "print" | "println" | "write" | "read" | "read_line" | "open" | "next_i64" | "input"
        ) {
            return Err(error(
                &callee.span,
                "GPU 内核禁止系统 I/O / System I/O is forbidden in GPU kernels",
                "将输入输出移至宿主函数 / Perform I/O on the host",
            ));
        }
        Err(error(
            &callee.span,
            "GPU 内核禁止调用宿主函数 / Host calls are forbidden in GPU kernels",
            "使用 GPU 内建函数或在内核中直接进行计算 / Use GPU intrinsics or inline the computation",
        ))
    }
}
