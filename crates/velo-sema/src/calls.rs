//! 调用约束同时来自期望结果、显式类型实参和实参表达式。保留未定变量直到函数结束。
use super::*;
use crate::body::Body;
use velo_ast::{Borrow::*, ExprKind as E};

fn path(e: &Expr) -> Option<String> {
    match &e.kind {
        E::Name(n) => Some(n.text.clone()),
        E::Member { object, field } => Some(format!("{}.{}", path(object)?, field.text)),
        _ => None,
    }
}

fn signature(id: String, inputs: Vec<Ty>, result: Ty, span: &Span) -> Sig {
    Sig {
        inline: false,
        hints: Default::default(),
        comptime: false,
        params: Default::default(),
        id,
        generics: vec![],
        outer: 0,
        inputs: inputs.into_iter().map(|t| (Value, t)).collect(),
        result,
        is_async: false,
        receiver: false,
        bounds: vec![],
        owner: None,
        public: true,
        span: span.clone(),
    }
}

impl Body<'_, '_> {
    fn resolve(&self, raw: &str, at: usize) -> Result<String, Diagnostic> {
        self.w
            .names
            .resolve(at, raw)
            .or_else(|d| prelude::fallback(raw).ok_or(d))
    }

    fn function(&self, id: &str) -> Option<Sig> {
        self.w
            .funcs
            .get(id)
            .map(|(s, _)| s.clone())
            .or_else(|| prelude::function(id))
    }

    pub fn value(&mut self, n: &Name, hint: Option<&Ty>) -> Ty {
        if let Some(i) = self.lookup(&n.text) {
            self.names
                .insert(n.span.start, self.locals[i].name.span.start);
            self.access.read(i, &n.span);
            if self.moved.contains(&i) {
                self.w.error(&n.span,"值已转移 / Use of a moved value","转移前完成访问，或重新初始化变量 / Use the value before moving or reinitialize it");
                return Ty::Error;
            }
            return self.locals[i].ty.clone();
        }
        if self.scope.types.contains_key(&format!("#{}", n.text)) {
            return Ty::Int;
        }
        match self.resolve(&n.text, n.span.start) {
            Ok(id) => self.global(&id, hint, &n.span),
            Err(d) => {
                self.w.out.diagnostics.push(d);
                Ty::Error
            }
        }
    }

    fn global(&mut self, id: &str, hint: Option<&Ty>, span: &Span) -> Ty {
        if let Some(t) = self.w.globals.get(id) {
            self.globals.insert(span.start, id.to_owned());
            return t.clone();
        }
        if let Some(sig) = self.function(id) {
            if self.w.requires_unsafe(id) {
                self.w.error(span,
                    "不安全函数不能作为普通函数值 / Unsafe function cannot be used as a value",
                    "在 unsafe 块中直接调用，或定义校验参数的封装函数 / Call directly in unsafe or write a checked wrapper");
                return Ty::Error;
            }
            let sig = self.prepare(sig, Subst::new(), &[], span);
            // 函数值保留声明的调用约定，隐式共享借用在直接调用时优化。
            let mut inputs = sig.inputs.clone();
            for (p, (mode, _)) in sig.params.iter().zip(&mut inputs) {
                if p.mode == Value && *mode == Ref {
                    *mode = Value;
                }
            }
            let ty = Ty::Fn(inputs, Box::new(sig.output()));
            if let Some(expected) = hint {
                self.infer.unify(expected, &ty);
            }
            return ty;
        }
        self.w.error(
            span,
            format!("{id} 不是值 / {id} is not a value"),
            "使用变量、函数或调用构造器 / Use a binding, function or constructor call",
        );
        Ty::Error
    }

    fn constructor(&mut self, id: &str, variant: Option<&Name>, span: &Span) -> Option<Sig> {
        let def = self.w.defs.get(id)?;
        let (symbol, inputs) = match (&def.item.kind, variant) {
            (ItemKind::Struct { .. } | ItemKind::Class { .. }, None) => {
                if self.w.names.module_at(span.start) != self.w.names.module_at(def.item.span.start)
                    && def.fields.iter().any(|(_, public, _)| !*public)
                {
                    self.w.error(
                        span,
                        "构造器包含私有字段 / Constructor contains private fields",
                        "通过模块的公开函数构造 / Use a public factory function",
                    );
                    let inputs = self.w.defs[id]
                        .fields
                        .iter()
                        .map(|(_, _, _)| Ty::Error)
                        .collect();
                    return Some(signature(id.into(), inputs, Ty::Error, span));
                }
                (
                    id.to_string(),
                    def.fields.iter().map(|(_, _, t)| t.clone()).collect(),
                )
            }
            (ItemKind::Enum { .. }, Some(n)) => (
                format!("{id}.{}", n.text),
                def.variants.get(&n.text)?.clone(),
            ),
            _ => return None,
        };
        let result = named(id, def.params.iter().cloned().map(Ty::Param).collect());
        Some(Sig {
            generics: def.params.clone(),
            bounds: def.bounds.clone(),
            ..signature(symbol, inputs, result, span)
        })
    }

    pub fn member(&mut self, object: &Expr, field: &Name, hint: Option<&Ty>, span: &Span) -> Ty {
        if let Some(raw) = path(object).filter(|_| self.root(object).is_none()) {
            if let Ok(owner) = self.resolve(&raw, span.start) {
                if let Some(sig) = self.constructor(&owner, Some(field), span) {
                    let sig = self.prepare(sig, Subst::new(), &[], span);
                    return self.apply(sig, None, &[], hint, span);
                }
                if !self.w.globals.contains_key(&owner) {
                    let full = format!("{raw}.{}", field.text);
                    return match self.resolve(&full, span.start) {
                        Ok(id) => self.global(&id, hint, span),
                        Err(mut d) => {
                            d.span = field.span.clone();
                            self.w.out.diagnostics.push(d);
                            Ty::Error
                        }
                    };
                }
            }
        }
        let ty = self.expr(object, None);
        if let Some(ty) = self.field_type(&ty, field) {
            return ty;
        }
        if ty != Ty::Error {
            self.w.error(
                &field.span,
                format!("{ty} 没有字段 {} / Unknown field on {ty}", field.text),
                "检查字段名，调用方法时请加括号 / Check the field or use parentheses for methods",
            );
        }
        Ty::Error
    }

    pub(crate) fn field_type(&mut self, ty: &Ty, field: &Name) -> Option<Ty> {
        let Ty::Named(id, args) = ty else { return None };
        let def = self.w.defs.get(id)?;
        let (n, public, t) = def.fields.iter().find(|(n, _, _)| n.text == field.text)?;
        if !public
            && self.w.names.module_at(n.span.start) != self.w.names.module_at(field.span.start)
        {
            self.w.error(
                &field.span,
                "字段对当前模块不可见 / Private field",
                "通过公开接口访问或声明 pub 字段 / Use a public accessor or a pub field",
            );
            return Some(Ty::Error);
        }
        Some(
            t.subst(
                &def.params
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect(),
            ),
        )
    }

    pub(crate) fn prepare(
        &mut self,
        sig: Sig,
        mut env: Subst,
        explicit: &[Type],
        span: &Span,
    ) -> Sig {
        let own = sig.generics.len() - sig.outer;
        if !explicit.is_empty() && own != explicit.len() {
            self.w.arity(span, own, explicit.len());
        }
        for (p, t) in sig.generics[sig.outer..].iter().zip(explicit) {
            let arg = if p.starts_with('#') {
                self.w.dimension_arg(t, &self.scope.types)
            } else {
                self.annotation(t)
            };
            env.insert(p.clone(), arg);
        }
        let mut types = Vec::new();
        for p in &sig.generics {
            types.push(
                env.entry(p.clone())
                    .or_insert_with(|| self.infer.fresh(span))
                    .clone(),
            );
        }
        let sig = sig.subst(&env);
        self.checks.extend(
            sig.bounds
                .iter()
                .map(|(p, b)| (p.clone(), b.clone(), span.clone())),
        );
        if !sig.id.is_empty() {
            self.calls.push((span.clone(), sig.id.clone(), types));
        }
        sig
    }

    pub(crate) fn apply(
        &mut self,
        sig: Sig,
        receiver: Option<&Expr>,
        args: &[Argument],
        hint: Option<&Ty>,
        span: &Span,
    ) -> Ty {
        if !self.in_unsafe && self.w.requires_unsafe(&sig.id) {
            self.w.error(span,
                format!("调用 {} 需要 unsafe 块 / Call to {} requires an unsafe block", sig.id, sig.id),
                "验证动态库、签名和指针生命期后，将调用放入 unsafe: 中 / Check the ABI and lifetimes, then call inside unsafe:");
        }
        let mut result = sig.output();
        let scan = matches!(
            sig.id.as_str(),
            "std.io.FastScanner.next_i64" | "std.prelude.DefaultScanner.i64"
        );
        if let Some(expected) = hint.filter(|_| !scan) {
            self.infer.unify(expected, &result);
        }
        let mut borrowed = BTreeMap::new();
        if let Some(object) = receiver {
            let mode = sig.inputs[0].0;
            if mode == RefMut {
                self.require_write(
                    object,
                    sig.id.starts_with("Vec.")
                        || sig.id.starts_with("Map.")
                        // Route registration appends to the server's tables.
                        // Like Vec.push it never rebinds the server itself.
                        || matches!(sig.id.as_str(), "std.http.HttpServer.get" | "std.http.HttpServer.post" | "std.http.HttpServer.websocket")
                        || self.w.names.module_at(sig.span.start) == "std.collections",
                );
            }
            if let Some(i) = self.root(object) {
                borrowed.insert(self.access.owner(i), mode);
                if mode == Value && self.w.linear(&sig.inputs[0].1) {
                    self.transfer(i, &object.span);
                }
            }
        }
        let plan = self.bind_args(&sig, args, span);
        let offset = usize::from(sig.receiver);
        for (pos, arg) in args.iter().enumerate() {
            let slot = plan.slots[pos + offset];
            let expected = sig.inputs.get(slot);
            let mode = if arg.mode == Value
                && sig
                    .params
                    .get(slot)
                    .is_some_and(|p| p.mode == Value || p.implicit_mut)
            {
                expected.map_or(Value, |(m, _)| *m)
            } else {
                arg.mode
            };
            if expected.is_some_and(|(m, _)| *m != mode) {
                self.w.error(&arg.span,"参数借用方式不匹配 / Argument borrow mode mismatch",
                    "按签名选择按值、ref 或 ref var / Match the declared value, ref or ref var mode");
            }
            if mode == RefMut {
                self.require_write(&arg.value, sig.id == "std.prelude.sort");
            }
            if let Some(i) = self.root(&arg.value) {
                let i = self.access.owner(i);
                if borrowed
                    .get(&i)
                    .is_some_and(|m| *m == RefMut || mode == RefMut)
                {
                    self.w.error(&arg.span,"实参借用冲突 / Conflicting argument borrows",
                        "独占借用时不要同时使用同一变量 / Avoid another use during an exclusive borrow");
                }
                borrowed.insert(i, mode);
            } else if arg.mode == Ref
                && !path(&arg.value).is_some_and(|p| {
                    self.resolve(&p, arg.span.start)
                        .is_ok_and(|id| self.w.globals.contains_key(&id))
                })
            {
                self.w.error(
                    &arg.span,
                    "借用需要存储位置 / Borrow requires a storage location",
                    "先将值保存到局部变量 / Store the value in a local first",
                );
            }
            let hint = expected.map(|(_, t)| t);
            if matches!(sig.id.as_str(), "std.io.print" | "std.fmt.format") {
                let ty = self.expr(&arg.value, hint);
                self.resolve_display(&ty, &arg.value);
                continue;
            }
            if mode == Value {
                self.by_value(&arg.value, hint);
            } else {
                self.expr(&arg.value, hint);
            }
        }
        // 数量决定元组类型。先解析实参以排除遮蔽了同名常量的局部绑定。
        if scan {
            if let [arg] = args {
                let e = &arg.value;
                let count = if self.names.range(e.span.clone()).next().is_some() {
                    None
                } else {
                    crate::constant::integer_constant(self.w, e, &self.scope.types)
                };
                // 与定长数组的 256 KiB 栈上限一致。
                match count {
                    Some(1) => {}
                    Some(n @ 2..=32768) => result = Ty::tuple(vec![Ty::Int; n as usize]),
                    // A runtime arity cannot select a tuple ABI. Use one vector
                    // and let parallel assignment check its length before writes.
                    None if sig.id == "std.prelude.DefaultScanner.i64" => {
                        result = named("Vec", vec![Ty::Int]);
                    }
                    _ => {
                        self.w.error(&e.span,
                            "读取个数必须是 1 到 32768 的编译期整数 / Expected a compile-time count in 1..=32768",
                            "固定数量使用 scan.i64(4)，动态数量使用 FastScanner.stdin().ints(n) / Use scan.i64(4) or FastScanner.stdin().ints(n) for dynamic counts");
                        result = Ty::Error;
                    }
                }
            }
            if let Some(expected) = hint {
                self.infer.unify(expected, &result);
            }
        }
        if let Some(scalar) = sig
            .owner
            .as_ref()
            .and_then(Ty::simd_scalar)
            .filter(|_| {
                self.w
                    .funcs
                    .get(&sig.id)
                    .is_some_and(|(_, f)| f.external.as_deref() == Some(SIMD_INTRINSIC))
            })
            .filter(|_| {
                matches!(
                    sig.id.rsplit('.').next(),
                    Some("load" | "load_aligned" | "store" | "store_aligned")
                )
            })
        {
            let buffer = self.infer.resolve(&sig.inputs[offset].1);
            // 泛型定义先保留约束，完成单态化后须验证真正的元素类型和容器。
            let valid = match &buffer {
                Ty::Param(_) | Ty::Error => true,
                Ty::Named(n, ts) if matches!(n.as_str(), "Vec" | "Array") => {
                    ts.first().is_some_and(|elem| {
                        matches!(elem, Ty::Param(_)) || self.infer.unify(elem, &scalar)
                    })
                }
                _ => false,
            };
            if !valid {
                let site = args
                    .iter()
                    .enumerate()
                    .find(|(i, _)| plan.slots[i + offset] == offset)
                    .map_or(span, |(_, arg)| &arg.span);
                self.w.error(site, format!("向量缓冲区类型不匹配 / SIMD buffer must be Vec[{scalar}] or Array[{scalar}, N], found {buffer}"),
                    "整数通道使用 Int，浮点通道使用 Float / Use Int for integer lanes and Float for floating lanes");
            }
        }
        if !plan.defaults.is_empty() || args.iter().any(|a| a.name.is_some()) {
            self.plans.insert((span.start, span.end), plan);
        }
        for (t, b) in &sig.bounds {
            let actual = self.infer.resolve(t);
            if b.args("Iterator").is_some() && actual.args("Iterator").is_some() {
                self.infer.unify(b, &actual);
            }
        }
        self.infer.resolve(&result)
    }

    fn collection_method(ty: &Ty, field: &Name) -> Option<Sig> {
        let Ty::Named(n, ts) = ty else {
            return None;
        };
        let option = |t: Ty| named("Option", vec![t]);
        let (mode, inputs, result) = match (n.as_str(), ts.as_slice(), field.text.as_str()) {
            ("Vec" | "Slice" | "Map" | "Array", _, "len") => (Ref, vec![], Ty::Int),
            ("Vec", [t], "push") => (RefMut, vec![t.clone()], Ty::Unit),
            ("Vec", [t], "pop") => (RefMut, vec![], option(t.clone())),
            ("Vec", [t], "get") => (Ref, vec![Ty::Int], option(t.clone())),
            ("Map", [k, v], "insert") => (RefMut, vec![k.clone(), v.clone()], Ty::Unit),
            ("Map", [k, v], "get") => (Ref, vec![k.clone()], option(v.clone())),
            _ => return None,
        };
        let mut sig = signature(format!("{n}.{}", field.text), inputs, result, &field.span);
        sig.inputs.insert(0, (mode, ty.clone()));
        sig.receiver = true;
        Some(sig)
    }

    fn associated(&mut self, object: &Expr, field: &Name, span: &Span) -> Option<(Sig, Subst)> {
        let (obj, explicit) = match &object.kind {
            E::Index { object, index } => (object.as_ref(), Some(index.as_ref())),
            _ => (object, None),
        };
        let p = path(obj)?;
        let mut id = self.resolve(&p, obj.span.start).ok()?;
        if let Some(sig) = self.constructor(&id, Some(field), span) {
            return Some((sig, Subst::new()));
        }
        let builtin = format!("{}.{}", prelude::short(&id), field.text);
        let mut ctor = prelude::function(&builtin);
        let count = if let Some(sig) = &ctor {
            sig.generics.len()
        } else {
            if let Some(def) = self.w.defs.get(&id) {
                def.params.len()
            } else {
                if !prelude::opaque(&id) {
                    id = prelude::short(&id).to_owned();
                }
                prelude::type_info(prelude::short(&id))?.0
            }
        };
        let mut args = Vec::new();
        if let Some(index) = explicit {
            if let Some(raw) = path(index) {
                let p = raw
                    .split('.')
                    .map(|s| Name {
                        text: s.to_string(),
                        span: index.span.clone(),
                    })
                    .collect();
                args.push(gpu::host_element(&id, &raw).unwrap_or_else(|| {
                    self.annotation(&Type {
                        kind: TypeKind::Named {
                            path: p,
                            args: vec![],
                        },
                        span: index.span.clone(),
                    })
                }));
            }
            if args.len() != count {
                self.w.arity(&index.span, count, args.len());
            }
        } else if let Some(sig) = ctor {
            return Some((sig, Subst::new()));
        }
        while args.len() < count {
            args.push(self.infer.fresh(&obj.span));
        }
        if let Some(mut sig) = ctor.take() {
            sig.outer = count;
            let env = sig.generics.iter().cloned().zip(args).collect();
            return Some((sig, env));
        }
        self.w.method(&named(&id, args), field, &self.scope, false)
    }

    pub fn call(
        &mut self,
        callee: &Expr,
        type_args: &[Type],
        args: &[Argument],
        hint: Option<&Ty>,
        span: &Span,
    ) -> Ty {
        if let E::Member { object, field } = &callee.kind {
            if field.text == "dispatch" && self.root(object).is_none() {
                if let Some(id) = path(object)
                    .and_then(|p| self.resolve(&p, object.span.start).ok())
                    .filter(|id| self.w.out.kernels.contains_key(id))
                {
                    return self.gpu_dispatch(&id, type_args, args, span);
                }
            }
            if let E::Name(n) = &object.kind {
                if let Some(region) = self.arenas.iter().find(|a| a.text == n.text) {
                    if self.arenas.last() != Some(region) {
                        self.w.error(
                            &n.span,
                            "只能向最内层区域分配 / Allocation must target the innermost region",
                            "请在外层区域恢复后分配 / Allocate after the nested region exits",
                        );
                        return Ty::Error;
                    }
                    if field.text != "alloc"
                        || !type_args.is_empty()
                        || args.len() != 1
                        || args[0].mode != Borrow::Value
                        || args[0].name.is_some()
                    {
                        self.w.error(span,"区域仅接受一个构造表达式 / Expected one initializer for region allocation","使用 arena.alloc(Node(...)) / Use arena.alloc(Node(...))");
                        return Ty::Error;
                    }
                    self.regions.insert(span.start, region.span.start);
                    return self.expr(&args[0].value, hint);
                }
            }
        }
        if let E::Index { object, index } = &callee.kind {
            if type_args.is_empty() && self.root(object).is_none() {
                if let E::Name(name) = &object.kind {
                    if self.resolve(&name.text, name.span.start).is_ok_and(|id| {
                        self.w.funcs.contains_key(&id) || self.w.defs.contains_key(&id)
                    }) {
                        let arg = Type {
                            kind: TypeKind::Const(index.clone()),
                            span: index.span.clone(),
                        };
                        return self.call(object, &[arg], args, hint, span);
                    }
                }
            }
        }
        if let E::Name(n) = &callee.kind {
            if let Some(nested) = self.nested_function(&n.text).cloned() {
                if !type_args.is_empty() {
                    self.w.arity(span, 0, type_args.len());
                }
                self.calls
                    .push((span.clone(), nested.sig.id.clone(), vec![]));
                let result = self.apply(nested.sig.clone(), None, args, hint, span);
                self.capture_args(&nested, span, args);
                return result;
            }
        }
        let mut target = None;
        let mut receiver = None;
        if self.root(callee).is_none() {
            if let Some(p) = path(callee) {
                if let Ok(id) = self.resolve(&p, callee.span.start) {
                    if let Some(result) = self.prelude_call(&id, type_args, args, hint, span) {
                        return result;
                    }
                    let id = if id == "std.prelude.range" && args.len() > 1 {
                        "std.prelude.range_step".to_owned()
                    } else {
                        id
                    };
                    if self.w.out.kernels.contains_key(&id) {
                        self.w.error(&callee.span,"不能直接在 CPU 上调用 GPU 内核 / Cannot call a kernel as a host function",
                        "使用内核的 dispatch 方法 / Use kernel.dispatch(grid, buffers...)");
                        return Ty::Error;
                    }
                    target = self
                        .function(&id)
                        .or_else(|| self.constructor(&id, None, &callee.span))
                        .map(|s| (s, Subst::new()));
                }
            }
            if target.is_none() {
                if let E::Member { object, field } = &callee.kind {
                    if let Some(p) = path(object) {
                        if self.w.names.is_module(object.span.start, &p) {
                            if let Err(mut d) =
                                self.resolve(&format!("{p}.{}", field.text), object.span.start)
                            {
                                d.span = field.span.clone();
                                self.w.out.diagnostics.push(d);
                                return Ty::Error;
                            }
                        }
                    }
                    target = self.associated(object, field, &callee.span);
                }
            }
        }
        if target.is_none() {
            if let E::Member { object, field } = &callee.kind {
                let ty = self.expr(object, None);
                if let Some(sig) = Self::collection_method(&ty, field) {
                    self.calls.push((
                        span.clone(),
                        sig.id.clone(),
                        match &ty {
                            Ty::Named(_, ts) => ts.clone(),
                            _ => vec![],
                        },
                    ));
                    if !type_args.is_empty() {
                        self.w.arity(span, 0, type_args.len());
                    }
                    return self.apply(sig, Some(object), args, hint, span);
                }
                if let Some(field_ty) = self.field_type(&ty, field) {
                    if self.w.has_operator(&field_ty, "__call__") {
                        self.expressions
                            .insert((callee.span.start, callee.span.end), field_ty.clone());
                        return self.operator_call(
                            &field_ty, "__call__", callee, args, type_args, hint, span,
                        );
                    }
                }
                receiver = Some(object.as_ref());
                target = self.w.method(&ty, field, &self.scope, true);
            } else {
                let mut ty = self.expr(callee, None);
                if self.w.has_operator(&ty, "__call__") {
                    return self
                        .operator_call(&ty, "__call__", callee, args, type_args, hint, span);
                }
                let mut indexed = false;
                if ty.args("Vec").is_some() || ty.args("Slice").is_some() {
                    if let [t] = type_args {
                        if let Some(index) = t.argument_expr() {
                            ty = self.index(&ty, &index, &t.span);
                            indexed = true;
                        }
                    }
                }
                if let Ty::Fn(inputs, r) = ty {
                    if !type_args.is_empty() && !indexed {
                        self.w.arity(span, 0, type_args.len());
                    }
                    let sig = Sig {
                        inputs,
                        ..signature(String::new(), vec![], *r, span)
                    };
                    return self.apply(sig, None, args, hint, span);
                } else if ty != Ty::Error {
                    self.w.error(
                        &callee.span,
                        format!("{ty} 不能调用 / {ty} is not callable"),
                        "检查名称和函数类型 / Use a function or a callable value",
                    );
                }
            }
        }
        let Some((sig, env)) = target else {
            for arg in args {
                self.expr(&arg.value, None);
            }
            return Ty::Error;
        };
        let sig = self.prepare(sig, env, type_args, span);
        let fold = self.emit && sig.comptime && receiver.is_none();
        let result = self.apply(sig, receiver, args, hint, span);
        if fold {
            if let Some(v) = constant::fold_call(self, callee, args, type_args, &result, span) {
                self.plans.entry((span.start, span.end)).or_default().folded = Some(v);
            }
        }
        result
    }

    pub fn pipe(&mut self, input: &Expr, stage: &Stage, hint: Option<&Ty>, span: &Span) -> Ty {
        let Some((first, rest)) = stage.path.split_first() else {
            return Ty::Error;
        };
        let mut callee = Expr {
            kind: E::Name(first.clone()),
            span: first.span.clone(),
        };
        for field in rest {
            callee = Expr {
                kind: E::Member {
                    object: Box::new(callee),
                    field: field.clone(),
                },
                span: first.span.start..field.span.end,
            };
        }
        let mut args = vec![Argument {
            name: None,
            mode: Value,
            value: input.clone(),
            span: input.span.clone(),
        }];
        args.extend_from_slice(&stage.args);
        let result = self.call(
            &callee,
            &stage.type_args,
            &args,
            if stage.propagate { None } else { hint },
            &stage.span,
        );
        self.expressions
            .insert((stage.span.start, stage.span.end), result.clone());
        if stage.propagate {
            self.propagate(result, span)
        } else {
            result
        }
    }
}
