//! 先用刚性形参验证泛型定义，再从具体函数出发按调用边生成实例。
//! 入队前按规范名和类型实参去重，因此普通递归和相互递归只处理一次。
use super::*;
use crate::body::Body;

impl Analysis {
    /// Attribute a schema error to the user, even through nested generic
    /// wrappers such as excel.read_sheet_as → csv.rows_as → decode_row.
    pub(super) fn codec_call_site(&self, instance: &Instance) -> Span {
        let mut pending = VecDeque::from([instance.symbol.as_str()]);
        let mut seen = BTreeSet::new();
        while let Some(target) = pending.pop_front() {
            if !seen.insert(target) {
                continue;
            }
            for caller in self.instances.values() {
                for (&(start, end), callee) in &caller.calls {
                    if callee != target {
                        continue;
                    }
                    if !caller.module.starts_with("std.") {
                        return start..end;
                    }
                    pending.push_back(&caller.symbol);
                }
            }
        }
        instance.span.clone()
    }
}

impl<'a> World<'a> {
    pub fn reference(&self, t: &Ty) -> bool {
        match t {
            Ty::String => true,
            Ty::Named(n, _) => {
                matches!(n.as_str(), "Vec" | "Map" | "Future" | "Task")
                    || prelude::opaque(n)
                    || self.has_operator(t, "__drop__")
                    || self
                        .defs
                        .get(n)
                        .is_some_and(|d| matches!(d.item.kind, ItemKind::Class { .. }))
            }
            _ => false,
        }
    }

    pub fn instantiate(&mut self, mut queries: Option<&mut incremental::Queries>) {
        let root = queries.as_ref().and_then(|q| q.root.clone());
        if let Some(id) = &root {
            match self.funcs.get(id) {
                Some((sig, _)) if sig.generics.is_empty() => {}
                other => {
                    let span = other.map_or(0..0, |(sig, _)| sig.span.clone());
                    self.error(&span,
                        format!("无效的查询入口 {id} / Invalid query entry {id}"),
                        "指定非泛型函数的完整名称 / Supply the qualified name of a non-generic function");
                    return;
                }
            }
        }
        // 完成所有实现的登记后再检查 trait 自身的 where 子句，允许后置实现。
        for imp in self.implementations.clone() {
            if let Some(Ty::Named(ref name, ref args)) = imp.interface {
                if let Some(def) = self.defs.get(name) {
                    let mut env: Subst = def
                        .params
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    env.insert("Self".into(), imp.target.clone());
                    for (param, bound) in replace_bounds(&def.bounds, &env) {
                        self.check_bound(&param, &bound, &imp.bounds, &imp.span);
                    }
                }
            }
        }
        for (id, def) in self.defs.clone() {
            if matches!(
                def.item.kind,
                ItemKind::Struct { .. } | ItemKind::Enum { .. } | ItemKind::Class { .. }
            ) {
                let ty = named(&id, def.params.iter().cloned().map(Ty::Param).collect());
                // Validate the entire inline footprint before specializing.
                // A branching recursive declaration has exponentially many
                // paths. Do not keep following siblings after a failed path.
                let mut remaining = 32_768;
                if !self.validate_layout(&ty, &def.item.span, &mut vec![], &mut remaining) {
                    return;
                }
                for (_, _, t) in &def.fields {
                    self.validate_type(t, &def.bounds, &def.item.span);
                }
                for t in def.variants.values().flatten() {
                    self.validate_type(t, &def.bounds, &def.item.span);
                }
                if root.is_none() {
                    self.layout(&ty, &def.item.span, 0);
                }
            }
        }
        for (id, t) in self.globals.clone() {
            let span = self
                .initializers
                .get(&id)
                .map(|init| init.1.span.clone())
                .unwrap_or_default();
            self.layout(&t, &span, 0);
        }
        for (id, (sig, f)) in self.funcs.clone() {
            if sig.comptime
                && (sig.is_async
                    || f.external.is_some()
                    || flow::is_generator(f)
                    || sig.inputs.iter().any(|(mode, _)| *mode == Borrow::RefMut))
            {
                self.error(&sig.span,"无效的编译期函数签名 / Invalid comptime function signature","使用同步、无可写参数的函数体 / Use a synchronous definition without mutable parameters");
            }
            if sig.generics.is_empty() {
                if root.as_ref().is_none_or(|entry| entry == &id) {
                    self.enqueue(id, vec![], 0, &sig.span);
                }
            } else if root.is_none() {
                self.check_template(queries.as_deref_mut(), sig, f);
            }
        }
        let mut templates = BTreeSet::new();
        while let Some((id, args, depth)) = self.pending.pop_front() {
            let (sig, f) = self.funcs[&id].clone();
            if root.is_some() && !sig.generics.is_empty() && templates.insert(id) {
                self.check_template(queries.as_deref_mut(), sig.clone(), f);
            }
            self.typecheck_fn(queries.as_deref_mut(), sig, f, args, depth, true);
        }
    }

    fn check_template(
        &mut self,
        queries: Option<&mut incremental::Queries>,
        sig: Sig,
        f: &Function,
    ) {
        // 常量泛型和 comptime 模板在获得具体实参后检查，届时元素运算与维度均已确定。
        if !sig.comptime && !sig.generics.iter().any(|n| n.starts_with('#')) {
            let args = sig.generics.iter().cloned().map(Ty::Param).collect();
            self.typecheck_fn(queries, sig, f, args, 0, false);
        }
    }

    pub(crate) fn validate_comptime_calls(&mut self, uses: constant::Uses) {
        for ((id, args), span) in uses {
            let sig = &self.funcs[&id].0;
            let substitution = sig
                .generics
                .iter()
                .cloned()
                .zip(args.iter().cloned())
                .collect();
            for (actual, bound) in replace_bounds(&sig.bounds, &substitution) {
                self.check_bound(&actual, &bound, &vec![], &span);
            }
            self.enqueue(id, args, 0, &span);
        }
    }

    pub(crate) fn enqueue(&mut self, id: String, args: Vec<Ty>, depth: usize, span: &Span) {
        if !args.iter().all(Ty::concrete) || !self.funcs.contains_key(&id) {
            return;
        }
        let key = specialize(&id, &args);
        // 深度约束针对扩张的泛型实例。按需遍历普通函数应等价于全包深度零入队。
        let depth = if args.is_empty() { 0 } else { depth };
        // 即使上一调用者已经排队此实例，也要记录当前调用者的边。
        if let Some(trace) = &mut self.trace {
            trace.enqueue(&id, &args, depth);
        }
        if self.scheduled.contains(&key) {
            return;
        }
        if depth > 48 || key.len() > 8192 || self.scheduled.len() >= 16384 {
            self.error(span,"泛型实例化递归过深或规模过大 / Excessive generic instantiation",
                "避免在递归调用中不断扩大类型实参 / Avoid growing type arguments in recursive calls");
            return;
        }
        self.scheduled.insert(key);
        self.pending.push_back((id, args, depth));
    }

    pub(crate) fn check_body(
        &mut self,
        sig: Sig,
        f: &Function,
        args: Vec<Ty>,
        depth: usize,
        emit: bool,
        env: &mut local::Environment,
    ) -> Vec<(usize, Borrow)> {
        let mut types: Subst = sig
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        types.extend(env.types.clone());
        let mut sig = sig.subst(&types);
        if !f.is_extern_c() {
            noarc::implicit_views(&mut sig);
        }
        let is_local = !env.functions.is_empty();
        // 单态化后，形如 T 的参数也可能成为结构体或容器。
        if !f.is_extern_c() && !sig.is_async && !flow::is_generator(f) {
            for (i, (mode, ty)) in sig.inputs.iter_mut().enumerate() {
                if *mode == Borrow::Value
                    && !sig.params.get(i).is_some_and(|p| p.owned)
                    && self.shared_input(ty)
                    && !self.linear(ty)
                {
                    *mode = Borrow::Ref;
                }
            }
        }
        if let Some(owner) = &sig.owner {
            types.insert("Self".into(), owner.clone());
        }
        for (_, t) in &sig.inputs {
            self.validate_type(t, &sig.bounds, &sig.span);
        }
        self.validate_type(&sig.result, &sig.bounds, &sig.span);
        let mut body = Body {
            in_unsafe: false,
            noarc: sig.hints.noarc,
            arenas: vec![],
            regions: BTreeMap::new(),
            w: self,
            nested: vec![std::mem::take(&mut env.functions)],
            symbol: specialize(&sig.id, &args),
            depth,
            emit,
            written: Default::default(),
            plans: Default::default(),
            scope: Scope {
                types,
                bounds: sig.bounds.clone(),
            },
            result: sig.result.clone(),
            generator: flow::is_generator(f),
            infer: std::mem::take(&mut env.infer),
            scopes: vec![BTreeMap::new()],
            locals: vec![],
            read_only: BTreeSet::new(),
            moved: BTreeSet::new(),
            expressions: BTreeMap::new(),
            calls: vec![],
            displays: vec![],
            checks: vec![],
            errors: vec![],
            access: ownership::Access::default(),
            names: BTreeMap::new(),
            globals: BTreeMap::new(),
            catches: BTreeMap::new(),
        };
        let outer = env.locals.len();
        if outer > 0 {
            for (l, ro, visible) in &env.locals {
                let i = body.locals.len();
                if *visible {
                    body.scopes[0].insert(l.name.text.clone(), i);
                }
                body.locals.push(l.clone());
                if *ro {
                    body.read_only.insert(i);
                }
            }
            body.enter();
        }
        for (param, (mode, t)) in f.signature.params.iter().zip(&sig.inputs) {
            let i = body.declare(&param.name, t.clone(), *mode == Borrow::RefMut);
            if *mode == Borrow::Ref {
                body.read_only.insert(i);
            } else if *mode == Borrow::RefMut {
                body.access.mutable_parameters.insert(i);
                if param.ty.is_none() && f.signature.name.text == "__drop__" {
                    body.access.drop_receiver = Some(i);
                }
            }
        }
        body.statements(&f.body);
        let Body {
            regions,
            mut plans,
            written,
            infer,
            mut locals,
            mut expressions,
            calls,
            displays,
            checks,
            access,
            scope,
            generator,
            names,
            globals,
            mut catches,
            ..
        } = body;
        let transfers = access.transferred_bindings(&locals);
        access.validate(self);
        let mut captures = vec![];
        if outer > 0 {
            let used: BTreeSet<_> = names
                .values()
                .chain(plans.values().flat_map(|p| p.captures.iter()))
                .copied()
                .collect();
            let hidden: Vec<_> = locals
                .drain(..outer)
                .filter(|l| used.contains(&l.name.span.start))
                .collect();
            for l in &hidden {
                let key = l.name.span.start;
                let mode = if written.contains(&key) {
                    Borrow::RefMut
                } else {
                    Borrow::Ref
                };
                captures.push((key, mode));
                let ty = infer.resolve(&l.ty);
                if ty.unresolved() {
                    self.hints.late.entry(key).or_default();
                }
                sig.inputs.push((mode, ty));
            }
            locals.splice(f.signature.params.len()..f.signature.params.len(), hidden);
            for (at, id, _) in &calls {
                if id == &sig.id {
                    plans.entry((at.start, at.end)).or_default().captures =
                        captures.iter().map(|c| c.0).collect();
                }
            }
        }
        if is_local {
            env.infer = infer.clone();
        }
        for origin in infer
            .unresolved()
            .filter(|s| s.start >= f.span.start && s.end <= f.span.end)
        {
            self.error(origin,"无法确定类型 / Cannot infer type",
                "添加类型标注、显式泛型实参或能确定类型的操作 / Add a type annotation, type arguments or a constraining use");
        }
        for (ty, b, span) in checks {
            self.check_bound(&infer.resolve(&ty), &infer.resolve(&b), &sig.bounds, &span);
        }
        for ty in expressions.values_mut() {
            *ty = infer.resolve(ty);
        }
        for local in &mut locals {
            local.ty = infer.resolve(&local.ty);
            if let Some(hint) = self.hints.late.get_mut(&local.name.span.start) {
                if hint.is_none() && !local.ty.unresolved() {
                    *hint = Some(local.ty.clone());
                    self.hints.changed = true;
                }
            }
            self.validate_type(&local.ty, &sig.bounds, &local.name.span);
        }
        let local_types = locals
            .iter()
            .map(|l| (l.name.span.start, l.ty.clone()))
            .collect();
        let escaped = if f.external.is_some() {
            BTreeSet::new()
        } else {
            flow::analyze(
                f,
                &sig.result,
                &local_types,
                &expressions,
                &plans,
                &locals[f.signature.params.len()..sig.inputs.len()],
                &mut self.out.diagnostics,
            )
        };
        if let Some(trace) = &mut self.trace {
            for (_, id, _) in calls.iter().chain(&displays) {
                if self.funcs.contains_key(id) {
                    trace.deps.insert(id.clone());
                }
            }
        }
        if !emit {
            return captures;
        }
        for local in &mut locals {
            if local.ty.args("Array").is_some() || local.ty.simd_scalar().is_some() {
                local.placement = Placement::Stack;
            } else if self.reference(&local.ty)
                || matches!(&local.ty,Ty::Named(n,_) if self.defs.contains_key(n))
                || matches!(local.ty, Ty::Fn(..))
            {
                local.placement = if escaped.contains(&local.name.span.start) {
                    Placement::Escapes
                } else {
                    Placement::Stack
                };
            }
            self.layout(&local.ty, &local.name.span, 0);
        }
        self.layout(&sig.result, &sig.span, 0);
        for t in expressions.values() {
            self.layout(t, &sig.span, 0);
        }
        for (at, id, params) in displays {
            let ts: Vec<_> = params.iter().map(|t| infer.resolve(t)).collect();
            if ts.iter().all(Ty::concrete) {
                plans.entry((at.start, at.end)).or_default().display = Some(specialize(&id, &ts));
                self.enqueue(id, ts, depth + 1, &at);
            }
        }
        let mut targets = BTreeMap::new();
        let mut declarations = BTreeMap::new();
        for (at, id, params) in calls {
            let ts: Vec<_> = params.iter().map(|t| infer.resolve(t)).collect();
            if !ts.iter().all(Ty::concrete) {
                continue;
            }
            for t in &ts {
                self.layout(t, &sig.span, 0);
            }
            declarations.insert((at.start, at.end), id.clone());
            targets.insert((at.start, at.end), specialize(&id, &ts));
            self.enqueue(id, ts, depth + 1, &at);
        }
        let symbol = specialize(&sig.id, &args);
        if let Some(trace) = &mut self.trace {
            trace.instances.insert(symbol.clone());
        }
        for t in catches.values_mut() {
            *t = infer.resolve(t);
        }
        let mut instance = Instance {
            c_abi: f.is_extern_c().then(|| ffi::abi(&sig, f)),
            owned_params: f
                .signature
                .params
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.owned.then_some(i))
                .collect(),
            borrowed_result: f
                .signature
                .result
                .as_ref()
                .is_some_and(|r| matches!(r.kind, TypeKind::Borrow { .. })),
            regions,
            borrows: BTreeMap::new(),
            module: self.names.module_at(sig.span.start).to_owned(),
            inline: sig.inline,
            hints: sig.hints,
            external: f.external.clone(),
            test: f.test,
            symbol,
            span: sig.span,
            receiver: sig.receiver,
            names,
            globals,
            catches,
            is_async: sig.is_async,
            is_generator: generator,
            args,
            substitutions: scope.types,
            params: sig.inputs,
            result: sig.result,
            body: f.body.clone(),
            expressions,
            locals,
            transfers,
            calls: targets,
            plans,
        };
        noarc::check(self, f, &mut instance, &declarations);
        self.out.instances.insert(instance.symbol.clone(), instance);
        captures
    }

    fn validate_type(&mut self, t: &Ty, scope: &Bounds, span: &Span) {
        match t {
            Ty::Fn(inputs, r) => {
                for (_, t) in inputs {
                    self.validate_type(t, scope, span);
                }
                self.validate_type(r, scope, span);
            }
            Ty::Named(n, args) => {
                if n == "std.gpu.GpuBuffer"
                    && t.concrete()
                    && !matches!(args.as_slice(), [Ty::Int | Ty::UInt | Ty::Float])
                {
                    self.error(
                        span,
                        "不支持的 GPU 缓冲区元素 / Invalid GPU buffer element",
                        "只可上传 Int、UInt 或 Float / Use a vector of Int, UInt or Float",
                    );
                }
                if let Some(def) = self.defs.get(n) {
                    let env = def
                        .params
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    for (t, b) in replace_bounds(&def.bounds, &env) {
                        self.check_bound(&t, &b, scope, span);
                    }
                } else if let ("Map", [k, _]) = (n.as_str(), args.as_slice()) {
                    for b in ["Eq", "Hash"] {
                        self.check_bound(k, &named(b, vec![]), scope, span);
                    }
                }
                for t in args {
                    self.validate_type(t, scope, span);
                }
            }
            _ => {}
        }
    }

    // 只有内联存储的字段和枚举载荷才会造成无限大小。引用构成间接层。
    fn validate_layout(
        &mut self,
        t: &Ty,
        span: &Span,
        path: &mut Vec<Ty>,
        remaining: &mut usize,
    ) -> bool {
        if *remaining == 0 {
            self.error(
                span,
                "内嵌字段过多 / Inline layout expansion limit exceeded",
                "减少嵌套值或使用 class、Vec / Use fewer embedded values, a class or Vec",
            );
            return false;
        }
        *remaining -= 1;
        let Ty::Named(n, args) = t else {
            return true;
        };
        if self.reference(t) {
            return true;
        }
        if path.contains(t) || path.len() > 48 || t.to_string().len() > 8192 {
            self.error(
                span,
                "递归值类型没有有限布局 / Recursive value type has infinite size",
                "使用 class 或 Vec 引入间接层 / Introduce indirection with a class or Vec",
            );
            return false;
        }
        path.push(t.clone());
        if let Some(d) = self.defs.get(n) {
            let env = d.params.iter().cloned().zip(args.iter().cloned()).collect();
            let borrowed = noarc::borrowed_fields(d.item);
            let fields: Vec<_> = d
                .fields
                .iter()
                .filter(|(n, _, _)| !borrowed.contains(&n.text))
                .map(|(_, _, t)| t)
                .chain(d.variants.values().flatten())
                .map(|t| t.subst(&env))
                .collect();
            for field in fields {
                if !self.validate_layout(&field, span, path, remaining) {
                    return false;
                }
            }
        } else if n == "Option" || n == "Result" || n == "Array" || n.starts_with("$Tuple") {
            for arg in args {
                if !self.validate_layout(arg, span, path, remaining) {
                    return false;
                }
            }
        }
        path.pop();
        true
    }

    /// 析构是类型布局的一部分，即使方法为私有、源码中没有显式调用也必须实例化。
    fn destructor(&mut self, ty: &Ty, span: &Span, depth: usize) -> Option<String> {
        let (id, args) = self.implementations.iter().find_map(|imp| {
            let id = imp.methods.get("__drop__")?;
            let mut env = Subst::new();
            if imp.interface.is_some()
                || !bind(&imp.target, ty, &mut env)
                || imp.bounds.iter().any(|(t, b)| {
                    !self.satisfies(&t.subst(&env), &b.subst(&env), &Bounds::default())
                })
            {
                return None;
            }
            let args = self.funcs[id]
                .0
                .generics
                .iter()
                .map(|p| env.get(p).cloned())
                .collect::<Option<Vec<_>>>()?;
            Some((id.clone(), args))
        })?;
        let symbol = specialize(&id, &args);
        self.enqueue(id, args, depth, span);
        Some(symbol)
    }

    // Validate before IR generation, including generic fields after specialization.
    // Inline records (for example Vec2) are split recursively. Resource identities
    // and explicit reference lifetimes cannot be split into independent columns.
    fn soa_field(&self, ty: &Ty, path: &mut BTreeSet<String>, remaining: &mut usize) -> bool {
        if *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        match ty {
            Ty::Bool | Ty::Char | Ty::Int | Ty::UInt | Ty::Float | Ty::String => true,
            Ty::Named(name, args) => {
                let Some(d) = self.defs.get(name) else {
                    return false;
                };
                if !matches!(d.item.kind, ItemKind::Struct { .. })
                    || d.item.attrs.repr_c
                    || d.fields.is_empty()
                    || !noarc::borrowed_fields(d.item).is_empty()
                    || self.has_operator(ty, "__drop__")
                    || path.len() >= 48
                    || !path.insert(name.clone())
                {
                    return false;
                }
                let env = d.params.iter().cloned().zip(args.iter().cloned()).collect();
                let valid = d
                    .fields
                    .iter()
                    .all(|(_, _, t)| self.soa_field(&t.subst(&env), path, remaining));
                path.remove(name);
                valid
            }
            _ => false,
        }
    }

    pub(crate) fn layout(&mut self, t: &Ty, span: &Span, depth: usize) {
        // A reference breaks a by-value cycle, but its generic arguments
        // can still grow along every edge. Bound distinct specializations
        // of this root and abort the traversal on the first invalid edge.
        let mut remaining = 16_384;
        self.layout_tree(t, span, depth, &mut remaining);
    }

    fn layout_tree(&mut self, t: &Ty, span: &Span, depth: usize, remaining: &mut usize) -> bool {
        if !t.concrete() {
            return true;
        }
        if let Ty::Fn(inputs, r) = t {
            for (_, t) in inputs {
                if !self.layout_tree(t, span, depth, remaining) {
                    return false;
                }
            }
            return self.layout_tree(r, span, depth, remaining);
        }
        let Ty::Named(n, args) = t else {
            return true;
        };
        if depth == 0 {
            if let Some(trace) = &mut self.trace {
                trace.layout(t);
            }
        }
        let key = t.to_string();
        if n.starts_with("$dim.") {
            self.dimension_error(span);
            return false;
        }
        if self.out.layouts.contains_key(&key) {
            return true;
        }
        if depth > 48 || key.len() > 8192 || *remaining == 0 {
            self.error(
                span,
                "类型实例化无限扩张 / Unbounded type instantiation",
                "检查递归字段中的泛型实参 / Check type arguments of recursive fields",
            );
            return false;
        }
        *remaining -= 1;
        let mut fields = vec![];
        if let Some(d) = self.defs.get(n) {
            let env = d.params.iter().cloned().zip(args.iter().cloned()).collect();
            for (field, _, t) in &d.fields {
                fields.push((field.text.clone(), t.subst(&env)));
            }
        }
        // Tuple patterns have one possible constructor, but no runtime tag.
        let variants = if let Some(items) = t.tuple_fields() {
            fields.extend(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (i.to_string(), t.clone())),
            );
            BTreeMap::new()
        } else {
            self.variants(t).unwrap_or_default()
        };
        let inner: Vec<Ty> = fields
            .iter()
            .map(|(_, t)| t)
            .chain(variants.values().flatten())
            .cloned()
            .collect();
        self.check_arrays(t, &inner, span);
        let destructor = self.destructor(t, span, depth);
        let operators = [
            "__add__",
            "__sub__",
            "__mul__",
            "__matmul__",
            "__div__",
            "__mod__",
            "__neg__",
            "__eq__",
            "__lt__",
            "__call__",
            "__index__",
            "__index_set__",
            "__str__",
        ]
        .iter()
        .any(|name| self.has_operator(t, name));
        let (repr_c, c_fields, c_variants) = ffi::layout(self.defs.get(n));
        let soa = self.defs.get(n).is_some_and(|d| d.item.attrs.soa);
        let mut columns = 32_768;
        if soa && !self.soa_field(t, &mut BTreeSet::new(), &mut columns) {
            self.error(span, format!("无效的分列存储结构 / Invalid @soa struct {t}"),
                "字段须为标量、String 或由它们组成的值结构体，不能含 __drop__ 或借用 / Use scalar, String or plain nested value fields without destructors or borrows");
        }
        self.out.layouts.insert(
            key,
            Layout {
                soa,
                repr_c,
                c_fields,
                c_variants,
                borrowed_fields: self
                    .defs
                    .get(n)
                    .map(|d| noarc::borrowed_fields(d.item))
                    .unwrap_or_default(),
                destructor,
                stack_candidate: operators,
                is_class: self
                    .defs
                    .get(n)
                    .is_some_and(|d| matches!(d.item.kind, ItemKind::Class { .. })),
                ty: t.clone(),
                fields,
                variants,
            },
        );
        for arg in args.iter().chain(&inner) {
            if !self.layout_tree(arg, span, depth + 1, remaining) {
                return false;
            }
        }
        true
    }
}
