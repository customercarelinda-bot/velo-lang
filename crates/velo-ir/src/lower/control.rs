use super::*;

impl Builder<'_, '_> {
    fn condition(&mut self, e: &Expr) -> Result<Value> {
        let mark = self.temps.len();
        let x = self.eval(e)?;
        self.clear(mark);
        Ok(x)
    }
    // 构造、函数返回和内联字段读取均已提供独立值，直接转移即可。
    // 变量与索引读取可能共享底层存储，需要在值语义边界复制。
    pub(super) fn needs_copy(&self, e: &Expr, ty: &Ty) -> bool {
        if stack_value(self.module.analysis, ty) {
            // 借来的子数组与只读数据必须在成为独立绑定时复制。
            return !matches!(
                e.kind,
                E::Vector(_)
                    | E::Binary { .. }
                    | E::Unary {
                        op: ast::UnaryOp::Minus,
                        ..
                    }
            ) && (!matches!(e.kind, E::Call { .. })
                || self
                    .inst
                    .plans
                    .get(&(e.span.start, e.span.end))
                    .is_some_and(|p| p.folded.is_some()));
        }
        value_record(self.module.analysis, ty)
            && !matches!(e.kind, E::Call { .. } | E::Member { .. } | E::Tuple(_))
    }
    pub(super) fn owned_expr(&mut self, e: &Expr) -> Result<Value> {
        let ty = self.type_of(e)?;
        let v = self.eval(e)?;
        if self.views.contains(&v) || (self.noarc() && self.managed(&ty)) {
            return Ok(self.consume(v, &ty));
        }
        if self.needs_copy(e, &ty) {
            let copy = self.duplicate(v, &ty)?;
            self.consume(v, &ty);
            self.release(v, &ty);
            Ok(copy)
        } else {
            Ok(self.consume(v, &ty))
        }
    }

    pub(super) fn binding_expr(&mut self, e: &Expr, mutable: bool) -> Result<Value> {
        // 只读绑定可以直接保存常量表的地址。可写绑定必须独占数据副本。
        if !mutable
            && is_array(&self.type_of(e)?)
            && (self.inst.globals.contains_key(&e.span.start)
                || self
                    .inst
                    .plans
                    .get(&(e.span.start, e.span.end))
                    .is_some_and(|p| p.folded.is_some()))
        {
            return self.eval(e);
        }
        self.owned_expr(e)
    }

    pub(super) fn statements(&mut self, b: &Block) -> Result<()> {
        if self.debug_slots.is_some() && self.env.len() > 1 {
            self.env.last_mut().unwrap().source = b.span.start;
        }
        for s in &b.statements {
            if !self.live {
                break;
            }
            if !matches!(
                s.kind,
                S::LocalFunction(_) | S::Loop(_) | S::While { .. } | S::For { .. }
            ) {
                self.debug_point(s.span.start);
            }
            let mark = self.temps.len();
            match &s.kind {
                S::Expr(e) => {
                    self.eval(e)?;
                }
                S::Binding {
                    name,
                    value,
                    mutable,
                    ..
                } => {
                    self.declare(name, value, *mutable)?;
                }
                S::Multi {
                    mutable,
                    targets,
                    value,
                } => self.multi_assign(*mutable, targets, value)?,
                S::LocalFunction(_) => {}
                S::Assign {
                    target:
                        Expr {
                            kind: E::Name(n), ..
                        },
                    value,
                } if self
                    .inst
                    .locals
                    .iter()
                    .any(|l| l.name.span.start == n.span.start) =>
                {
                    self.declare(n, value, false)?;
                }
                S::Assign { target, value } => {
                    let x = self.eval(value)?;
                    self.assign(target, x)?;
                }
                S::Return(Some(e)) if self.name.ends_with(tuples::UNPACK) => {
                    self.return_parts(e)?;
                }
                S::Return(e) => {
                    let x = if let Some(e) = e {
                        if self.inst.borrowed_result {
                            self.eval(e)?
                        } else {
                            self.owned_expr(e)?
                        }
                    } else {
                        self.num(0)
                    };
                    self.exit(x)?;
                }
                S::Defer(body) => self.env.last_mut().unwrap().defers.push(body.clone()),
                S::Unsafe(body) => self.scoped(body)?,
                S::Region { name, body } => self.region(name, body)?,
                S::If {
                    branches,
                    otherwise,
                } => {
                    let done = self.join(0);
                    let mut reaches = false;
                    for (pos, (cond, body)) in branches.iter().enumerate() {
                        let test = self.condition(cond)?;
                        let yes = self.fork();
                        let no = self.fork();
                        if pos == 0 {
                            self.predict(s.likely, &yes, &no);
                        }
                        self.branch(test, &yes, &no);
                        self.begin(&yes);
                        self.scoped(body)?;
                        if self.live {
                            self.jump(&done, &[]);
                            reaches = true;
                        }
                        self.begin(&no);
                    }
                    if let Some(body) = otherwise {
                        self.scoped(body)?;
                    }
                    if self.live {
                        self.jump(&done, &[]);
                        reaches = true;
                    }
                    if reaches {
                        self.begin(&done);
                    }
                }
                S::Loop(body) => self.iterate(None, body, None, None, s.span.start)?,
                S::While { condition, body } => {
                    self.iterate(Some(condition), body, None, s.likely, s.span.start)?
                }
                S::For {
                    pattern,
                    iterable,
                    body,
                } => {
                    if let Some(range) = self.range_bounds(iterable)? {
                        self.range_for(range, pattern, body, s.span.start)?;
                    } else if args(&self.type_of(iterable)?, "Map").is_some() {
                        self.map_for(iterable, pattern, body, s.span.start)?;
                    } else if let Some([elem]) = args(&self.type_of(iterable)?, "Iterator") {
                        let depth = self.env.len();
                        self.env.push(Scope::default());
                        let cursor = self.owned_expr(iterable)?;
                        self.bind_holder(cursor, self.type_of(iterable)?, iterable);
                        self.cursor_loop(cursor, elem, pattern, Some(s.span.start), |b| {
                            b.statements(body)
                        })?;
                        self.cleanup(depth)?;
                    } else {
                        self.iterate(None, body, Some((iterable, pattern)), None, s.span.start)?;
                    }
                }
                S::Break | S::Continue => {
                    let lp = self
                        .loops
                        .last()
                        .ok_or_else(|| error(&s.span, "missing loop"))?;
                    let dest = if matches!(s.kind, S::Break) {
                        lp.end.clone()
                    } else {
                        lp.next.clone()
                    };
                    self.cleanup(dest.depth)?;
                    self.jump(&dest, &[]);
                }
                S::Match { value, arms } => self.match_subject(value, arms)?,
                S::Try { body, handlers } => {
                    let catch = self.join(1);
                    let end = self.join(0);
                    self.handlers.push(catch.clone());
                    self.scoped(body)?;
                    self.handlers.pop();
                    if self.live {
                        self.jump(&end, &[]);
                    }
                    self.begin(&catch);
                    let err = catch.extra[0];
                    let ty = self
                        .inst
                        .catches
                        .get(&s.span.start)
                        .cloned()
                        .ok_or_else(|| error(&s.span, "missing catch type"))?;
                    self.env.push(Scope::default());
                    self.bind(usize::MAX, err, ty.clone(), false);
                    self.handle(err, &ty, handlers)?;
                    if self.live {
                        self.cleanup(end.depth)?;
                        self.jump(&end, &[]);
                    }
                    self.begin(&end);
                }
                S::Raise(e) => {
                    let ty = self.type_of(e)?;
                    let x = self.owned_expr(e)?;
                    self.raise(x, &ty)?;
                }
                S::Yield(value) => self.suspend(value)?,
            }
            if self.live {
                self.clear(mark);
            }
        }
        Ok(())
    }

    pub(super) fn raise(&mut self, v: Value, ty: &Ty) -> Result<()> {
        self.clear(0);
        if let Some(handler) = self.handlers.last().cloned() {
            self.cleanup(handler.depth)?;
            self.jump(&handler, &[v]);
        } else {
            let result = self.result.clone();
            let err = self.variant(&result, "Err", &[v])?;
            self.release(v, ty);
            self.exit(err)?;
        }
        Ok(())
    }

    pub(super) fn propagate(&mut self, v: Value, t: &Ty) -> Result<Value> {
        let result = args(t, "Result");
        let (ok, fields) = self.variant_info(t, if result.is_some() { "Ok" } else { "Some" })?;
        let tag = self.load(v, 16);
        let k = self.num(ok);
        let pass = self.binary(Bin::Eq, tag, k);
        let good = self.fork();
        let bad = self.fork();
        self.branch(pass, &good, &bad);
        self.begin(&bad);
        if let Some(ts) = result {
            let e = self.load(v, 24);
            self.take_payload(v, e, &ts[1])?;
            self.raise(e, &ts[1])?;
        } else {
            let none = self.variant(&self.result.clone(), "none", &[])?;
            self.exit(none)?;
        }
        self.begin(&good);
        let payload = self.load(v, 24);
        self.take_payload(v, payload, &fields[0])?;
        Ok(payload)
    }

    /// `?` transfers a variant payload before the surrounding cleanup stack
    /// frees the tag and remaining fields on success or on the error edge.
    fn take_payload(&mut self, variant: Value, payload: Value, t: &Ty) -> Result<()> {
        if self.noarc() && managed(t) {
            if !self.temps.contains(&variant) {
                return Err(error(
                    &self.inst.span,
                    "propagating a resource requires an owned temporary",
                ));
            }
            let empty = self.num(0);
            self.store(variant, 24, empty);
        } else {
            self.retain(payload, t);
        }
        Ok(())
    }

    fn predict(&mut self, likely: Option<bool>, yes: &Join, no: &Join) {
        if let Some(likely) = likely {
            self.fun.blocks[if likely { no.block } else { yes.block }].cold = true;
        }
    }
    fn iterate(
        &mut self,
        cond: Option<&Expr>,
        body: &Block,
        iter: Option<(&Expr, &Pattern)>,
        likely: Option<bool>,
        site: usize,
    ) -> Result<()> {
        let depth = self.env.len();
        self.env.push(Scope::default());
        let it = if let Some((e, pattern)) = iter {
            let t = self.type_of(e)?;
            let seq = self.owned_expr(e)?;
            let zero = self.num(0);
            self.bind_holder(seq, t.clone(), e);
            self.bind(usize::MAX - 1, zero, Ty::Int, true);
            Some((seq, t, pattern))
        } else {
            None
        };
        let head = self.join(0);
        let end = self.join(0);
        self.jump(&head, &[]);
        self.begin(&head);
        self.debug_point(site);
        let mut item = None;
        let test = if let Some((seq, ty, p)) = it {
            let pos = self.read(usize::MAX - 1);
            let len = self.collection_len(seq, &ty)?;
            let t = args(&ty, "Vec")
                .or_else(|| args(&ty, "Slice"))
                .or_else(|| args(&ty, "Array"))
                .and_then(|ts| ts.first())
                .cloned()
                .ok_or_else(|| error(&p.span, "iterator type"))?;
            item = Some((seq, ty, pos, t, p));
            Some(self.binary(Bin::Ult, pos, len))
        } else if let Some(c) = cond {
            Some(self.condition(c)?)
        } else {
            None
        };
        if let Some(test) = test {
            let yes = self.fork();
            let no = self.fork();
            self.predict(likely, &yes, &no);
            self.branch(test, &yes, &no);
            self.begin(&no);
            self.jump(&end, &[]);
            self.begin(&yes);
        }
        self.loops.push(Loop {
            next: head.clone(),
            end: end.clone(),
        });
        self.env.push(Scope::default());
        if let Some((seq, t, pos, elem, p)) = item {
            let val = self.index(seq, pos, &t, &elem)?;
            self.bind_pattern(p, val, &elem)?;
            self.release(val, &elem);
            let one = self.num(1);
            let inc = self.binary(Bin::Add, pos, one);
            self.update(usize::MAX - 1, inc);
        }
        self.statements(body)?;
        if self.live {
            self.cleanup(head.depth)?;
            self.jump(&head, &[]);
        }
        self.loops.pop();
        self.begin(&end);
        self.cleanup(depth)
    }

    /// 嵌套值字段的地址基于原对象，写入过程中不能先复制整个内层值。
    pub(super) fn place(&mut self, e: &Expr) -> Result<(Value, i32)> {
        match &e.kind {
            E::Member { object, field }
                if value_record(self.module.analysis, &self.type_of(e)?)
                    && !self.borrowed_field(object, field) =>
            {
                let (p, off) = self.place(object)?;
                Ok((p, off + self.field_at(&self.type_of(object)?, field)? - 16))
            }
            E::Group(g) => self.place(g),
            _ => Ok((self.eval(e)?, 0)),
        }
    }
    pub(super) fn assign(&mut self, dst: &Expr, x: Value) -> Result<()> {
        let t = self.type_of(dst)?;
        match &dst.kind {
            E::Name(n) => {
                let key = self.key(n)?;
                let old = self.read(key);
                if stack_value(self.module.analysis, &t) {
                    return self.copy_stack(old, x, &t);
                }
                let copy = self.store_value(x, &t)?;
                self.drop_local(old, &t);
                self.update(key, copy);
            }
            E::Group(g) => self.assign(g, x)?,
            E::Member { object, field } => {
                if let Some(place) = self.soa_projection(dst, &t, false)? {
                    return self.soa_write(&place, x, &t);
                }
                let (base, offset) = self.place(object)?;
                let off = offset + self.field_at(&self.type_of(object)?, field)?;
                if self.borrowed_field(object, field) {
                    self.store(base, off, x);
                    return Ok(());
                }
                let kind = self.c_field(&self.type_of(object)?, &field.text);
                self.write_member(base, off, x, &t, kind)?;
            }
            E::Index { object, index } => {
                if self.is_operator(&dst.span) {
                    return self.set_index(object, index, x, &dst.span);
                }
                let seq = self.sequence_base(object)?;
                let idx = self.eval(index)?;
                if is_array(&self.type_of(object)?) {
                    self.check_index(seq, idx, &self.type_of(object)?)?;
                    let dest = self.fixed_at(seq, idx, &t)?;
                    return self.store_element(dest, x, &t);
                }
                self.check_index(seq, idx, &self.type_of(object)?)?;
                if self.soa_vec(&self.type_of(object)?) {
                    let place = self.soa_row(seq, idx, &t)?;
                    return self.soa_write(&place, x, &t);
                }
                let value = self.store_value(x, &t)?;
                self.rt("velo_words_set", vec![seq, idx, value], Ret::I32);
            }
            _ => return Err(error(&dst.span, "assignment target")),
        }
        Ok(())
    }
}
