//! 64 位目标的值布局。结构体字段按声明顺序自然对齐，嵌套值直接内联。
use crate::ssa::{CScalar, SimdKind};
use std::collections::BTreeMap;
use velo_sema::{Analysis, Ty};

pub(crate) fn simd_kind(t: &Ty) -> Option<SimdKind> {
    let Ty::Named(n, args) = t else { return None };
    if !args.is_empty() {
        return None;
    }
    Some(match n.as_str() {
        "std.simd.f64x4" => SimdKind::F64x4,
        "std.simd.f32x8" => SimdKind::F32x8,
        "std.simd.i64x4" => SimdKind::I64x4,
        "std.simd.i32x8" => SimdKind::I32x8,
        "std.simd.u8x16" => SimdKind::U8x16,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordLayout {
    pub size: u32,
    pub align: u32,
    pub offsets: BTreeMap<String, u32>,
    pub references: Vec<u32>,
    pub virtuals: Vec<String>,
}
pub fn managed(t: &Ty) -> bool {
    !is_fixed_value(t) && matches!(t, Ty::String | Ty::Named(..) | Ty::Fn(..))
}
/// 连续值的栈 ABI。SIMD 和定长数组均没有 ARC 头，只有后者支持标量下标访问。
pub(crate) fn is_fixed_value(t: &Ty) -> bool {
    is_array(t) || simd_kind(t).is_some()
}
pub(crate) fn is_array(t: &Ty) -> bool {
    matches!(t, Ty::Named(n,_) if n=="Array")
}

pub(crate) fn array(t: &Ty) -> Option<(&Ty, usize)> {
    let Ty::Named(n, ts) = t else { return None };
    let [elem, Ty::Const(count)] = ts.as_slice() else {
        return None;
    };
    (n == "Array").then_some((elem, *count))
}

pub(crate) fn fixed_bytes(t: &Ty) -> Option<u32> {
    if let Some(kind) = simd_kind(t) {
        Some(kind.bytes())
    } else if let Some((elem, n)) = array(t) {
        fixed_bytes(elem)?.checked_mul(u32::try_from(n).ok()?)
    } else if matches!(t, Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char) {
        Some(8)
    } else {
        None
    }
}

/// 固定数组和无引用的运算符值对象使用栈 ABI。class 和资源句柄保留对象身份。
pub fn stack_value(a: &Analysis, t: &Ty) -> bool {
    if is_fixed_value(t) {
        return true;
    }
    if !value_record(a, t) || t.tuple_fields().is_some() {
        return false;
    }
    let l = &a.layouts[&t.to_string()];
    (l.stack_candidate
        || l.fields.iter().any(|(name, field)| {
            !l.borrowed_fields.contains(name) && contains_fixed_value(a, field)
        }))
        && record_layout(a, t).is_some_and(|r| r.references.is_empty())
}
pub fn value_record(a: &Analysis, t: &Ty) -> bool {
    matches!(t, Ty::Named(..))
        && simd_kind(t).is_none()
        && a.layouts
            .get(&t.to_string())
            .is_some_and(|l| !l.is_class && l.destructor.is_none() && !l.fields.is_empty())
}
fn contains_fixed_value(a: &Analysis, ty: &Ty) -> bool {
    if !value_record(a, ty) {
        return is_fixed_value(ty);
    }
    let layout = &a.layouts[&ty.to_string()];
    layout
        .fields
        .iter()
        .any(|(name, t)| !layout.borrowed_fields.contains(name) && contains_fixed_value(a, t))
}
fn align(x: u32, n: u32) -> Option<u32> {
    x.checked_add(n - 1).map(|v| v & !(n - 1))
}
pub(crate) fn c_scalar(a: &Analysis, name: &str) -> Option<CScalar> {
    use CScalar::*;
    Some(match name {
        "i8" => I8,
        "u8" | "bool" => U8,
        "i16" => I16,
        "u16" => U16,
        "i32" => I32,
        "u32" | "char" => U32,
        "i64" => I64,
        "u64" => U64,
        "f32" => F32,
        "f64" => F64,
        _ if a
            .layouts
            .get(name)
            .is_some_and(|d| !d.c_variants.is_empty()) =>
        {
            I32
        }
        _ => return None,
    })
}
pub fn record_layout(a: &Analysis, t: &Ty) -> Option<RecordLayout> {
    let d = a.layouts.get(&t.to_string())?;
    if d.fields.is_empty() && !d.is_class && d.destructor.is_none() && d.c_variants.is_empty() {
        return None;
    }
    let mut l = RecordLayout {
        size: if d.is_class { 8 } else { 0 },
        align: if d.is_class { 8 } else { 1 },
        offsets: BTreeMap::new(),
        references: vec![],
        virtuals: vec![],
    };
    if !d.c_variants.is_empty() {
        l.size = 4;
        l.align = 4;
    }
    for (index, (name, field)) in d.fields.iter().enumerate() {
        if d.repr_c {
            let (size, alignment) = if let Some(value) = c_scalar(a, d.c_fields.get(index)?) {
                (value.bytes(), value.bytes())
            } else {
                let nested = record_layout(a, field)?;
                (nested.size, nested.align)
            };
            l.size = align(l.size, alignment)?;
            l.align = l.align.max(alignment);
            l.offsets.insert(name.clone(), l.size);
            l.size = l.size.checked_add(size)?;
            continue;
        }
        let (size, alignment, refs) = match field {
            _ if d.borrowed_fields.contains(name) => (8, 8, vec![]),
            _ if is_fixed_value(field) => (fixed_bytes(field)?.max(8), 8, vec![]),
            Ty::Bool => (1, 1, vec![]),
            Ty::Char => (4, 4, vec![]),
            _ if value_record(a, field) => {
                let nested = record_layout(a, field)?;
                (nested.size, nested.align, nested.references)
            }
            _ => (8, 8, if managed(field) { vec![0] } else { vec![] }),
        };
        l.size = align(l.size, alignment)?;
        l.align = l.align.max(alignment);
        l.offsets.insert(name.clone(), l.size);
        l.references.extend(refs.into_iter().map(|r| l.size + r));
        l.size = l.size.checked_add(size)?;
    }
    l.size = align(l.size, l.align)?;
    if d.is_class {
        l.virtuals = a
            .instances
            .iter()
            .filter(|(id, f)| {
                id.starts_with('<') && f.receiver && f.params.first().is_some_and(|(_, ty)| ty == t)
            })
            .map(|(id, _)| id.clone())
            .collect();
    }
    (l.size < i32::MAX as u32 - 16).then_some(l)
}
