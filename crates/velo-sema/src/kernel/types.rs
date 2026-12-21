//! Device types have explicit widths and no host layouts or ARC handles.
use super::*;

pub(super) fn scalar(name: &str) -> Option<Scalar> {
    match name {
        "f32" => Some(Scalar::F32),
        "i32" => Some(Scalar::I32),
        "u32" => Some(Scalar::U32),
        "bool" | "Bool" => Some(Scalar::Bool),
        _ => None,
    }
}

pub(super) fn width(name: &str) -> Option<u8> {
    match name {
        "vec2" => Some(2),
        "vec3" => Some(3),
        "vec4" => Some(4),
        _ => None,
    }
}

pub(super) fn integer(ty: Ty) -> bool {
    ty.lanes == 1 && matches!(ty.scalar, Scalar::U32 | Scalar::I32)
}

pub(super) fn is_unit(ty: &Type) -> bool {
    matches!(&ty.kind,TypeKind::Named{path,args} if args.is_empty() && path.len()==1 && path[0].text=="Unit")
}

pub(super) fn value(ty: &Type) -> Checked<Ty> {
    let invalid = || {
        error(
            &ty.span,
            "GPU 类型不受支持，禁止 ARC 和宿主类型 / Unsupported GPU type or ARC handle",
            VALUE_HELP,
        )
    };
    let TypeKind::Named { path, args } = &ty.kind else {
        return Err(invalid());
    };
    let [name] = path.as_slice() else {
        return Err(invalid());
    };
    if let Some(lanes) = width(&name.text) {
        let scalar = match args.as_slice() {
            [] => Scalar::F32,
            [t] => component(t)?,
            _ => return Err(invalid()),
        };
        Ok(Ty { scalar, lanes })
    } else if args.is_empty() {
        scalar(&name.text).map(Ty::scalar).ok_or_else(invalid)
    } else {
        Err(invalid())
    }
}

pub(super) fn component(ty: &Type) -> Checked<Scalar> {
    if let TypeKind::Named { path, args } = &ty.kind {
        if path.len() == 1 && args.is_empty() {
            if let Some(s) = scalar(&path[0].text) {
                return Ok(s);
            }
        }
    }
    Err(error(
        &ty.span,
        "GPU 向量分量必须为标量 / GPU vector components must be scalars",
        VALUE_HELP,
    ))
}

pub(super) fn buffer(ty: &Type) -> Option<Ty> {
    let ty = match &ty.kind {
        TypeKind::Borrow {
            inner,
            region: None,
            ..
        } => inner.as_ref(),
        _ => ty,
    };
    let TypeKind::Named { path, args } = &ty.kind else {
        return None;
    };
    let (name, namespace) = path.split_last()?;
    let gpu = match namespace {
        [] => true,
        [g] => g.text == "gpu",
        [s, g] => s.text == "std" && g.text == "gpu",
        _ => false,
    };
    if !gpu || !matches!(name.text.as_str(), "Buffer" | "GpuBuffer") {
        return None;
    }
    let [element] = args.as_slice() else {
        return None;
    };
    let s = component(element).ok()?;
    (s != Scalar::Bool).then(|| Ty::scalar(s))
}

/// Constant sizes and swizzle indices may be simple arithmetic expressions.
/// Reject overflow, wraparound and division by zero at the original site.
pub(super) fn const_size(e: &ast::Expr) -> Option<u32> {
    const_integer(e)?.try_into().ok()
}

fn const_integer(e: &ast::Expr) -> Option<i128> {
    match &e.kind {
        E::Literal(Literal::Integer(s)) => crate::constant::magnitude(s).map(i128::from),
        E::Group(x)
        | E::Unary {
            op: UnaryOp::Plus,
            operand: x,
        } => const_integer(x),
        E::Unary {
            op: UnaryOp::Minus,
            operand: x,
        } => const_integer(x)?.checked_neg(),
        E::Binary { op, left, right } => {
            let l = const_integer(left)?;
            let r = const_integer(right)?;
            match op {
                Bin::Add => l.checked_add(r),
                Bin::Sub => l.checked_sub(r),
                Bin::Mul => l.checked_mul(r),
                Bin::Div => l.checked_div(r),
                Bin::Rem => l.checked_rem(r),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) fn number(
    e: &ast::Expr,
    digits: &str,
    negative: bool,
    hint: Option<Ty>,
) -> Checked<Expr> {
    let invalid = || {
        error(
            &e.span,
            "GPU 整数字面量溢出 / GPU integer literal out of range",
            "检查数值范围或使用匹配的标量类型 / Check the value and its scalar type",
        )
    };
    let unsigned = crate::constant::magnitude(digits).ok_or_else(invalid)?;
    let n = if negative {
        -i128::from(unsigned)
    } else {
        i128::from(unsigned)
    };
    let s = hint
        .map(|h| h.scalar)
        .filter(|s| *s != Scalar::Bool)
        .unwrap_or(if negative { Scalar::I32 } else { Scalar::U32 });
    let kind = match s {
        Scalar::F32 => K::F32(n as f32),
        Scalar::I32 => K::I32(n.try_into().map_err(|_| invalid())?),
        _ => K::U32(n.try_into().map_err(|_| invalid())?),
    };
    Ok(Expr {
        ty: Ty::scalar(s),
        kind,
    })
}
