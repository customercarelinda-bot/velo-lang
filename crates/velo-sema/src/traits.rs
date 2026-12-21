use super::*;

impl Ty {
    // Formatting a collection visits its live elements by shared borrow. Only
    // built-in values are eligible, so rendering cannot invalidate the source
    // by calling back into a user-defined method that mutates the same Vec.
    fn structural_display(&self, assume: &Bounds, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        let field = |ty: &Ty| ty.structural_display(assume, depth + 1);
        match self {
            Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char | Ty::String => true,
            Ty::Param(_) => assume
                .iter()
                .any(|(p, b)| p == self && b.args("Display").is_some()),
            Ty::Named(name, args) if matches!(name.as_str(), "Vec" | "Slice" | "Array") => {
                args.first().is_some_and(field)
            }
            _ => self
                .tuple_fields()
                .is_some_and(|types| types.iter().all(field)),
        }
    }

    /// Whether a concrete aggregate can use the native structural formatter.
    pub fn display_aggregate(&self) -> bool {
        matches!(self, Ty::Named(..)) && self.structural_display(&Bounds::new(), 0)
    }
}

impl World<'_> {
    // 给两个实现头分配互不相干的变量，再统一目标和接口，检测包含关系与部分重叠。
    fn overlaps(a: &Implementation, b: &Implementation, span: &Span) -> bool {
        let mut infer = Infer::default();
        let mut fresh = |imp: &Implementation| {
            let mut env = Subst::new();
            for ty in std::iter::once(&imp.target).chain(imp.interface.iter()) {
                ty.visit_params(&mut |n| {
                    env.entry(n.into()).or_insert_with(|| infer.fresh(span));
                });
            }
            (
                imp.target.subst(&env),
                imp.interface.as_ref().map(|t| t.subst(&env)),
            )
        };
        let (t1, i1) = fresh(a);
        let (t2, i2) = fresh(b);
        if !infer.unify(&t1, &t2) {
            return false;
        }
        match (i1, i2) {
            (Some(a), Some(b)) => infer.unify(&a, &b),
            (None, None) => a.methods.keys().any(|k| b.methods.contains_key(k)),
            _ => false,
        }
    }

    pub fn register_impl(&mut self, imp: Implementation, span: &Span) {
        if imp.target == Ty::Error || imp.interface == Some(Ty::Error) {
            return;
        }
        if self
            .implementations
            .iter()
            .any(|prior| Self::overlaps(prior, &imp, span))
        {
            self.error(span,"实现重叠或方法重复 / Overlapping implementations or duplicate method",
                "为同一具体类型只保留一个适用实现 / Keep one applicable implementation for each type");
        }
        let local = |t: &Ty| matches!(t,Ty::Named(n,_) if self.defs.contains_key(n));
        if !local(&imp.target)
            && !imp.interface.as_ref().is_some_and(local)
            && !self.names.module_at(span.start).starts_with("std.")
        {
            self.error(span,"不能为外部类型添加此外部实现 / Implementation has no local type or trait",
                "在定义类型或 trait 的包中实现 / Implement in the package defining the type or trait");
        }
        if let Some(Ty::Named(name, args)) = &imp.interface {
            if let Some(tr) = self.defs.get(name).cloned() {
                let mut types: Subst = tr
                    .params
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                types.insert("Self".into(), imp.target.clone());
                for (method, required) in &tr.requirements {
                    let Some(id) = imp.methods.get(method) else {
                        self.error(
                            span,
                            format!("缺少方法 {name}.{method} / Missing method {name}.{method}"),
                            "补全 trait 要求的所有方法 / Implement every required method",
                        );
                        continue;
                    };
                    let sig = &self.funcs[id].0;
                    let mut env = types.clone();
                    let own = &sig.generics[sig.outer..];
                    env.extend(
                        required
                            .generics
                            .iter()
                            .cloned()
                            .zip(own.iter().cloned().map(Ty::Param)),
                    );
                    let mut req = required.subst(&env);
                    if req.receiver
                        && sig.receiver
                        && req.params[0].mode == Borrow::Value
                        && sig.params[0].mode == Borrow::Value
                    {
                        req.inputs[0].0 = sig.inputs[0].0;
                    }
                    let found_bounds = &sig.bounds[imp.bounds.len()..];
                    if !own
                        .iter()
                        .map(|n| n.starts_with('#'))
                        .eq(req.generics.iter().map(|n| n.starts_with('#')))
                        || req.is_async != sig.is_async
                        || req.receiver != sig.receiver
                        || (req.receiver
                            && req.params[0].mode != Borrow::Value
                            && req.params[0].mode != sig.params[0].mode)
                        || req.inputs != sig.inputs
                        || !req
                            .params
                            .iter()
                            .map(|p| p.owned)
                            .eq(sig.params.iter().map(|p| p.owned))
                        || req.result != sig.result
                        || !req.bounds.iter().all(|b| found_bounds.contains(b))
                        || !found_bounds.iter().all(|b| req.bounds.contains(b))
                    {
                        let location = sig.span.clone();
                        self.error(&location,format!("方法 {method} 的签名不符合 {name} / Signature of {method} does not match {name}"),
                            "检查接收者、借用方式、泛型约束、异步标记及返回类型 / Match receiver, borrow modes, bounds, async and return type");
                    }
                }
                for (method, id) in &imp.methods {
                    if !tr.requirements.contains_key(method) {
                        let site = self.funcs[id].0.span.clone();
                        self.error(&site,format!("接口没有方法 {method} / No such trait method {method}"),
                            "将额外的方法移到固有 impl / Move additional methods to an inherent impl");
                    }
                }
            }
        }
        self.implementations.push(imp);
    }

    pub fn satisfies(&self, ty: &Ty, interface: &Ty, assume: &Bounds) -> bool {
        self.satisfies_inner(ty, interface, assume, 0)
    }

    fn satisfies_inner(&self, ty: &Ty, interface: &Ty, assume: &Bounds, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        if *ty == Ty::Error
            || *interface == Ty::Error
            || assume.iter().any(|(p, b)| p == ty && b == interface)
        {
            return true;
        }
        let Ty::Named(name, args) = interface else {
            return false;
        };
        let primitive = matches!(ty, Ty::Int | Ty::UInt | Ty::Bool | Ty::String | Ty::Char);
        let builtin = match name.as_str() {
            "Display" => {
                ty.structural_display(assume, depth)
                    || ty.args("Error").is_some()
                    || self.has_operator(ty, "__str__")
            }
            "Eq" | "Hash" => primitive,
            "Send" => {
                primitive
                    || ty.args("Error").is_some()
                    || matches!(ty, Ty::Float | Ty::Unit)
                    || matches!(ty,Ty::Named(n,ts) if matches!(n.as_str(),"Vec"|"Map"|"Result"|"Option"|"std.sync.Mutex"|"std.sync.Channel"|"Task"|"Future"|"std.net.TcpStream"|"std.net.TcpListener"|"std.net.UdpSocket") && ts.iter().all(|t|self.satisfies_inner(t,interface,assume,depth+1)))
            }
            "Iterator" => ty.args("Iterator") == Some(args),
            _ => false,
        };
        builtin
            || self.implementations.iter().any(|imp| {
                let Some(i) = &imp.interface else {
                    return false;
                };
                let mut env = Subst::new();
                bind(&imp.target, ty, &mut env)
                    && bind(i, interface, &mut env)
                    && imp.bounds.iter().all(|(p, b)| {
                        self.satisfies_inner(&p.subst(&env), &b.subst(&env), assume, depth + 1)
                    })
            })
    }

    pub fn check_bound(&mut self, ty: &Ty, bound: &Ty, scope: &Bounds, span: &Span) {
        if !ty.unresolved() && !bound.unresolved() && !self.satisfies(ty, bound, scope) {
            self.error(
                span,
                format!("{ty} 未实现 {bound} / {ty} does not implement {bound}"),
                "添加对应 impl 或补充 where 约束 / Add the matching impl or where bound",
            );
        }
    }

    pub fn method(
        &mut self,
        ty: &Ty,
        name: &Name,
        scope: &Scope,
        receiver: bool,
    ) -> Option<(Sig, Subst)> {
        if name.text == "__drop__" {
            self.error(
                &name.span,
                "禁止手动调用析构方法 / Cannot call __drop__ directly",
                "将资源绑定在较短的作用域中，退出时自动析构 / Use a narrower scope for earlier cleanup",
            );
            return None;
        }
        if *ty == Ty::Error {
            return None;
        }
        // 按约束解析的调用在单态化时须沿用该 trait，避免被同名固有方法劫持。
        let required = self
            .required_calls
            .get(&name.span.start)
            .map(|t| t.subst(&scope.types));
        let mut inherent = Vec::new();
        let mut via_trait = Vec::new();
        let mut hidden = false;
        for imp in &self.implementations {
            let Some(id) = imp.methods.get(&name.text) else {
                continue;
            };
            let mut env = Subst::new();
            if !bind(&imp.target, ty, &mut env) {
                continue;
            }
            if let Some(interface) = &required {
                if !imp
                    .interface
                    .as_ref()
                    .is_some_and(|pattern| bind(pattern, interface, &mut env))
                {
                    continue;
                }
            }
            if imp.bounds.iter().any(|(p, b)| {
                let (p, b) = (p.subst(&env), b.subst(&env));
                p.concrete() && b.concrete() && !self.satisfies(&p, &b, &scope.bounds)
            }) {
                continue;
            }
            let sig = &self.funcs[id].0;
            // 可见性或接收者变化也可能令原先被过滤的同名方法成为更优候选。
            if let Some(trace) = &mut self.trace {
                trace.deps.insert(id.clone());
            }
            if sig.receiver != receiver {
                continue;
            }
            if !sig.public
                && self.names.module_at(name.span.start) != self.names.module_at(sig.span.start)
            {
                hidden = true;
                continue;
            }
            let group = if imp.interface.is_some() {
                &mut via_trait
            } else {
                &mut inherent
            };
            group.push((sig.clone(), env));
        }
        // 泛型定义体只允许使用 where 给出的操作。具体实例再次检查，绑定到真实实现。
        if matches!(ty, Ty::Param(_)) {
            for (p, tr) in &scope.bounds {
                if p != ty {
                    continue;
                }
                let Ty::Named(n, args) = tr else { continue };
                let Some(def) = self.defs.get(n) else {
                    continue;
                };
                let Some(req) = def.requirements.get(&name.text) else {
                    continue;
                };
                if req.receiver != receiver {
                    continue;
                }
                let mut env: Subst = def
                    .params
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                env.insert("Self".into(), ty.clone());
                self.required_calls.insert(name.span.start, tr.clone());
                if let Some(trace) = &mut self.trace {
                    trace.required.insert(name.span.start, tr.clone());
                }
                via_trait.push((req.subst(&env), Subst::new()));
            }
        }
        let mut candidates = if inherent.is_empty() {
            via_trait
        } else {
            inherent
        };
        if candidates.len() == 1 {
            return candidates.pop();
        }
        let message = if candidates.len() > 1 {
            "方法调用有歧义 / Ambiguous method call"
        } else if hidden {
            "方法对当前模块不可见 / Private method"
        } else {
            "找不到匹配的静态方法实现 / No matching method implementation"
        };
        self.error(&name.span,message,"检查 impl、可见性、接收者与 trait 约束 / Check impl, visibility, receiver and trait bounds");
        None
    }
}
