use super::*;

impl Builder<'_, '_> {
    pub(super) fn record(&mut self, size: u32, refs: &[u32]) -> Value {
        self.record_with_drop(size, refs, None)
    }
    fn record_with_drop(&mut self, size: u32, refs: &[u32], drop: Option<&str>) -> Value {
        if self.allocating_region {
            let p = self.region_storage(size + 16, 8);
            let bytes = self.num(i64::from(size));
            self.store(p, 0, bytes);
            return p;
        }
        let n = self.num(size as i64);
        let ptr = if refs.is_empty() {
            self.num(0)
        } else {
            self.emit(Op::Data(
                refs.iter().flat_map(|i| i.to_ne_bytes()).collect(),
            ))
        };
        let count = self.num(refs.len() as i64);
        let v = if let Some(symbol) = drop {
            let callback = self.emit(Op::FuncAddr(symbol.to_owned()));
            self.rt(
                "velo_record_new_with_drop",
                vec![n, ptr, count, callback],
                Ret::I64,
            )
        } else {
            self.rt("velo_record_new", vec![n, ptr, count], Ret::I64)
        };
        self.guard(v, "record allocation failed");
        v
    }
    pub(super) fn layout(&self, t: &Ty) -> Result<RecordLayout> {
        record_layout(self.module.analysis, t)
            .ok_or_else(|| error(&self.inst.span, format!("invalid layout {t}")))
    }
    pub(super) fn record_copy(
        &mut self,
        dst: Value,
        to: i32,
        src: Value,
        from: i32,
        t: &Ty,
    ) -> Result<()> {
        let layout = self.layout(t)?;
        let def = &self.module.analysis.layouts[&t.to_string()];
        for (index, (name, ty)) in def.fields.iter().enumerate() {
            let off = layout.offsets[name] as i32;
            if let Some(kind) = def
                .c_fields
                .get(index)
                .and_then(|s| c_scalar(self.module.analysis, s))
            {
                let x = self.emit(Op::Foreign(
                    Box::new(COp::Read(kind, from + off)),
                    vec![src],
                ));
                self.emit(Op::Foreign(
                    Box::new(COp::Write(kind, to + off)),
                    vec![dst, x],
                ));
            } else if def.borrowed_fields.contains(name) {
                let x = self.load(src, from + off);
                self.store(dst, to + off, x);
            } else if is_fixed_value(ty) {
                let a = self.offset(dst, to + off);
                let b = self.offset(src, from + off);
                self.copy_stack(a, b, ty)?;
            } else if value_record(self.module.analysis, ty) {
                self.record_copy(dst, to + off, src, from + off, ty)?;
            } else {
                let x = self.emit(Op::Load(src, from + off, width(ty)));
                self.retain(x, ty);
                if managed(ty) {
                    let old = self.load(dst, to + off);
                    if self.noarc() {
                        // Inlining a value-record into its owner consumes its
                        // owned fields. The temporary still frees the shell.
                        let empty = self.num(0);
                        self.store(src, from + off, empty);
                        self.destroy(old);
                    } else {
                        self.release(old, ty);
                    }
                }
                self.emit(Op::Store(dst, to + off, x, width(ty)));
            }
        }
        Ok(())
    }
    /// 对结构体作独立复制，其余引用共享载荷并取得新的强引用。
    pub(super) fn duplicate(&mut self, v: Value, t: &Ty) -> Result<Value> {
        if self.views.contains(&v) {
            Ok(v)
        } else if stack_value(self.module.analysis, t) {
            let p = self.stack_slot(t)?;
            self.copy_stack(p, v, t)?;
            Ok(p)
        } else if value_record(self.module.analysis, t) {
            let l = self.layout(t)?;
            let p = self.record(l.size, &l.references);
            self.record_copy(p, 16, v, 16, t)?;
            Ok(p)
        } else {
            Ok(self.retain(v, t))
        }
    }
    pub(super) fn field_at(&self, t: &Ty, name: &Name) -> Result<i32> {
        self.layout(t)?
            .offsets
            .get(&name.text)
            .map(|&i| 16 + i as i32)
            .ok_or_else(|| error(&name.span, "unknown field offset"))
    }
    pub(super) fn set_field(&mut self, base: Value, at: i32, x: Value, ty: &Ty) -> Result<()> {
        if is_fixed_value(ty) {
            let dest = self.offset(base, at);
            self.copy_stack(dest, x, ty)?;
        } else if value_record(self.module.analysis, ty) {
            self.record_copy(base, at, x, 16, ty)?;
        } else if self.views.contains(&base) {
            self.emit(Op::Store(base, at, x, width(ty)));
        } else if self.noarc() && managed(ty) {
            let old = self.load(base, at);
            self.handoff(x);
            self.destroy(old);
            self.emit(Op::Store(base, at, x, width(ty)));
        } else {
            self.retain(x, ty);
            if managed(ty) {
                let old = self.load(base, at);
                self.release(old, ty);
            }
            self.emit(Op::Store(base, at, x, width(ty)));
        }
        Ok(())
    }
    pub(super) fn field(&mut self, base: Value, at: i32, ty: &Ty) -> Result<Value> {
        if (self.noarc() || self.views.contains(&base)) && (managed(ty) || is_fixed_value(ty)) {
            let p = if is_fixed_value(ty) {
                self.offset(base, at)
            } else if value_record(self.module.analysis, ty) {
                self.offset(base, at - 16)
            } else {
                self.load(base, at)
            };
            if self.views.contains(&base) {
                self.views.insert(p);
            }
            return Ok(p);
        }
        if stack_value(self.module.analysis, ty) {
            let from = self.offset(base, if is_fixed_value(ty) { at } else { at - 16 });
            self.duplicate(from, ty)
        } else if value_record(self.module.analysis, ty) {
            let l = self.layout(ty)?;
            let result = self.record(l.size, &l.references);
            self.record_copy(result, 16, base, at, ty)?;
            Ok(result)
        } else {
            let x = self.emit(Op::Load(base, at, width(ty)));
            Ok(self.retain(x, ty))
        }
    }
    pub(super) fn construct(&mut self, t: &Ty, xs: &[Value]) -> Result<Value> {
        let layout = self.layout(t)?;
        let def = &self.module.analysis.layouts[&t.to_string()];
        let p = if stack_value(self.module.analysis, t) {
            self.stack_slot(t)?
        } else {
            self.record_with_drop(
                layout.size + layout.virtuals.len() as u32 * 8,
                &layout.references,
                def.destructor.as_deref(),
            )
        };
        for ((name, ty), &x) in def.fields.iter().zip(xs) {
            let at = 16 + layout.offsets[name] as i32;
            if def.borrowed_fields.contains(name) {
                self.store(p, at, x);
            } else if self.noarc() && managed(ty) && !value_record(self.module.analysis, ty) {
                self.handoff(x);
                self.store(p, at, x);
            } else {
                let kind = self.c_field(t, name);
                self.write_member(p, at, x, ty, kind)?;
            }
        }
        if !layout.virtuals.is_empty() {
            let delta = self.num(layout.size as i64 + 16);
            let table = self.binary(Bin::Add, p, delta);
            self.store(p, 16, table);
            for (i, id) in layout.virtuals.iter().enumerate() {
                let f = self.emit(Op::FuncAddr(id.clone()));
                self.store(table, i as i32 * 8, f);
            }
        }
        Ok(p)
    }
    pub(super) fn variant_info(&self, t: &Ty, variant: &str) -> Result<(i64, Vec<Ty>)> {
        if let Some(layout) = self.module.analysis.layouts.get(&t.to_string()) {
            if let Some(tag) = layout.c_variants.iter().position(|name| name == variant) {
                return Ok((tag as i64, vec![]));
            }
            if let Some((tag, (_, fields))) = layout
                .variants
                .iter()
                .enumerate()
                .find(|(_, (name, _))| name.as_str() == variant)
            {
                return Ok((tag as i64, fields.clone()));
            }
        }
        Err(error(
            &self.inst.span,
            format!("unknown variant {t}.{variant}"),
        ))
    }
    pub(super) fn variant(&mut self, t: &Ty, name: &str, fields: &[Value]) -> Result<Value> {
        let (id, types) = self.variant_info(t, name)?;
        if fields.len() != types.len() {
            return Err(error(&self.inst.span, "variant arity"));
        }
        let refs = types
            .iter()
            .enumerate()
            .filter(|(_, t)| managed(t))
            .map(|(i, _)| 8 + i as u32 * 8)
            .collect::<Vec<_>>();
        let p = self.record(8 + fields.len() as u32 * 8, &refs);
        let tag = self.num(id);
        self.store(p, 16, tag);
        for (i, (&v, ty)) in fields.iter().zip(&types).enumerate() {
            let x = self.store_value(v, ty)?;
            self.store(p, 24 + i as i32 * 8, x);
        }
        Ok(p)
    }
    pub(super) fn optional(
        &mut self,
        ty: &Ty,
        status: Value,
        output: Value,
        take: bool,
    ) -> Result<Value> {
        let present = self.fork();
        let absent = self.fork();
        let done = self.join(1);
        self.branch(status, &absent, &present);
        self.begin(&absent);
        let none = self.variant(ty, "none", &[])?;
        self.jump(&done, &[none]);
        self.begin(&present);
        let val = self.load(output, 0);
        let some = self.variant(ty, "Some", &[val])?;
        if take {
            self.release(val, &args(ty, "Option").unwrap()[0]);
        }
        self.jump(&done, &[some]);
        self.begin(&done);
        Ok(done.extra[0])
    }
}
