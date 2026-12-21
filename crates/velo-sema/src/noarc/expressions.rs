use super::*;

impl Checker<'_, '_> {
    pub(super) fn field_mode(&self, e: &Expr) -> Option<Borrow> {
        let E::Member { object, field } = &e.kind else {
            return None;
        };
        let Ty::Named(name, _) = self.ty(object) else {
            return None;
        };
        let def = self.world.defs.get(name)?;
        let f = fields(def.item)
            .iter()
            .find(|f| f.name.text == field.text)?;
        borrowed(&f.ty).map(|(mode, _)| mode)
    }

    /// Storing a non-owning pointer in a longer-lived handle would launder it
    /// into an ARC value. Region collections never adopt heap allocations.
    pub(super) fn store(&mut self, e: &Expr, p: Option<Place>, region: Option<Key>) {
        if !resource(self.ty(e)) && explicit(e).is_none() {
            return;
        }
        if let Some(r) = region {
            if let Some(p) = p.filter(|p| p.life == Life::Region(r)) {
                self.stored.entry(p.root).or_insert((r, Borrow::Ref));
            } else {
                self.error(
                    &e.span,
                    "区域对象只能保存同一区域内的引用 / Region lifetime mismatch",
                    REGION,
                );
            }
        } else if let Some(p) = p {
            if matches!(p.life, Life::Region(_))
                || explicit(e).is_some()
                || self.inst.borrows.contains_key(&p.through)
                || (self.inst.hints.noarc && p.borrowed())
            {
                self.error(
                    &e.span,
                    "借用不能写入更长寿命的存储 / Borrow or region value escapes into storage",
                    LIFE,
                );
            } else if self.inst.hints.noarc {
                self.error(
                    &e.span,
                    "存储资源需要显式移动 / Storing an owned value requires move",
                    MOVE,
                );
            }
        }
    }

    fn alloc(&mut self, at: &Expr, value: &Expr, id: Key) -> Place {
        let ty = self.ty(value).clone();
        let valid = match (&ty, &value.kind) {
            (Ty::Int | Ty::UInt | Ty::Bool | Ty::Char | Ty::Float, _) => true,
            (Ty::Named(name, _), E::Call { callee, .. }) => {
                let target = self.calls.get(&(value.span.start, value.span.end));
                (self.world.defs.contains_key(name) && target == Some(name))
                    || (name == "Vec"
                        && matches!(&callee.kind,E::Member{field,..} if field.text=="new"))
            }
            (
                Ty::Named(n, _),
                E::Vector(_)
                | E::Binary {
                    op: BinaryOp::Mul, ..
                }
                | E::Comprehension { key: None, .. },
            ) => matches!(n.as_str(), "Vec" | "Array"),
            _ => false,
        };
        if self.world.has_operator(&ty, "__drop__") {
            self.error(
                &value.span,
                "区域不能持有需要析构的资源 / Region allocation cannot require __drop__",
                "在区域外用局部所有者管理资源 / Use a lexical owner for resources",
            );
        } else if !valid && ty != Ty::Error {
            self.error(
                &value.span,
                "区域需要原地构造的记录、向量或标量 / Unsupported region initializer",
                REGION,
            );
        }
        match &value.kind {
            E::Call { callee, args, .. } => {
                self.call(value, callee, args, Some(id));
            }
            E::Vector(xs) => {
                for x in xs {
                    let p = self.expr(x);
                    self.store(x, p, Some(id));
                }
            }
            E::Binary {
                op: BinaryOp::Mul,
                left,
                right,
            } if matches!(left.kind, E::Vector(_)) => {
                if let E::Vector(xs) = &left.kind {
                    for x in xs {
                        let p = self.expr(x);
                        self.store(x, p, Some(id));
                    }
                }
                self.expr(right);
            }
            E::Comprehension {
                value,
                filter,
                iterable,
                ..
            } => {
                self.expr(iterable);
                if let Some(filter) = filter {
                    self.expr(filter);
                }
                let p = self.expr(value);
                self.store(value, p, Some(id));
            }
            _ => {
                self.expr(value);
            }
        }
        let key = at.span.start;
        Place {
            life: Life::Region(id),
            ..Place::local(key)
        }
    }

    fn call(
        &mut self,
        e: &Expr,
        callee: &Expr,
        args: &[Argument],
        arena: Option<Key>,
    ) -> Option<Place> {
        let site = (e.span.start, e.span.end);
        if let Some(&id) = self.inst.regions.get(&e.span.start) {
            // Chained calls may have the same start as the inner allocation.
            if matches!(&callee.kind,E::Member{field,..} if field.text=="alloc") && args.len() == 1
            {
                return Some(self.alloc(e, &args[0].value, id));
            }
        }
        let world = self.world;
        let name = self
            .calls
            .get(&site)
            .map(String::as_str)
            .unwrap_or_default();
        let function = world.funcs.get(name);
        if self.inst.hints.noarc
            && resource(self.ty(e))
            && function.is_some_and(|(s, f)| {
                !s.hints.noarc
                    && !s.comptime
                    && !f
                        .signature
                        .result
                        .as_ref()
                        .is_some_and(|t| borrowed(t).is_some())
            })
        {
            self.error(&e.span,"ARC 返回值可能仍被共享 / ARC result is not proven unique",
                "在 ARC 调用方取得结果后通过 move 形参交付 / Pass the result from an ARC caller through an owned parameter");
        }
        let builtin_mut = matches!(name, "Vec.push" | "Vec.pop" | "Map.insert");
        let receiver = function.is_some_and(|(s, _)| s.receiver)
            || builtin_mut
            || matches!(
                name,
                "Vec.len" | "Vec.get" | "Array.len" | "Slice.len" | "Map.len" | "Map.get"
            );
        let mut input = None;
        if let E::Member { object, .. } = &callee.kind {
            if receiver || self.at(object).is_some() {
                input = self.expr(object);
                if let Some(p) = input {
                    if self.guarded()
                        && (matches!(name, "Map.get" | "Vec.get")
                            || name == "Vec.pop" && p.borrowed())
                        && self
                            .ty(e)
                            .args("Option")
                            .is_some_and(|a| a.iter().any(resource))
                    {
                        self.error(&e.span,"不能将借用元素包装成拥有型 Option / Option cannot take ownership of this borrowed element",LIFE);
                    }
                    if self.inst.hints.noarc
                        && builtin_mut
                        && matches!(p.life, Life::Input(_))
                        && matches!(self.ty(object),Ty::Named(_,args) if args.iter().any(resource))
                    {
                        self.error(&object.span,"可变借用不能转移集合中的资源 / Cannot transfer resources through a borrowed collection",MOVE);
                    }
                    if builtin_mut
                        || function.is_some_and(|(s, _)| {
                            s.inputs.first().is_some_and(|x| x.0 == Borrow::RefMut)
                        })
                    {
                        self.access(p, &object.span, true);
                    }
                    if matches!(p.life, Life::Region(_))
                        && function.is_some_and(|(s, _)| !s.hints.noarc)
                    {
                        self.error(
                            &object.span,
                            "区域接收者不能传入 ARC 方法 / Region receiver escapes to ARC",
                            LIFE,
                        );
                    }
                }
            }
        } else if let E::Name(_) = &callee.kind {
            if self.at(callee).is_some() {
                self.expr(callee);
            }
        } else {
            self.expr(callee);
        }
        let fields = world
            .defs
            .get(name)
            .map(|d| fields(d.item))
            .unwrap_or_default();
        if arena.is_none() && fields.iter().any(|f| borrowed(&f.ty).is_some()) {
            self.error(
                &e.span,
                "含借用字段的记录必须绑定区域 / Borrowed fields require a region",
                REGION,
            );
        }
        let result_source = function.and_then(|(_, f)| source_param(&f.signature));
        let mut output = if receiver && result_source == Some(0) {
            input
        } else {
            None
        };
        let mut uses = BTreeMap::new();
        if let Some(p) = input {
            uses.insert(
                p.root,
                builtin_mut
                    || function.is_some_and(|(s, _)| {
                        s.inputs.first().is_some_and(|m| m.0 == Borrow::RefMut)
                    }),
            );
        }
        for (i, arg) in args.iter().enumerate() {
            let x = &arg.value;
            let src = self.expr(x);
            let at = i + usize::from(receiver);
            let slot = self
                .inst
                .plans
                .get(&site)
                .and_then(|p| p.slots.get(at))
                .copied()
                .unwrap_or(at);
            let mode = function
                .and_then(|(s, _)| s.inputs.get(slot))
                .map_or(arg.mode, |m| m.0);
            let owned = function
                .and_then(|(s, _)| s.params.get(slot))
                .is_some_and(|p| p.owned);
            let writes = owned || mode == Borrow::RefMut || moved(x);
            // A move produces a fresh owner, but consumes the same source
            // location as an earlier argument might still be borrowing.
            let consumed = moved(x)
                .then(|| self.at(x))
                .flatten()
                .map(|id| self.place(id));
            if let Some(p) = src.or(consumed) {
                if writes {
                    self.access(p, &x.span, true);
                }
                if let Some(previous) = uses.insert(p.root, writes) {
                    if (self.guarded() || function.is_some_and(|(s, _)| s.hints.noarc))
                        && (previous || writes)
                        && (resource(self.ty(x)) || mode != Borrow::Value)
                    {
                        self.error(
                            &x.span,
                            "同一调用中出现冲突借用 / Conflicting borrows in one call",
                            LOAN,
                        );
                    }
                }
            }
            if result_source == Some(slot) {
                output = src;
            }
            if owned && !moved(x) {
                self.error(
                    &x.span,
                    "所有权参数必须显式转移 / Owned parameter requires explicit move",
                    MOVE,
                );
            }
            if !resource(self.ty(x)) && explicit(x).is_none() {
                continue;
            }
            if let Some((sig, _)) = function {
                if !self.inst.hints.noarc
                    && sig.hints.noarc
                    && mode == Borrow::RefMut
                    && !src.is_some_and(|p| matches!(p.life, Life::Region(_)))
                {
                    self.error(&x.span,"ARC 对象不能直接交给独占借用 / Cannot lend shared ARC storage exclusively across modes",MOVE);
                }
                if !owned && moved(x) && (sig.hints.noarc || self.inst.hints.noarc) {
                    self.error(
                        &x.span,
                        "借用参数不能接管所有权 / A borrowed parameter cannot accept move",
                        MOVE,
                    );
                }
                if !sig.hints.noarc
                    && !owned
                    && (self.inst.hints.noarc
                        || src.is_some_and(|p| {
                            matches!(p.life, Life::Region(_))
                                || self.inst.borrows.contains_key(&p.through)
                        }))
                {
                    self.error(&x.span,"不能把非拥有引用交给 ARC 函数 / Non-owning view crosses into ARC", "将接收方声明为 @noarc，或显式转移所有权 / Use a @noarc reader or an explicit owned parameter");
                }
                if mode == Borrow::RefMut
                    && src.is_some_and(|p| matches!(p.life, Life::Region(_)))
                    && matches!(self.ty(x),Ty::Named(n,ts) if n=="Vec" && ts.iter().any(resource))
                {
                    self.error(&x.span,"区域元素的可变借用不能跨调用传递 / Cannot transfer region elements through a mutable call",LIFE);
                }
            } else if builtin_mut {
                let region = input.and_then(|p| {
                    if let Life::Region(id) = p.life {
                        Some(id)
                    } else {
                        None
                    }
                });
                self.store(x, src, region);
            } else if let Some(field) = fields.get(slot) {
                if let Some((mode, label)) = borrowed(&field.ty) {
                    if label.is_none()
                        || !src.is_some_and(|p| matches!(p.life,Life::Region(r) if Some(r)==arena))
                    {
                        self.error(
                            &x.span,
                            "字段引用来源不满足区域约束 / Invalid borrowed field lifetime",
                            LABEL,
                        );
                    }
                    if let Some(p) = src {
                        let mutable = mode == Borrow::RefMut;
                        if mutable
                            && (!matches!(x.kind, E::Name(_))
                                || p.mode != Borrow::Value
                                || !self.at(x).is_some_and(|id| {
                                    self.inst
                                        .locals
                                        .iter()
                                        .any(|l| l.name.span.start == id && l.mutable)
                                }))
                        {
                            self.error(&x.span,"独占字段需要可写的区域所有者 / Exclusive field needs a mutable region owner",LOAN);
                        }
                        self.access(p, &x.span, mutable);
                        if let Life::Region(id) = p.life {
                            self.stored.entry(p.root).or_insert((id, mode));
                        }
                    }
                } else if arena.is_some() {
                    self.error(&x.span,"区域记录中的引用字段需要区域标注 / Region reference field requires a label",LABEL);
                } else {
                    self.store(x, src, None);
                }
            } else if matches!(name, "std.option.Some" | "std.result.Ok" | "std.result.Err") {
                self.store(x, src, None);
            } else if !matches!(
                name,
                "std.io.print"
                    | "std.fmt.format"
                    | "std.text.byte_len"
                    | "std.result.is_ok"
                    | "std.option.is_some"
                    | "print"
                    | "str"
            ) && src
                .is_some_and(|p| self.inst.hints.noarc || matches!(p.life, Life::Region(_)))
            {
                self.error(
                    &x.span,
                    "不能向未知调用隐式交付资源 / Cannot implicitly transfer a resource to an indirect call",
                    MOVE,
                );
            }
        }
        if let Some((_, f)) = function {
            if let Some((mode, _)) = f.signature.result.as_ref().and_then(borrowed) {
                if output.is_none() {
                    self.error(
                        &e.span,
                        "借用结果缺少活的输入位置 / Borrowed result needs a live argument",
                        LIFE,
                    );
                }
                return output.map(|p| Place { mode, ..p });
            }
        }
        None
    }

    pub(super) fn expr(&mut self, e: &Expr) -> Option<Place> {
        match &e.kind {
            E::Name(n) => {
                let p = self.place(*self.inst.names.get(&n.span.start)?);
                self.access(p, &n.span, false);
                return Some(p);
            }
            E::Call { callee, args, .. } => return self.call(e, callee, args, None),
            E::Group(e) => return self.expr(e),
            E::Unary { op, operand } => {
                let p = self.expr(operand);
                if let Some(p) = p {
                    match op {
                        U::Move => {
                            self.access(p, &e.span, true);
                            if (p.borrowed()
                                && (self.inst.hints.noarc
                                    || self.inst.borrows.contains_key(&p.through)))
                                || matches!(p.life, Life::Region(_))
                            {
                                self.error(&e.span,"禁止移动借用或区域对象 / Cannot move a borrowed or region value",LIFE);
                            }
                            if self.guarded() && !matches!(operand.kind, E::Name(_)) {
                                self.error(
                                    &e.span,
                                    "禁止部分移动 / Cannot partially move an owner",
                                    MOVE,
                                );
                            }
                        }
                        U::Ref | U::RefMut => return Some(p),
                        U::Await | U::Spawn if self.guarded() && p.borrowed() => self.error(
                            &e.span,
                            "借用不能跨线程或挂起点 / Borrow crosses suspension",
                            LIFE,
                        ),
                        _ => {}
                    }
                }
            }
            E::Member { object, .. } => {
                let mut p = self.expr(object)?;
                if self.field_mode(e) == Some(Borrow::Ref) {
                    p.mode = Borrow::Ref;
                }
                return Some(p);
            }
            E::Index { object, index } => {
                if self.guarded()
                    && self
                        .ty(object)
                        .args("Map")
                        .is_some_and(|a| a.get(1).is_some_and(resource))
                {
                    self.error(&e.span,"映射的借用元素不能转交所有权 / Cannot take ownership of a borrowed map element",LIFE);
                }
                let p = self.expr(object);
                self.expr(index);
                if resource(self.ty(e)) && p.is_some_and(|p| matches!(p.life, Life::Region(_))) {
                    return p.map(|p| Place {
                        mode: Borrow::Ref,
                        ..p
                    });
                }
                return p;
            }
            E::Slice { object, start, end } => {
                let p = self.expr(object);
                for i in [start, end].into_iter().flatten() {
                    self.expr(i);
                }
                if self.guarded() && self.ty(e).args("Slice").is_some() {
                    return p.map(|p| Place {
                        mode: Borrow::Ref,
                        ..p
                    });
                }
            }
            E::Binary {
                op: BinaryOp::Mul,
                left,
                right,
            } if self.guarded() && matches!(left.kind, E::Vector(_)) => {
                if self
                    .ty(left)
                    .args("Vec")
                    .is_some_and(|ts| ts.iter().any(resource))
                {
                    self.error(
                        &left.span,
                        "重复初始化会复制唯一所有者 / Cannot repeat an affine resource",
                        "使用推导式逐项构造 / Construct each element independently",
                    );
                }
                self.expr(left);
                self.expr(right);
            }
            E::Binary { left, right, .. }
            | E::Range {
                start: left,
                end: right,
                ..
            } => {
                self.expr(left);
                self.expr(right);
            }
            E::Vector(xs) | E::Tuple(xs) => {
                for x in xs {
                    let p = self.expr(x);
                    self.store(x, p, None);
                }
            }
            E::Dictionary(items) => {
                for (k, v) in items {
                    for x in [k, v] {
                        let p = self.expr(x);
                        self.store(x, p, None);
                    }
                }
            }
            E::Comprehension {
                key,
                value,
                iterable,
                filter,
                ..
            } => {
                self.expr(iterable);
                if let Some(x) = filter {
                    self.expr(x);
                }
                for x in key.iter().chain(std::iter::once(value)) {
                    let p = self.expr(x);
                    self.store(x, p, None);
                }
            }
            E::Interpolated(items) => {
                for part in items {
                    if let StringPart::Expr(x) = part {
                        self.expr(x);
                    }
                }
            }
            E::Lambda { body, .. } => {
                for (_, id) in self.inst.names.range(body.span.clone()) {
                    if self.inst.borrows.contains_key(id)
                        || (self.inst.hints.noarc
                            && *id < e.span.start
                            && self
                                .inst
                                .locals
                                .iter()
                                .any(|l| l.name.span.start == *id && resource(&l.ty)))
                    {
                        self.error(
                            &e.span,
                            "闭包不能捕获非拥有值 / Closure captures a scoped reference",
                            LIFE,
                        );
                        break;
                    }
                }
                self.expr(body);
            }
            E::Pipe { input, stage } => {
                let p = self.expr(input);
                self.store(input, p, None);
                for a in &stage.args {
                    let p = self.expr(&a.value);
                    self.store(&a.value, p, None);
                }
            }
            E::Comparison { operands, .. } => {
                for item in operands {
                    self.expr(item);
                }
            }
            E::OptionalField { object, .. } => {
                // The intermediate payloads stay borrowed until the last
                // field. No ownership may be transferred from this borrow.
                let mut root = object.as_ref();
                while let E::OptionalField { object, .. } = &root.kind {
                    root = object;
                }
                self.expr(root);
                if self.guarded()
                    && self
                        .ty(e)
                        .args("Option")
                        .is_some_and(|ts| ts.iter().any(resource))
                {
                    self.error(
                        &e.span,
                        "可选借用不能复制资源 / Optional projection cannot copy an affine resource",
                        LIFE,
                    );
                }
            }
            E::Coalesce { left, right } => {
                self.expr(left);
                let fallback = self.expr(right);
                self.store(right, fallback, None);
                if self.guarded() && resource(self.ty(e)) {
                    self.error(
                        &left.span,
                        "?? 不能复制唯一所有者 / Cannot coalesce an affine resource",
                        MOVE,
                    );
                }
            }
            E::Propagate(x) => {
                let p = self.expr(x);
                if self.guarded()
                    && p.is_some()
                    && matches!(self.ty(x),Ty::Named(_,args) if args.iter().any(resource))
                {
                    self.error(
                        &e.span,
                        "传播含资源的结果需要移动 / Propagation requires an owned result",
                        MOVE,
                    );
                }
            }
            E::Literal(_) | E::Comptime(_) => {}
        }
        None
    }
}
