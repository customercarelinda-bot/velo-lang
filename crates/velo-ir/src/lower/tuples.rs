//! A parallel assignment is a list of SSA uses followed by a list of definitions.
//! Only a tuple used as a first-class value needs a record layout.
use super::*;

/// Internal direct-call ABI. The first result is returned in a register, the
/// remaining words in caller storage. Function pointers retain their usual ABI.
pub(super) const UNPACK: &str = "$unpack";

impl Builder<'_, '_> {
    pub(super) fn divmod(&mut self, args: &[Value], span: &Span) -> Result<[Value; 2]> {
        let &[a, b] = args else {
            return Err(error(span, "divmod arity"));
        };
        Ok([self.binary(Bin::Div, a, b), self.binary(Bin::Rem, a, b)])
    }

    /// Fill a materialized tuple in source order. Later expressions may change
    /// an earlier source record. Keep the partially filled result on the
    /// cleanup stack until every component (including any `?`) succeeds.
    pub(super) fn tuple_value(&mut self, items: &[Expr], t: &Ty) -> Result<Value> {
        let layout = self.layout(t)?;
        let types = t
            .tuple_fields()
            .ok_or_else(|| error(&self.inst.span, "tuple type"))?;
        let tuple = self.record(layout.size, &layout.references);
        self.temps.push(tuple);
        for (i, (expr, field)) in items.iter().zip(types).enumerate() {
            let mark = self.temps.len();
            let part = self.eval(expr)?;
            let offset = 16 + layout.offsets[&i.to_string()] as i32;
            if is_fixed_value(field) {
                self.set_field(tuple, offset, part, field)?;
            } else if value_record(self.module.analysis, field) {
                self.record_copy(tuple, offset, part, 16, field)?;
            } else {
                self.consume(part, field);
                self.emit(Op::Store(tuple, offset, part, width(field)));
            }
            self.clear(mark);
        }
        Ok(self.consume(tuple, t))
    }

    /// A nested record is stored inline. Its synthetic base is used only to
    /// read fields or make an independent copy, never to retain the base.
    pub(super) fn borrow_tuple_field(
        &mut self,
        v: Value,
        ty: &Ty,
        i: usize,
        field_ty: &Ty,
    ) -> Result<Value> {
        let off = self.layout(ty)?.offsets[&i.to_string()] as i32;
        Ok(if is_fixed_value(field_ty) {
            self.offset(v, 16 + off)
        } else if value_record(self.module.analysis, field_ty) {
            let delta = self.num(i64::from(off));
            self.binary(Bin::Add, v, delta)
        } else {
            self.emit(Op::Load(v, 16 + off, width(field_ty)))
        })
    }

    /// All managed components stay live through the whole assignment, including
    /// any overwrites of their source. Scalar components are plain SSA values.
    fn tuple_parts(&mut self, e: &Expr) -> Result<Vec<Value>> {
        let ty = self.type_of(e)?;
        let types = ty
            .tuple_fields()
            .ok_or_else(|| error(&e.span, "expected a tuple"))?;
        match &e.kind {
            E::Group(inner) => return self.tuple_parts(inner),
            E::Tuple(items) => {
                let mut values = Vec::with_capacity(items.len());
                for (item, t) in items.iter().zip(types) {
                    let value = self.owned_expr(item)?;
                    if self.managed(t) {
                        self.temps.push(value);
                    }
                    values.push(value);
                }
                return Ok(values);
            }
            E::Call {
                callee,
                args,
                type_args,
            } => {
                let id = self.inst.calls.get(&(e.span.start, e.span.end));
                if id.is_some_and(|name| name == "$divmod") {
                    let xs = args
                        .iter()
                        .map(|arg| self.eval(&arg.value))
                        .collect::<Result<Vec<_>>>()?;
                    return Ok(self.divmod(&xs, &e.span)?.to_vec());
                }
                let callee_inst = id.and_then(|name| self.module.analysis.instances.get(name));
                if types.len() > 1
                    && !types.iter().any(|t| stack_value(self.module.analysis, t))
                    && callee_inst.is_some_and(|f| {
                        let virtual_call = f.receiver
                            && self
                                .module
                                .analysis
                                .layouts
                                .get(&f.params[0].1.to_string())
                                .is_some_and(|layout| layout.is_class);
                        f.external.is_none() && !virtual_call && !f.is_async && !f.is_generator
                    })
                {
                    let mark = self.temps.len();
                    let slot = self.emit(Op::Stack {
                        size: (types.len() as u32 - 1) * 8,
                        align: 8,
                    });
                    let first =
                        self.call_with_output(callee, args, type_args, &e.span, &ty, Some(slot))?;
                    self.clear(mark);
                    let mut values = vec![first];
                    values.extend((1..types.len()).map(|i| self.load(slot, (i as i32 - 1) * 8)));
                    for (&v, t) in values.iter().zip(types) {
                        if self.managed(t) {
                            self.temps.push(v);
                        }
                    }
                    return Ok(values);
                }
            }
            _ => {}
        }
        let v = self.eval(e)?;
        let layout = self.layout(&ty)?;
        let mut values = Vec::with_capacity(types.len());
        for (i, t) in types.iter().enumerate() {
            let offset = layout.offsets[&i.to_string()] as i32;
            let part = self.field(v, 16 + offset, t)?;
            if self.managed(t) {
                self.temps.push(part);
            }
            values.push(part);
        }
        Ok(values)
    }

    /// A permutation of owned locals preserves every strong count. Even value
    /// records can change owners here without copying any of their bytes.
    fn permute_locals(&mut self, targets: &[Expr], value: &Expr) -> bool {
        let E::Tuple(items) = &value.kind else {
            return false;
        };
        let local = |expr: &Expr| {
            let E::Name(name) = &expr.kind else {
                return None;
            };
            let key = *self.inst.names.get(&name.span.start)?;
            self.find(key)
                .filter(|v| v.own && !v.cell)
                .map(|v| (key, v.val))
        };
        let mut old = BTreeSet::new();
        let mut new = BTreeSet::new();
        let mut bindings = Vec::with_capacity(targets.len());
        for (dst, src) in targets.iter().zip(items) {
            let (Some((key, _)), Some((from, val))) = (local(dst), local(src)) else {
                return false;
            };
            if !old.insert(from) || !new.insert(key) {
                return false;
            }
            bindings.push((key, val));
        }
        if targets.len() != items.len() || old != new {
            return false;
        }
        for (key, val) in bindings {
            self.update(key, val);
        }
        true
    }

    fn take_parts(&mut self, values: &[Value], types: &[Ty]) {
        for (&v, t) in values.iter().zip(types).rev() {
            self.consume(v, t);
        }
    }

    pub(super) fn multi_assign(
        &mut self,
        mutable: Option<bool>,
        targets: &[Expr],
        value: &Expr,
    ) -> Result<()> {
        if self.permute_locals(targets, value) {
            return Ok(());
        }
        let ty = self.type_of(value)?;
        // Evaluate the source exactly once. Check before writing any target,
        // including '_' and existing locals which may alias this vector.
        let vector_types;
        let (values, types) = if let Some([elem]) = args(&ty, "Vec") {
            let seq = self.eval(value)?;
            let len = self.collection_len(seq, &ty)?;
            let count = self.num(targets.len() as i64);
            let ok = self.binary(Bin::Eq, len, count);
            self.guard(ok, "unpacking length mismatch");
            let mut fields = Vec::with_capacity(targets.len());
            for i in 0..targets.len() {
                let index = self.num(i as i64);
                let part = self.index(seq, index, &ty, elem)?;
                if self.managed(elem) {
                    self.temps.push(part);
                }
                fields.push(part);
            }
            vector_types = vec![elem.clone(); targets.len()];
            (fields, vector_types.as_slice())
        } else {
            (self.tuple_parts(value)?, ty.tuple_fields().unwrap())
        };
        if targets.len() != values.len() {
            return Err(error(&value.span, "unpacking arity"));
        }
        // Names cannot fail halfway through a write, so transfer their owned
        // inputs directly. Other places may require bounds checks and cleanup.
        let transfer = targets
            .iter()
            .all(|e| matches!(&e.kind, E::Name(n) if n.text != "_"));
        if transfer {
            self.take_parts(&values, types);
        }
        for (dst, v) in targets.iter().zip(values) {
            if let E::Name(name) = &dst.kind {
                if name.text == "_" {
                    continue;
                }
                if self.inst.names.contains_key(&name.span.start) {
                    let key = self.key(name)?;
                    let ty = self.type_of(dst)?;
                    let old = self.read(key);
                    if stack_value(self.module.analysis, &ty) {
                        self.copy_stack(old, v, &ty)?;
                        continue;
                    }
                    if !transfer {
                        self.retain(v, &ty);
                    }
                    self.drop_local(old, &ty);
                    self.update(key, v);
                } else {
                    let ty = self.local(name)?;
                    if !transfer {
                        self.retain(v, &ty);
                    }
                    self.bind(name.span.start, v, ty, mutable.unwrap_or(false));
                }
            } else {
                self.assign(dst, v)?;
            }
        }
        Ok(())
    }

    pub(super) fn return_parts(&mut self, e: &Expr) -> Result<()> {
        let values = self.tuple_parts(e)?;
        let out = self.inst.params.len() as Value;
        let types = self
            .inst
            .result
            .tuple_fields()
            .ok_or_else(|| error(&e.span, "tuple result"))?;
        self.take_parts(&values, types);
        for (i, &v) in values.iter().enumerate().skip(1) {
            self.store(out, (i as i32 - 1) * 8, v);
        }
        self.exit(values[0])
    }
}
