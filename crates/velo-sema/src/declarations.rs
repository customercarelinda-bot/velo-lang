//! 第一遍登记所有名义类型，第二遍解析布局和签名，最后验证实现。
use super::*;

pub(crate) type Bounds = Vec<(Ty, Ty)>;

// The alias stack alone cannot bound expansion: A = (B, B) doubles the
// work at every level, and A[T] = (T, T) doubles an already resolved T.
#[derive(Default)]
struct Expansion {
    chain: Vec<String>,
    depth: usize,
    nodes: usize,
    failed: bool,
}

impl Expansion {
    fn charge(&mut self, depth: usize) -> bool {
        self.nodes += 1;
        depth <= 96 && self.nodes <= 8192
    }

    fn substitution_fits(&mut self, ty: &Ty, depth: usize) -> bool {
        if !self.charge(depth) {
            return false;
        }
        match ty {
            Ty::Named(_, args) => args.iter().all(|t| self.substitution_fits(t, depth + 1)),
            Ty::Fn(args, result) => {
                args.iter()
                    .all(|(_, t)| self.substitution_fits(t, depth + 1))
                    && self.substitution_fits(result, depth + 1)
            }
            _ => true,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Def<'a> {
    pub item: &'a Item,
    pub params: Vec<String>,
    pub bounds: Bounds,
    pub fields: Vec<(Name, bool, Ty)>,
    pub variants: BTreeMap<String, Vec<Ty>>,
    pub requirements: BTreeMap<String, Sig>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Scope {
    pub types: Subst,
    pub bounds: Bounds,
}

#[derive(Clone, Debug)]
pub(crate) struct Sig {
    pub hints: Hints,
    pub inline: bool,
    pub comptime: bool,
    pub params: std::sync::Arc<[Param]>,
    pub id: String,
    pub generics: Vec<String>,
    pub outer: usize,
    pub inputs: Vec<(Borrow, Ty)>,
    pub result: Ty,
    pub is_async: bool,
    pub receiver: bool,
    pub bounds: Bounds,
    pub owner: Option<Ty>,
    pub public: bool,
    pub span: Span,
}

impl Sig {
    pub fn subst(&self, s: &Subst) -> Self {
        Self {
            inputs: self.inputs.iter().map(|(b, t)| (*b, t.subst(s))).collect(),
            result: self.result.subst(s),
            owner: self.owner.as_ref().map(|t| t.subst(s)),
            bounds: replace_bounds(&self.bounds, s),
            ..self.clone()
        }
    }
    pub fn output(&self) -> Ty {
        if self.is_async {
            named("Future", vec![self.result.clone()])
        } else {
            self.result.clone()
        }
    }
}

pub(crate) fn replace_bounds(bounds: &Bounds, s: &Subst) -> Bounds {
    bounds
        .iter()
        .map(|(t, b)| (t.subst(s), b.subst(s)))
        .collect()
}

#[derive(Clone)]
pub(crate) struct Implementation {
    pub span: Span,
    pub target: Ty,
    pub interface: Option<Ty>,
    pub bounds: Bounds,
    pub methods: BTreeMap<String, String>,
}

pub(crate) fn parameters(names: &[String]) -> Subst {
    names
        .iter()
        .map(|s| (s.clone(), Ty::Param(s.clone())))
        .collect()
}

fn generic_names(params: &[GenericParam]) -> Vec<String> {
    params.iter().map(dimensions::key).collect()
}

impl<'a> World<'a> {
    pub fn collect(&mut self, module: &'a Module) {
        for item in &module.items {
            let (n, g) = match &item.kind {
                ItemKind::Struct { header, .. }
                | ItemKind::Class { header, .. }
                | ItemKind::Trait { header, .. }
                | ItemKind::Enum { header, .. } => (&header.name, &header.generics),
                ItemKind::Alias { name, generics, .. } => (name, generics),
                _ => continue,
            };
            self.unique(g.iter().map(|p| &p.name));
            let id = self.names.qualify(n.span.start, &n.text);
            if !id.contains('.')
                && id != "FixedVec"
                && prelude::type_info(&id).is_some()
                && prelude::predefined(&id)
            {
                self.error(
                    &n.span,
                    "类型与预导入类型同名 / Type conflicts with a predeclared type",
                    "重命名该类型或放入子模块 / Rename the type or put it in a submodule",
                );
                continue;
            }
            self.defs.insert(
                id,
                Def {
                    item,
                    params: generic_names(g),
                    bounds: vec![],
                    fields: vec![],
                    variants: BTreeMap::new(),
                    requirements: BTreeMap::new(),
                },
            );
        }
        for id in self.defs.keys().cloned().collect::<Vec<_>>() {
            let mut def = self.defs[&id].clone();
            let mut env = parameters(&def.params);
            let visible = def.item.public;
            match &def.item.kind {
                ItemKind::Alias { ty, .. } => {
                    self.ty(ty, &env, visible);
                }
                ItemKind::Struct { header, fields } | ItemKind::Class { header, fields } => {
                    def.bounds = self.bounds(&header.bounds, &env, visible);
                    self.unique(fields.iter().map(|f| &f.name));
                    for field in fields {
                        if let TypeKind::Borrow { region, .. } = &field.ty.kind {
                            if region.is_none() {
                                self.error(&field.ty.span, "引用字段必须标注区域 / Missing region label on borrowed field",
                                    "使用 ref[arena] T 声明字段 / Declare the field as ref[arena] T");
                            }
                        }
                        let ty = self.declared_ty(
                            &field.ty,
                            &env,
                            visible && field.public,
                            def.item.attrs.repr_c,
                        );
                        if matches!(field.ty.kind, TypeKind::Borrow { .. })
                            && !matches!(&ty, Ty::Named(..) | Ty::Error)
                        {
                            self.error(&field.ty.span,"引用字段需要区域记录或向量 / Borrowed field needs a region record or vector",
                                "将标量直接存入字段 / Store a scalar by value");
                        }
                        def.fields.push((field.name.clone(), field.public, ty));
                    }
                }
                ItemKind::Enum { header, variants } => {
                    def.bounds = self.bounds(&header.bounds, &env, visible);
                    self.unique(variants.iter().map(|v| &v.name));
                    for v in variants {
                        def.variants.insert(
                            v.name.text.clone(),
                            v.payload
                                .iter()
                                .map(|t| self.ty(t, &env, visible))
                                .collect(),
                        );
                    }
                }
                ItemKind::Trait {
                    header,
                    requirements,
                } => {
                    env.insert("Self".into(), Ty::Param("Self".into()));
                    def.bounds = self.bounds(&header.bounds, &env, visible);
                    self.unique(requirements.iter().map(|r| &r.name));
                    for r in requirements {
                        let scope = Scope {
                            types: env.clone(),
                            bounds: vec![],
                        };
                        let sig = self.signature(
                            r,
                            format!("{id}.{}", r.name.text),
                            &scope,
                            &[],
                            visible,
                            false,
                        );
                        def.requirements.insert(r.name.text.clone(), sig);
                    }
                }
                _ => {}
            }
            self.defs.insert(id, def);
        }
        for item in &module.items {
            match &item.kind {
                ItemKind::Global { name, ty, .. } => {
                    let ty = self.ty(ty, &Subst::new(), item.public);
                    self.globals
                        .insert(self.names.qualify(name.span.start, &name.text), ty);
                }
                ItemKind::Function(f) => {
                    let n = &f.signature.name;
                    let id = self.names.qualify(n.span.start, &n.text);
                    if let Some(group) = item.attrs.kernel {
                        self.collect_kernel(id, f, group);
                        continue;
                    }
                    let mut sig = self.signature(
                        &f.signature,
                        id.clone(),
                        &Scope::default(),
                        &[],
                        item.public,
                        f.is_extern_c(),
                    );
                    sig.inline = item.attrs.inline;
                    sig.hints = item.attrs.hints;
                    if let Some(export) = &item.attrs.export {
                        if !sig.generics.is_empty()
                            || sig.is_async
                            || f.external.is_some()
                            || sig.inputs.iter().any(|(mode, t)| {
                                *mode != Borrow::Value
                                    || !matches!(
                                        t,
                                        Ty::Int | Ty::UInt | Ty::Float | Ty::Char | Ty::Bool
                                    )
                            })
                            || !matches!(
                                sig.result,
                                Ty::Int | Ty::UInt | Ty::Float | Ty::Char | Ty::Bool | Ty::Unit
                            )
                            || sig.params.iter().any(|p| {
                                p.owned
                                    || p.ty
                                        .as_ref()
                                        .is_some_and(|t| matches!(t.kind, TypeKind::Borrow { .. }))
                            })
                            || f.signature
                                .result
                                .as_ref()
                                .is_some_and(|t| matches!(t.kind, TypeKind::Borrow { .. }))
                        {
                            self.error(&f.signature.span, "无效的导出签名 / Invalid export signature", "仅导出参数和结果为标量的非泛型函数 / Export a non-generic function with scalar parameters and a scalar or Unit result");
                        } else if matches!(
                            export.as_str(),
                            "memory"
                                | "_start"
                                | "velo_main"
                                | "velo_alloc"
                                | "velo_input"
                                | "velo_output_ptr"
                                | "velo_output_len"
                        ) {
                            self.error(
                                &f.signature.span,
                                "导出名与运行时冲突 / Reserved export name",
                                "为导出函数选择其他名称 / Choose a different export name",
                            );
                        } else if self.out.exports.values().any(|name| name == export) {
                            self.error(
                                &f.signature.span,
                                "导出名称重复 / Duplicate export name",
                                "为每个导出指定不同名称 / Give each export a unique name",
                            );
                        } else {
                            self.out.exports.insert(id.clone(), export.clone());
                        }
                    }
                    if f.is_extern_c() {
                        self.validate_c_signature(&sig, f);
                    } else {
                        noarc::implicit_views(&mut sig);
                    }
                    sig.comptime = item.attrs.comptime;
                    if f.external.is_some()
                        && !f.is_extern_c()
                        && !self.names.module_at(item.span.start).starts_with("std.")
                    {
                        self.error(&item.span,"外部绑定仅限标准库 / External bindings are restricted to the standard library","从 std 模块导入公开函数 / Import a public standard library function");
                    }
                    if (id == "main" || f.test)
                        && (sig.is_async
                            || !sig.generics.is_empty()
                            || !sig.inputs.is_empty()
                            || sig.result != Ty::Unit)
                    {
                        self.error(&f.signature.span,"无效的入口签名 / Invalid entry signature","使用同步的 fn main(): / Declare a synchronous fn main(): returning Unit");
                    }
                    self.funcs.insert(id, (sig, f));
                }
                ItemKind::Impl {
                    generics,
                    trait_ty,
                    target,
                    bounds,
                    methods,
                } => {
                    self.unique(generics.iter().map(|p| &p.name));
                    self.unique(methods.iter().map(|m| &m.function.signature.name));
                    let outer = generic_names(generics);
                    let mut env = parameters(&outer);
                    let target = self.ty(target, &env, false);
                    env.insert("Self".into(), target.clone());
                    let interface = trait_ty
                        .as_ref()
                        .map(|t| self.annotation(t, &env, false, true, &mut Expansion::default()));
                    let bounds = self.bounds(bounds, &env, false);
                    let scope = Scope {
                        types: env,
                        bounds: bounds.clone(),
                    };
                    let mut methods_by_name = BTreeMap::new();
                    for method in methods {
                        let f = &method.function;
                        let name = &f.signature.name.text;
                        if f.external.is_some()
                            && (self.names.module_at(method.span.start) != "std.simd"
                                || target.simd_scalar().is_none()
                                || interface.is_some())
                        {
                            self.error(&method.span,
                                "内建方法仅限 std.simd / Intrinsic methods are restricted to std.simd",
                                "从 std.simd 导入向量类型，普通方法应编写函数体 / Import a vector type or provide a method body");
                        }
                        if name == "__drop__" && target.simd_scalar().is_some() {
                            self.error(
                                &method.span,
                                "向量值不能声明析构 / SIMD values cannot have destructors",
                                "将资源封装在单独的结构体中 / Own resources in a separate record",
                            );
                        }
                        let prefix = interface
                            .as_ref()
                            .map_or_else(|| target.to_string(), |t| format!("<{target} as {t}>"));
                        let id = format!("{prefix}.{name}");
                        let public = interface
                            .as_ref()
                            .map_or(method.public, |t| self.exported(t));
                        let sig = self.signature(
                            &f.signature,
                            id.clone(),
                            &scope,
                            &outer,
                            public && self.exported(&target),
                            false,
                        );
                        let mut sig = Sig {
                            public,
                            inline: method.attrs.inline,
                            hints: method.attrs.hints,
                            comptime: method.attrs.comptime,
                            ..sig
                        };
                        noarc::implicit_views(&mut sig);
                        self.check_operator(name, &sig, &target, interface.is_some());
                        if name == "__drop__" {
                            let mut captured = BTreeSet::new();
                            target.visit_params(&mut |name| {
                                captured.insert(name.to_owned());
                            });
                            let record = matches!(&target, Ty::Named(n, _) if self.defs.get(n)
                                .is_some_and(|d| matches!(d.item.kind, ItemKind::Struct { .. } | ItemKind::Class { .. })));
                            if !record
                                || interface.is_some()
                                || !sig.receiver
                                || !matches!(sig.params.as_ref(), [p] if p.mode == Borrow::RefMut)
                                || !f.signature.generics.is_empty()
                                || !f.signature.bounds.is_empty()
                                || outer.iter().any(|name| !captured.contains(name))
                                || sig.result != Ty::Unit
                                || sig.is_async
                                || sig.comptime
                                || f.external.is_some()
                                || flow::is_generator(f)
                            {
                                self.error(
                                    &sig.span,
                                    "析构方法签名错误 / Invalid __drop__ signature",
                                    "在结构体或类的固有 impl 中定义 fn __drop__(mut self) / Define fn __drop__(mut self) on a struct or class",
                                );
                            }
                        }
                        self.funcs.insert(id.clone(), (sig, f));
                        methods_by_name.insert(name.clone(), id);
                    }
                    self.register_impl(
                        Implementation {
                            span: item.span.clone(),
                            target,
                            interface,
                            bounds,
                            methods: methods_by_name,
                        },
                        &item.span,
                    );
                }
                _ => {}
            }
        }
        self.validate_c_layouts();
    }

    fn unique<'n>(&mut self, names: impl IntoIterator<Item = &'n Name>) {
        let mut seen = BTreeSet::new();
        for n in names {
            if !seen.insert(&n.text) {
                self.duplicate(n);
            }
        }
    }

    fn exported(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named(n, _) => self.defs.get(n).is_none_or(|d| d.item.public),
            _ => true,
        }
    }

    pub(crate) fn signature(
        &mut self,
        sig: &Signature,
        id: String,
        scope: &Scope,
        outer: &[String],
        public: bool,
        c_abi: bool,
    ) -> Sig {
        let mut types = scope.types.clone();
        let mut generics = outer.to_vec();
        self.unique(sig.params.iter().map(|p| &p.name));
        for g in &sig.generics {
            let key = dimensions::key(g);
            if types.contains_key(&g.text) || types.contains_key(&format!("#{}", g.text)) {
                self.duplicate(g);
            }
            types.insert(key.clone(), Ty::Param(key.clone()));
            generics.push(key);
        }
        let inputs = sig
            .params
            .iter()
            .map(|p| {
                let ty = match &p.ty {
                    Some(t) => self.declared_ty(t, &types, public, c_abi),
                    None => types.get("Self").cloned().unwrap_or(Ty::Error),
                };
                let mode = if c_abi
                    || p.owned
                    || sig.is_async
                    || p.mode != Borrow::Value
                    || self.linear(&ty)
                {
                    p.mode
                } else if p.ty.is_none() && self.receivers.contains(&p.name.span.start) {
                    Borrow::RefMut
                } else if p.ty.is_none() || self.shared_input(&ty) {
                    Borrow::Ref
                } else {
                    Borrow::Value
                };
                (mode, ty)
            })
            .collect();
        let result = sig
            .result
            .as_ref()
            .map_or(Ty::Unit, |t| self.declared_ty(t, &types, public, c_abi));
        let mut bounds = scope.bounds.clone();
        bounds.extend(self.bounds(&sig.bounds, &types, public));
        Sig {
            inline: false,
            hints: Default::default(),
            comptime: false,
            params: sig.params.clone().into(),
            id,
            generics,
            outer: outer.len(),
            inputs,
            result,
            is_async: sig.is_async,
            receiver: sig.params.first().is_some_and(|p| p.ty.is_none()),
            bounds,
            owner: scope.types.get("Self").cloned(),
            public,
            span: sig.span.clone(),
        }
    }

    fn bounds(&mut self, bounds: &[Bound], env: &Subst, public: bool) -> Bounds {
        let mut out = vec![];
        for b in bounds {
            let Some(param) = env.get(&b.parameter.text) else {
                self.error(
                    &b.parameter.span,
                    "约束引用了未知类型参数 / Unknown type parameter in bound",
                    "在方括号内声明该类型参数 / Declare the parameter in the generic list",
                );
                continue;
            };
            for interface in &b.traits {
                let bound =
                    self.annotation(interface, env, public, true, &mut Expansion::default());
                out.push((param.clone(), bound));
            }
        }
        out
    }

    pub fn ty(&mut self, ty: &Type, env: &Subst, public: bool) -> Ty {
        self.annotation(ty, env, public, false, &mut Expansion::default())
    }

    fn expansion_error(&mut self, ty: &Type, expansion: &mut Expansion) -> Ty {
        if !expansion.failed {
            self.error(
                &ty.span,
                "类型展开过深或过大 / Type expansion limit exceeded",
                "减少重复的类型别名或泛型嵌套 / Reduce repeated aliases or generic nesting",
            );
            expansion.failed = true;
        }
        Ty::Error
    }

    fn annotation(
        &mut self,
        ty: &Type,
        env: &Subst,
        public: bool,
        interface: bool,
        expansion: &mut Expansion,
    ) -> Ty {
        if expansion.failed || !expansion.charge(expansion.depth + 1) {
            return self.expansion_error(ty, expansion);
        }
        expansion.depth += 1;
        let result = self.annotation_inner(ty, env, public, interface, expansion);
        expansion.depth -= 1;
        if expansion.failed { Ty::Error } else { result }
    }

    fn annotation_inner(
        &mut self,
        ty: &Type,
        env: &Subst,
        public: bool,
        interface: bool,
        aliases: &mut Expansion,
    ) -> Ty {
        let (path, args) = match &ty.kind {
            TypeKind::Borrow { inner, .. } => {
                return self.annotation(inner, env, public, interface, aliases);
            }
            TypeKind::Function { params, result } => {
                let inputs = params
                    .iter()
                    .map(|p| (p.mode, self.annotation(&p.ty, env, public, false, aliases)))
                    .collect();
                let result = self.annotation(result, env, public, false, aliases);
                return Ty::Fn(inputs, Box::new(result));
            }
            TypeKind::Named { path, args } => (path, args),
            TypeKind::Const(_) => {
                self.error(
                    &ty.span,
                    "需要类型而非常量 / Expected a type, found a constant",
                    "为类型参数传入 Int 等类型 / Supply a type such as Int",
                );
                return Ty::Error;
            }
        };
        let raw = path_text(path);
        if !interface && raw.starts_with("$Tuple") {
            return named(
                &raw,
                args.iter()
                    .map(|a| self.annotation(a, env, public, false, aliases))
                    .collect(),
            );
        }
        if let Some(t) = env.get(&raw) {
            if !args.is_empty() || interface {
                self.bad_type(&ty.span);
                return Ty::Error;
            }
            if !aliases.substitution_fits(t, aliases.depth) {
                return self.expansion_error(ty, aliases);
            }
            return t.clone();
        }
        let id = match self.names.resolve(ty.span.start, &raw) {
            Ok(name) => name,
            Err(_) if raw == "Error" && self.defs.contains_key("std.error.Error") => {
                "std.error.Error".to_owned()
            }
            Err(_) if prelude::predefined(&raw) => raw.clone(),
            Err(mut d) => {
                d.span = ty.span.clone();
                self.out.diagnostics.push(d);
                return Ty::Error;
            }
        };
        if let Some(def) = self.defs.get(&id).cloned() {
            let module = self.names.module_at(ty.span.start);
            if public
                && (!def.item.public
                    || ((module.is_empty() || self.names.public_path(module))
                        && !self.names.public_path(&id)))
            {
                self.error(&ty.span,format!("公开接口泄漏私有类型 {id} / Public interface exposes private type {id}"),
                    "将类型声明为 pub 或缩小接口可见性 / Export the type or make the interface private");
            }
            if def.params.len() != args.len() {
                self.arity(&ty.span, def.params.len(), args.len());
                return Ty::Error;
            }
            if matches!(def.item.kind, ItemKind::Trait { .. }) != interface {
                self.bad_type(&ty.span);
                return Ty::Error;
            }
            let args: Vec<_> = args
                .iter()
                .zip(&def.params)
                .map(|(arg, param)| {
                    if param.starts_with('#') {
                        self.dimension_arg(arg, env)
                    } else {
                        self.annotation(arg, env, public, false, aliases)
                    }
                })
                .collect();
            if let ItemKind::Alias { ty: inner, .. } = &def.item.kind {
                if aliases.chain.contains(&id) || aliases.chain.len() >= 48 {
                    self.error(
                        &ty.span,
                        "循环或过深的类型别名 / Cyclic or too deeply nested alias",
                        "拆开别名并消除循环 / Break the alias cycle",
                    );
                    return Ty::Error;
                }
                aliases.chain.push(id);
                let param_map = def.params.into_iter().zip(args).collect();
                let value = self.annotation(inner, &param_map, public, false, aliases);
                aliases.chain.pop();
                return value;
            }
            return named(&id, args);
        }
        if self.names.is_module(ty.span.start, &raw) {
            if !interface && args.is_empty() && raw == "str" && id == "std.str" {
                return Ty::String;
            }
            self.bad_type(&ty.span);
            return Ty::Error;
        }
        let n = prelude::short(&id);
        if let Some((count, is_trait)) = prelude::type_info(n) {
            if count != args.len() {
                self.arity(&ty.span, count, args.len());
                return Ty::Error;
            }
            if is_trait == interface || n == "Iterator" {
                if matches!(n, "Array" | "FixedVec") {
                    let elem = self.annotation(&args[0], env, public, false, aliases);
                    let len = self.dimension_arg(&args[1], env);
                    return named("Array", vec![elem, len]);
                }
                let args = args
                    .iter()
                    .map(|a| {
                        if let TypeKind::Named { path, args } = &a.kind {
                            if args.is_empty() {
                                if let Some(ty) = gpu::host_element(&id, &path_text(path)) {
                                    return ty;
                                }
                            }
                        }
                        self.annotation(a, env, public, false, aliases)
                    })
                    .collect();
                if prelude::opaque(&id) {
                    return named(&id, args);
                }
                return Ty::primitive(n).unwrap_or_else(|| named(n, args));
            }
        }
        self.bad_type(&ty.span);
        Ty::Error
    }

    fn bad_type(&mut self, span: &Span) {
        self.error(span,"类型或约束的种类不正确 / Invalid type or trait in this position",
            "约束中使用 trait，值位置使用具体类型 / Use a trait for bounds and a concrete type for values");
    }
    pub fn arity(&mut self, span: &Span, want: usize, got: usize) {
        self.error(span,format!("需要 {want} 个类型实参，实际为 {got} 个 / Expected {want} type arguments, found {got}"),
            "按声明顺序提供全部类型实参 / Supply all type arguments in order");
    }
}
