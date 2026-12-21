//! C ABI declarations keep their native width alongside the host type. Narrow
//! values only cross this boundary; ordinary Velo expressions still use words.
use super::*;

fn narrow(t: &Type) -> Option<(&str, Ty)> {
    let TypeKind::Named { path, args } = &t.kind else {
        return None;
    };
    if path.len() != 1 || !args.is_empty() {
        return None;
    }
    let spelling = path[0].text.as_str();
    Some(match spelling {
        "i8" | "i16" | "i32" => (spelling, Ty::Int),
        "isize" => ("i64", Ty::Int),
        "u8" | "u16" | "u32" => (spelling, Ty::UInt),
        "f32" => ("f32", Ty::Float),
        "void" => ("Unit", Ty::Unit),
        _ => return None,
    })
}

fn width(t: Option<&Type>, ty: &Ty) -> String {
    if let Some((spelling, _)) = t.and_then(narrow) {
        return spelling.into();
    }
    match ty {
        Ty::Int => "i64",
        Ty::UInt => "u64",
        Ty::Bool => "bool",
        Ty::Char => "char",
        Ty::Float => "f64",
        _ => return ty.to_string(),
    }
    .into()
}

pub(super) fn abi(sig: &Sig, f: &Function) -> Vec<String> {
    sig.inputs
        .iter()
        .zip(sig.params.iter())
        .map(|((_, ty), p)| width(p.ty.as_ref(), ty))
        .chain(std::iter::once(width(
            f.signature.result.as_ref(),
            &sig.result,
        )))
        .collect()
}

pub(super) fn layout(def: Option<&Def>) -> (bool, Vec<String>, Vec<String>) {
    let Some(d) = def.filter(|d| d.item.attrs.repr_c) else {
        return Default::default();
    };
    match &d.item.kind {
        ItemKind::Struct { fields, .. } => (
            true,
            fields
                .iter()
                .zip(&d.fields)
                .map(|(f, (_, _, ty))| width(Some(&f.ty), ty))
                .collect(),
            vec![],
        ),
        ItemKind::Enum { variants, .. } => (
            true,
            vec![],
            variants.iter().map(|v| v.name.text.clone()).collect(),
        ),
        _ => Default::default(),
    }
}

impl World<'_> {
    // Direct callers use these interfaces as optimization and object-cache keys.
    // A field edit can change the ABI without changing the nominal type or the
    // Velo slot type. Traverse named members once, even on a malformed cycle.
    pub(super) fn c_interface(&self, sig: &Sig) -> BTreeMap<String, (Vec<String>, Vec<String>)> {
        let mut records = BTreeMap::new();
        let mut queue: Vec<_> = sig
            .inputs
            .iter()
            .map(|(_, t)| t)
            .chain([&sig.result])
            .collect();
        while let Some(ty) = queue.pop() {
            let Ty::Named(name, _) = ty else { continue };
            if records.contains_key(name) {
                continue;
            }
            let Some(def) = self.defs.get(name).filter(|d| d.item.attrs.repr_c) else {
                continue;
            };
            let (_, fields, variants) = layout(Some(def));
            records.insert(name.clone(), (fields, variants));
            queue.extend(def.fields.iter().map(|(_, _, ty)| ty));
        }
        records
    }

    pub(super) fn declared_ty(&mut self, t: &Type, env: &Subst, public: bool, c_abi: bool) -> Ty {
        if c_abi {
            if let Some((_, ty)) = narrow(t) {
                return ty;
            }
        }
        self.ty(t, env, public)
    }

    pub(super) fn requires_unsafe(&self, id: &str) -> bool {
        matches!(
            id,
            "std.ffi.DynLib.open"
                | "std.ffi.DynLib.symbol"
                | "std.ffi.Ptr.from_address"
                | "std.ffi.CStr.from_ptr"
        ) || self.funcs.get(id).is_some_and(|(_, f)| f.is_extern_c())
    }

    fn c_value(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Bool | Ty::Char | Ty::Int | Ty::UInt | Ty::Float => true,
            Ty::Named(id, args) => {
                args.is_empty() && self.defs.get(id).is_some_and(|d| d.item.attrs.repr_c)
            }
            _ => false,
        }
    }

    pub(super) fn validate_c_signature(&mut self, sig: &Sig, f: &Function) {
        if !sig.generics.is_empty() || !sig.bounds.is_empty() || sig.is_async || sig.id == "main" {
            self.error(&sig.span, "无效的外部 C 签名 / Invalid extern \"C\" signature",
                "仅声明非泛型同步函数，入口 main 必须提供函数体 / Use a non-generic synchronous function other than main");
        }
        for (p, (mode, ty)) in sig.params.iter().zip(&sig.inputs) {
            let valid = if *mode == Borrow::Value {
                self.c_value(ty)
                    || matches!(ty, Ty::Named(id, _) if matches!(id.as_str(),
                    "std.ffi.Ptr" | "std.ffi.CStr" | "std.ffi.CString"))
            } else {
                matches!(ty, Ty::Named(id, _) if self.defs.get(id).is_some_and(|d|
                    d.item.attrs.repr_c && matches!(d.item.kind, ItemKind::Struct { .. })))
            };
            if !valid || p.owned || p.default.is_some() {
                self.error(&p.span, "参数不满足 C ABI / Invalid C ABI parameter",
                    "使用标量、@repr(C) 类型、Ptr、CStr 或 CString，不带默认值。仅 @repr(C) 结构体可按引用传递 / Use a scalar, @repr(C) type, Ptr, CStr or CString without defaults. Only C structs may be borrowed");
            }
        }
        if let Some(result) = &f.signature.result {
            if matches!(result.kind, TypeKind::Borrow { .. })
                || !(self.c_value(&sig.result)
                    || sig.result == Ty::Unit
                    || matches!(&sig.result, Ty::Named(id, _) if id == "std.ffi.Ptr"))
            {
                self.error(&result.span, "返回类型不满足 C ABI / Invalid C ABI result",
                    "返回标量、@repr(C) 类型、Ptr 或 Unit / Return a scalar, @repr(C) type, Ptr or Unit");
            }
        }
    }

    pub(super) fn validate_c_layouts(&mut self) {
        let ids: Vec<_> = self
            .defs
            .iter()
            .filter(|(_, d)| d.item.attrs.repr_c)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let def = self.defs[&id].clone();
            if !def.params.is_empty()
                || !def.bounds.is_empty()
                || self.funcs.contains_key(&format!("{id}.__drop__"))
            {
                self.error(
                    &def.item.span,
                    "C 布局要求固定大小、无析构的类型 / Invalid @repr(C) type",
                    "移除泛型、约束和析构方法 / Remove generics, bounds and destructors",
                );
            }
            match &def.item.kind {
                ItemKind::Struct { fields, .. } if !fields.is_empty() => {
                    for (field, (_, _, ty)) in fields.iter().zip(&def.fields) {
                        if !self.c_value(ty) || matches!(field.ty.kind, TypeKind::Borrow { .. }) {
                            self.error(&field.ty.span, "字段无 C 布局 / Invalid @repr(C) field",
                                "使用原生标量或嵌套 @repr(C) 值 / Use a scalar or nested @repr(C) value");
                        }
                    }
                }
                ItemKind::Enum { variants, .. } if !variants.is_empty() => {
                    for v in variants.iter().filter(|v| !v.payload.is_empty()) {
                        self.error(
                            &v.span,
                            "C 枚举不能带载荷 / @repr(C) enum must be fieldless",
                            "移除变体的载荷类型 / Remove the variant payload",
                        );
                    }
                }
                _ => self.error(
                    &def.item.span,
                    "缺少 C 布局定义 / Empty @repr(C) type",
                    "使用非空结构体或无载荷枚举 / Use a nonempty struct or fieldless enum",
                ),
            }
        }
    }
}
