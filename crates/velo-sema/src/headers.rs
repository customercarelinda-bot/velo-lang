//! 一个翻译单元内的头文件原型与实现配对。先收集再匹配，定义顺序不影响结果。
//! 借用方式、标签、泛型位置及约束属于接口。源码位置和泛型形参拼写不属于接口。
use crate::{Ty, path_text};
use std::collections::{BTreeMap, BTreeSet};
use velo_ast::*;

type Constraints = BTreeSet<(usize, Ty)>;

fn dimension(names: &[GenericParam], expr: &Expr) -> Ty {
    match &expr.kind {
        ExprKind::Name(n) => {
            if let Some(i) = names.iter().position(|p| p.text == n.text) {
                return Ty::Param(i.to_string());
            }
            Ty::Named(n.text.clone(), vec![])
        }
        ExprKind::Group(e) => dimension(names, e),
        ExprKind::Binary { op, left, right } => Ty::Named(
            format!("$dim.{op:?}"),
            vec![dimension(names, left), dimension(names, right)],
        ),
        _ => {
            let mut expr = expr.clone();
            map_spans(&mut expr, |s| *s = 0..0);
            Ty::Named(format!("$dim.{:?}", expr.kind), vec![])
        }
    }
}

fn kinds(g: &[GenericParam]) -> Vec<bool> {
    g.iter().map(|p| p.is_const).collect()
}

fn types(names: &[GenericParam], t: &Type) -> Ty {
    match &t.kind {
        TypeKind::Const(e) => dimension(names, e),
        TypeKind::Named { path, args } => {
            let id = path_text(path);
            if args.is_empty() {
                if let Some(i) = names.iter().position(|n| n.text == id) {
                    return Ty::Param(i.to_string());
                }
                if let Some(ty) = Ty::primitive(&id) {
                    return ty;
                }
            }
            Ty::Named(id, args.iter().map(|a| types(names, a)).collect())
        }
        TypeKind::Borrow {
            mode,
            region,
            inner,
        } => Ty::Named(
            format!(
                "$borrow:{mode:?}:{}",
                region.as_ref().map_or("", |n| &n.text)
            ),
            vec![types(names, inner)],
        ),
        TypeKind::Function { params, result } => Ty::Fn(
            params
                .iter()
                .map(|p| (p.mode, types(names, &p.ty)))
                .collect(),
            Box::new(types(names, result)),
        ),
    }
}

fn constraints(names: &[GenericParam], bounds: &[Bound]) -> Constraints {
    let mut result = BTreeSet::new();
    for b in bounds {
        let i = names
            .iter()
            .position(|n| n.text == b.parameter.text)
            .unwrap_or(usize::MAX);
        for t in &b.traits {
            result.insert((i, types(names, t)));
        }
    }
    result
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Owner {
    target: Ty,
    interface: Option<Ty>,
    kinds: Vec<bool>,
    bounds: Constraints,
}

impl Owner {
    fn new(g: &[GenericParam], target: &Type, tr: &Option<Type>, bounds: &[Bound]) -> Self {
        Self {
            target: types(g, target),
            interface: tr.as_ref().map(|t| types(g, t)),
            kinds: kinds(g),
            bounds: constraints(g, bounds),
        }
    }
}

type Key = (Option<Owner>, String);
enum Head {
    Type(&'static str, TypeHeader),
    Function(Vec<GenericParam>, Signature),
}
struct Prototype {
    attrs: Attributes,
    public: bool,
    head: Head,
    matched: bool,
}
impl Prototype {
    fn name(&self) -> &Name {
        match &self.head {
            Head::Type(_, h) => &h.name,
            Head::Function(_, f) => &f.name,
        }
    }
    fn merge(
        &mut self,
        name: &Name,
        attrs: &mut Attributes,
        public: &mut bool,
    ) -> Result<(), Diagnostic> {
        self.matched = true;
        if *public && !self.public {
            return Err(mismatch(name, "实现不能扩大可见性"));
        }
        *public = self.public;
        attrs.repr_c |= self.attrs.repr_c;
        if self.attrs.inline {
            if attrs.inline && attrs.hints.inline != self.attrs.hints.inline {
                return Err(mismatch(name, "内联策略冲突"));
            }
            attrs.hints.inline = self.attrs.hints.inline;
            attrs.inline = true;
        }
        attrs.hints.cold |= self.attrs.hints.cold;
        attrs.hints.noarc |= self.attrs.hints.noarc;
        if let Some(group) = self.attrs.kernel {
            if attrs.kernel.is_some_and(|other| other != group) {
                return Err(mismatch(name, "工作组维度不一致"));
            }
            attrs.kernel = Some(group);
        }
        if let Some(export) = &self.attrs.export {
            if attrs.export.as_ref().is_some_and(|s| s != export) {
                return Err(mismatch(name, "导出名冲突"));
            }
            attrs.export = Some(export.clone());
            attrs.hints.exported = true;
        }
        attrs.comptime |= self.attrs.comptime;
        if attrs.kernel.is_some()
            && (attrs.comptime || attrs.export.is_some() || attrs.inline || attrs.hints.cold)
        {
            return Err(mismatch(name, "GPU 内核与宿主函数属性冲突"));
        }
        Ok(())
    }
}

fn diagnostic(name: &Name, zh: &str, en: &str) -> Diagnostic {
    Diagnostic {
        span: name.span.clone(),
        message: format!("{zh} {} / {en} {}", name.text, name.text).into(),
        help: "在同一模块的 .vl 文件中提供唯一实现，并与 .vlh 声明保持一致 / Provide exactly one matching implementation in the module's .vl files",
    }
}
fn mismatch(name: &Name, info: &str) -> Diagnostic {
    diagnostic(
        name,
        &format!("头文件声明与实现签名不一致（{info}）"),
        "Header signature mismatch for",
    )
}

fn signature(
    expected: &Signature,
    a: &[GenericParam],
    actual: &mut Signature,
    b: &[GenericParam],
) -> Result<(), Diagnostic> {
    if expected.is_async != actual.is_async
        || expected.params.len() != actual.params.len()
        || kinds(&expected.generics) != kinds(&actual.generics)
    {
        return Err(mismatch(&actual.name, "异步标记、形参数量或泛型数量"));
    }
    let a = [a, &expected.generics].concat();
    let b = [b, &actual.generics].concat();
    if constraints(&a, &expected.bounds) != constraints(&b, &actual.bounds) {
        return Err(mismatch(&actual.name, "泛型约束"));
    }
    let result =
        |g: &[GenericParam], s: &Signature| s.result.as_ref().map_or(Ty::Unit, |t| types(g, t));
    if result(&a, expected) != result(&b, actual) {
        let mut d = mismatch(&actual.name, "返回类型");
        if let Some(t) = &actual.result {
            d.span = t.span.clone();
        }
        return Err(d);
    }
    for (p, q) in expected.params.iter().zip(&mut actual.params) {
        if p.name.text != q.name.text
            || p.mode != q.mode
            || p.owned != q.owned
            || p.implicit_mut != q.implicit_mut
            || p.ty.as_ref().map(|t| types(&a, t)) != q.ty.as_ref().map(|t| types(&b, t))
        {
            let mut d = mismatch(&actual.name, "参数名称、借用方式或类型");
            d.span = q.span.clone();
            return Err(d);
        }
        match (&p.default, &q.default) {
            (Some(expr), None) => q.default = Some(expr.clone()),
            (None, None) => {}
            (x, y) => {
                let mut x = x.clone();
                let mut y = y.clone();
                map_spans(&mut x, |s| *s = 0..0);
                map_spans(&mut y, |s| *s = 0..0);
                if x != y {
                    let mut d = mismatch(&actual.name, "默认值");
                    d.span = q.span.clone();
                    return Err(d);
                }
            }
        }
    }
    Ok(())
}

fn type_head(kind: &ItemKind) -> Option<(&'static str, &TypeHeader)> {
    match kind {
        ItemKind::Struct { header, .. } => Some(("struct", header)),
        ItemKind::Class { header, .. } => Some(("class", header)),
        ItemKind::Enum { header, .. } => Some(("enum", header)),
        ItemKind::Trait { header, .. } => Some(("trait", header)),
        _ => None,
    }
}

struct Linker<'a> {
    declarations: BTreeMap<Key, Prototype>,
    diagnostics: Vec<Diagnostic>,
    paired: &'a mut dyn FnMut(&Name, &Name),
}

impl Linker<'_> {
    fn declare(&mut self, owner: Option<Owner>, attrs: &Attributes, public: bool, head: Head) {
        let proto = Prototype {
            attrs: attrs.clone(),
            public,
            head,
            matched: false,
        };
        let key = (owner, proto.name().text.clone());
        if let std::collections::btree_map::Entry::Vacant(e) = self.declarations.entry(key) {
            e.insert(proto);
        } else {
            self.diagnostics.push(diagnostic(
                proto.name(),
                "重复的前向声明",
                "Duplicate forward declaration of",
            ));
        }
    }

    fn collect(&mut self, item: &mut Item) -> bool {
        if let ItemKind::Impl {
            generics,
            target,
            trait_ty,
            bounds,
            methods,
        } = &mut item.kind
        {
            if methods.iter().all(|m| !m.attrs.forward) {
                return true;
            }
            let owner = Owner::new(generics, target, trait_ty, bounds);
            methods.retain(|m| {
                if !m.attrs.forward {
                    return true;
                }
                self.declare(
                    Some(owner.clone()),
                    &m.attrs,
                    m.public,
                    Head::Function(generics.clone(), m.function.signature.clone()),
                );
                false
            });
            return !methods.is_empty();
        }
        if !item.attrs.forward {
            return true;
        }
        let head = if let Some((kind, header)) = type_head(&item.kind) {
            Head::Type(kind, header.clone())
        } else if let ItemKind::Function(f) = &item.kind {
            Head::Function(vec![], f.signature.clone())
        } else {
            return true;
        };
        self.declare(None, &item.attrs, item.public, head);
        false
    }

    fn function(
        &mut self,
        owner: Option<Owner>,
        outer: &[GenericParam],
        attrs: &mut Attributes,
        public: &mut bool,
        f: &mut Function,
    ) {
        let name = &f.signature.name;
        let Some(proto) = self.declarations.get_mut(&(owner, name.text.clone())) else {
            return;
        };
        if proto.matched {
            self.diagnostics
                .push(diagnostic(name, "重复实现", "Duplicate implementation of"));
            return;
        }
        if let Err(d) = proto.merge(name, attrs, public) {
            self.diagnostics.push(d);
            return;
        }
        if let Head::Function(g, s) = &proto.head {
            if f.external.is_some() || f.test {
                self.diagnostics
                    .push(mismatch(name, "实现不能使用 @extern 或 @test"));
            } else if let Err(d) = signature(s, g, &mut f.signature, outer) {
                self.diagnostics.push(d);
            } else {
                (self.paired)(proto.name(), &f.signature.name);
            }
        } else {
            self.diagnostics.push(mismatch(name, "声明类别"));
        }
    }

    fn definition(&mut self, item: &mut Item) {
        match &mut item.kind {
            ItemKind::Function(f) => self.function(None, &[], &mut item.attrs, &mut item.public, f),
            ItemKind::Impl {
                generics,
                target,
                trait_ty,
                bounds,
                methods,
            } => {
                let owner = Owner::new(generics, target, trait_ty, bounds);
                for m in methods {
                    self.function(
                        Some(owner.clone()),
                        generics,
                        &mut m.attrs,
                        &mut m.public,
                        &mut m.function,
                    );
                }
            }
            _ => {
                let Some((kind, h)) = type_head(&item.kind) else {
                    return;
                };
                let Some(proto) = self.declarations.get_mut(&(None, h.name.text.clone())) else {
                    return;
                };
                if proto.matched {
                    self.diagnostics.push(diagnostic(
                        &h.name,
                        "重复实现",
                        "Duplicate implementation of",
                    ));
                    return;
                }
                if let Err(d) = proto.merge(&h.name, &mut item.attrs, &mut item.public) {
                    self.diagnostics.push(d);
                    return;
                }
                if !matches!(&proto.head,Head::Type(k,p) if *k==kind &&
                    kinds(&p.generics)==kinds(&h.generics) && constraints(&p.generics,&p.bounds)==constraints(&h.generics,&h.bounds))
                {
                    self.diagnostics
                        .push(mismatch(&h.name, "类型类别、泛型数量或约束"));
                } else {
                    (self.paired)(proto.name(), &h.name);
                }
            }
        }
    }
}

/// 对已完成条件裁剪与宏展开的同一模块调用一次。成功后名称收集器只会看到定义。
pub fn link(module: &mut Module) -> Vec<Diagnostic> {
    link_with_pairs(module, |_, _| {})
}

/// 让编辑器按编译器的模块、方法归属与签名规则索引匹配成功的声明和实现。
pub fn link_with_pairs(
    module: &mut Module,
    mut paired: impl FnMut(&Name, &Name),
) -> Vec<Diagnostic> {
    let mut linker = Linker {
        declarations: BTreeMap::new(),
        diagnostics: Vec::new(),
        paired: &mut paired,
    };
    module.items.retain_mut(|item| linker.collect(item));
    if !linker.declarations.is_empty() {
        for item in &mut module.items {
            linker.definition(item);
        }
    }
    for proto in linker.declarations.values().filter(|p| !p.matched) {
        linker.diagnostics.push(diagnostic(
            proto.name(),
            "缺少实现",
            "Missing implementation for",
        ));
    }
    linker.diagnostics.sort_by_key(|d| d.span.start);
    linker.diagnostics
}
