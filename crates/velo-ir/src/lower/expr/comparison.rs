//! Control-flow operators. All operands are evaluated only on the paths that
//! consume them, and each cleanup edge owns exactly its live temporaries.
use super::*;
use ast::CompareOp;

impl Builder<'_, '_> {
    pub(super) fn comparison(&mut self, xs: &[Expr], ops: &[CompareOp]) -> Result<Value> {
        if xs.len() != ops.len() + 1 || ops.is_empty() {
            return Err(error(&self.inst.span, "invalid comparison"));
        }
        let mark = self.temps.len();
        let end = (ops.len() > 1).then(|| self.join(1));
        let mut left = self.eval(&xs[0])?;
        for (i, op) in ops.iter().enumerate() {
            let after_left = self.temps.len();
            let right = self.eval(&xs[i + 1])?;
            let pair = xs[i].span.start..xs[i + 1].span.end;
            let test = match op {
                CompareOp::Binary(op) => {
                    self.compare_values(*op, left, right, self.type_of(&xs[i])?, &pair)?
                }
                CompareOp::In | CompareOp::NotIn => {
                    let seq = self.type_of(&xs[i + 1])?;
                    let found = self.member_test(left, right, &seq, &pair)?;
                    if *op == CompareOp::NotIn {
                        let zero = self.num(0);
                        self.binary(Bin::Eq, found, zero)
                    } else {
                        found
                    }
                }
            };
            let Some(ref end) = end else { return Ok(test) };
            if i + 1 < ops.len() {
                // Drop the consumed left operand on both edges. Keep the
                // right operand and any temporary that backs its view.
                let right_temps = self.temps.split_off(after_left);
                self.clear(mark);
                self.temps.extend(right_temps);
                let next = self.fork();
                let failed = self.fork();
                self.branch(test, &next, &failed);
                self.begin(&failed);
                self.clear(mark);
                self.jump(end, &[test]);
                self.begin(&next);
                left = right;
            } else {
                self.clear(mark);
                self.jump(end, &[test]);
            }
        }
        let end = end.unwrap();
        self.begin(&end);
        Ok(end.extra[0])
    }

    fn compare_values(
        &mut self,
        op: B,
        left: Value,
        right: Value,
        t: Ty,
        span: &Span,
    ) -> Result<Value> {
        if let Some(id) = self.inst.calls.get(&(span.start, span.end)) {
            let test = self.emit(Op::Call(id.clone(), vec![left, right]));
            return Ok(if op == B::Ne {
                let zero = self.num(0);
                self.binary(Bin::Eq, test, zero)
            } else {
                test
            });
        }
        self.scalar(op, left, right, t, span)
    }

    fn member_test(&mut self, key: Value, seq: Value, t: &Ty, pair: &Span) -> Result<Value> {
        let zero = self.num(0);
        if *t == Ty::String {
            let at = self.rt("velo_std_str_find", vec![seq, key], Ret::I64);
            return Ok(self.binary(Bin::Ge, at, zero));
        }
        if args(t, "Map").is_some() || args(t, "std.collections.Set").is_some() {
            // A Set is backed by a Map[T, Bool]. Read its table by layout,
            // not a magic offset. The lookup status alone answers membership.
            let map = if args(t, "Map").is_some() {
                seq
            } else {
                let field = Name {
                    text: "table".into(),
                    span: pair.clone(),
                };
                let off = self.field_at(t, &field)?;
                self.load(seq, off)
            };
            let slot = self.slot();
            let code = self.rt("velo_dict_get", vec![map, key, slot], Ret::I32);
            return Ok(self.binary(Bin::Eq, code, zero));
        }

        let Ty::Named(_, params) = t else {
            return Err(error(pair, "invalid sequence"));
        };
        let ty = params
            .first()
            .ok_or_else(|| error(pair, "invalid element"))?;
        let len = self.collection_len(seq, t)?;
        let header = self.join(1);
        let end = self.join(1);
        self.jump(&header, &[zero]);
        self.begin(&header);
        let index = header.extra[0];
        let body = self.fork();
        let missing = self.fork();
        let more = self.binary(Bin::Ult, index, len);
        self.branch(more, &body, &missing);
        self.begin(&missing);
        self.jump(&end, &[zero]);
        self.begin(&body);
        let element = if is_array(t) {
            let at = self.fixed_at(seq, index, ty)?;
            self.load(at, 0)
        } else {
            let (source, pos) = self.sequence_at(seq, index, t);
            if self.soa(ty) {
                let place = self.soa_row(source, pos, ty)?;
                self.soa_read(&place, ty)?
            } else {
                self.rt("velo_words_get", vec![source, pos], Ret::I64)
            }
        };
        let matched = self.compare_values(B::Eq, key, element, ty.clone(), pair)?;
        if self.soa(ty) && self.managed(ty) {
            self.destroy(element);
        }
        let found = self.fork();
        let next = self.fork();
        self.branch(matched, &found, &next);
        self.begin(&found);
        self.jump(&end, &[matched]);
        self.begin(&next);
        let one = self.num(1);
        let incremented = self.binary(Bin::Add, index, one);
        self.jump(&header, &[incremented]);
        self.begin(&end);
        Ok(end.extra[0])
    }

    /// Collapse a?.b?.c ?? default into a tag check per optional step and
    /// one shared fallback block. No intermediate Option boxes are built.
    pub(super) fn optional_chain(
        &mut self,
        mut root: &Expr,
        fallback: Option<&Expr>,
        out: &Ty,
    ) -> Result<Value> {
        let mut fields = Vec::new();
        while let E::OptionalField { object, field } = &root.kind {
            if args(&self.type_of(object)?, "Result").is_some() {
                break;
            }
            fields.push(field);
            root = object;
        }
        let mut current = self.eval(root)?;
        let mut t = self.type_of(root)?;
        let absent = self.fork();
        let done = self.join(1);
        // While walking the path, we only borrow out of the root. The final
        // projection takes ownership before the root temporary is released.
        loop {
            let field = fields.pop();
            if let Some([payload]) = args(&t, "Option") {
                if field.is_none() && fallback.is_none() && !self.noarc() {
                    // The final field is itself optional. Flatten it.
                    let result = self.retain(current, &t);
                    self.jump(&done, &[result]);
                    break;
                }
                let (some, _) = self.variant_info(&t, "Some")?;
                let tag = self.load(current, 16);
                let expected = self.num(some);
                let ok = self.binary(Bin::Eq, tag, expected);
                let present = self.fork();
                self.branch(ok, &present, &absent);
                self.begin(&present);
                current = self.load(current, 24);
                t = payload.clone();
            }
            let Some(field) = field else {
                let result = if fallback.is_none() {
                    self.variant(out, "Some", &[current])?
                } else {
                    self.duplicate(current, out)?
                };
                self.jump(&done, &[result]);
                break;
            };
            let ty = self
                .module
                .analysis
                .layouts
                .get(&t.to_string())
                .and_then(|l| l.fields.iter().find(|(name, _)| *name == field.text))
                .map(|(_, ty)| ty.clone())
                .ok_or_else(|| error(&field.span, "missing optional projection"))?;
            let off = self.field_at(&t, field)?;
            if fields.is_empty() && args(&ty, "Option").is_none() {
                let kind = self.c_field(&t, &field.text);
                let val = self.read_member(current, off, &ty, kind)?;
                let result = if fallback.is_none() {
                    let some = self.variant(out, "Some", &[val])?;
                    self.release(val, &ty);
                    some
                } else {
                    val
                };
                self.jump(&done, &[result]);
                break;
            }
            current = if value_record(self.module.analysis, &ty) {
                self.offset(current, off - 16)
            } else {
                self.load(current, off)
            };
            t = ty;
        }
        self.begin(&absent);
        let result = if let Some(other) = fallback {
            if self.view_expr(other) {
                let v = self.eval(other)?;
                self.duplicate(v, out)?
            } else {
                self.owned_expr(other)?
            }
        } else {
            self.variant(out, "none", &[])?
        };
        self.jump(&done, &[result]);
        self.begin(&done);
        Ok(done.extra[0])
    }
}
