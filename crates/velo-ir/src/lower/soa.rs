//! The owner is an ordinary ARC record containing a fixed table of Vec handles.
//! One buffer per scalar leaf keeps existing Words growth, alignment, bounds,
//! ARC and native SIMD machinery. Standalone records keep their normal ABI.
use super::*;

#[derive(Clone)]
struct Leaf {
    // Byte offsets from the start of the payload (without the record header).
    row: i32,
    table: i32,
    ty: Ty,
}

pub(super) struct Place {
    owner: Value,
    index: Value,
    fields: Vec<Leaf>,
}

impl Builder<'_, '_> {
    pub(super) fn soa(&self, elem: &Ty) -> bool {
        matches!(elem, Ty::Named(..))
            && self
                .module
                .analysis
                .layouts
                .get(&elem.to_string())
                .is_some_and(|l| l.soa)
    }

    pub(super) fn soa_vec(&self, t: &Ty) -> bool {
        matches!(args(t, "Vec"), Some([elem]) if self.soa(elem))
    }

    fn collect_leaves(&self, ty: &Ty, row: i32, leaves: &mut Vec<Leaf>) -> Result<()> {
        if value_record(self.module.analysis, ty) {
            let def = &self.module.analysis.layouts[&ty.to_string()];
            if !def.borrowed_fields.is_empty() || def.repr_c {
                return Err(error(
                    &self.inst.span,
                    "@soa requires owned fields and native layouts",
                ));
            }
            let layout = self.layout(ty)?;
            for (name, field) in &def.fields {
                self.collect_leaves(field, row + layout.offsets[name] as i32, leaves)?;
            }
        } else {
            if !matches!(
                ty,
                Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char | Ty::String
            ) {
                return Err(error(
                    &self.inst.span,
                    format!("@soa unsupported leaf type {ty}"),
                ));
            }
            if self.noarc() && managed(ty) {
                return Err(error(
                    &self.inst.span,
                    "use scalar fields in @noarc @soa vectors",
                ));
            }
            leaves.push(Leaf {
                row,
                table: leaves.len() as i32 * 8,
                ty: ty.clone(),
            });
        }
        Ok(())
    }

    fn leaves(&self, elem: &Ty) -> Result<Vec<Leaf>> {
        let mut fields = vec![];
        self.collect_leaves(elem, 0, &mut fields)?;
        Ok(fields)
    }

    pub(super) fn soa_new(&mut self, elem: &Ty, n: Value) -> Result<Value> {
        let fields = self.leaves(elem)?;
        let refs: Vec<u32> = fields.iter().map(|f| f.table as u32).collect();
        let owner = self.record(8 * refs.len() as u32, &refs);
        for f in &fields {
            let refs = self.num(managed(&f.ty) as i64);
            let buf = self.rt("velo_words_with_capacity", vec![refs, n], Ret::I64);
            self.guard(buf, "cannot reserve @soa column");
            self.store(owner, 16 + f.table, buf);
        }
        Ok(owner)
    }

    pub(super) fn soa_push(&mut self, owner: Value, row: Value, elem: &Ty) -> Result<()> {
        for f in self.leaves(elem)? {
            let buf = self.load(owner, 16 + f.table);
            let value = self.emit(Op::Load(row, 16 + f.row, width(&f.ty)));
            self.retain(value, &f.ty);
            // Never continue after a partial append: every column must have
            // the same row count before control can return to the user.
            let rc = self.rt("velo_words_push", vec![buf, value], Ret::I32);
            let zero = self.num(0);
            let success = self.binary(Bin::Eq, rc, zero);
            self.guard(success, "cannot grow @soa column");
        }
        Ok(())
    }

    pub(super) fn soa_row(&self, owner: Value, index: Value, elem: &Ty) -> Result<Place> {
        Ok(Place {
            owner,
            index,
            fields: self.leaves(elem)?,
        })
    }

    /// Resolve rows[i].position.x in one pass. Evaluate the receiver and
    /// subscript once. A scalar projection never materialises the parent row.
    pub(super) fn soa_projection(
        &mut self,
        e: &Expr,
        ty: &Ty,
        loan: bool,
    ) -> Result<Option<Place>> {
        let mut expr = e;
        let mut path = vec![];
        loop {
            match &expr.kind {
                E::Member { object, field } => {
                    path.push(field);
                    expr = object;
                }
                E::Group(inner) => expr = inner,
                _ => break,
            }
        }
        let E::Index { object, index } = &expr.kind else {
            return Ok(None);
        };
        let seq_ty = self.type_of(object)?;
        let Some([elem]) = args(&seq_ty, "Vec").or_else(|| args(&seq_ty, "Slice")) else {
            return Ok(None);
        };
        if !self.soa(elem) {
            return Ok(None);
        }
        let mut parent = elem;
        let mut offset = 0;
        for name in path.into_iter().rev() {
            offset += self.field_at(parent, name)? - 16;
            let def = &self.module.analysis.layouts[&parent.to_string()];
            parent = &def
                .fields
                .iter()
                .find(|(n, _)| *n == name.text)
                .ok_or_else(|| error(&name.span, "unknown @soa field"))?
                .1;
        }
        let mut fields = self.leaves(elem)?;
        let size = if value_record(self.module.analysis, ty) {
            self.layout(ty)?.size as i32
        } else {
            1
        };
        fields.retain(|f| (offset..offset + size).contains(&f.row));
        for f in &mut fields {
            f.row -= offset;
        }
        // The straight-line scalar path cannot replace the owner or run user
        // code before the access. Loans and effectful indices keep it alive.
        let seq = match &object.kind {
            E::Name(n)
                if !loan
                    && !managed(ty)
                    && matches!(index.kind, E::Name(_) | E::Literal(_))
                    && self.inst.names.contains_key(&n.span.start) =>
            {
                self.read(self.key(n)?)
            }
            _ => self.sequence_base(object)?,
        };
        let idx = self.eval(index)?;
        if managed(ty) || args(&seq_ty, "Slice").is_some() {
            self.check_index(seq, idx, &seq_ty)?;
        }
        let (owner, index) = self.sequence_at(seq, idx, &seq_ty);
        Ok(Some(Place {
            owner,
            index,
            fields,
        }))
    }

    /// Raw loads and stores are restricted to scalar columns. Keep a physical
    /// check even under --unchecked-bounds: stale slices and mutable loans
    /// can outlive a shrink. No calls can resize the buffer after this point.
    fn soa_address(&mut self, place: &Place) -> Value {
        let column = self.load(place.owner, 16 + place.fields[0].table);
        let n = self.rt("velo_words_len", vec![column], Ret::I64);
        let ok = self.binary(Bin::Ult, place.index, n);
        self.guard(ok, SOA_BOUNDS_MESSAGE);
        let base = self.rt("velo_words_data", vec![column], Ret::I64);
        let bytes = self.num(8);
        let offset = self.binary(Bin::Mul, place.index, bytes);
        self.binary(Bin::Add, base, offset)
    }

    pub(super) fn soa_read(&mut self, place: &Place, t: &Ty) -> Result<Value> {
        if !managed(t) {
            let addr = self.soa_address(place);
            return Ok(self.load(addr, 0));
        }
        let row = if value_record(self.module.analysis, t) {
            let layout = self.layout(t)?;
            Some(if stack_value(self.module.analysis, t) {
                self.stack_slot(t)?
            } else {
                self.record(layout.size, &layout.references)
            })
        } else {
            None
        };
        for f in &place.fields {
            let buf = self.load(place.owner, 16 + f.table);
            let v = self.rt("velo_words_get", vec![buf, place.index], Ret::I64);
            self.retain(v, &f.ty);
            if let Some(row) = row {
                self.emit(Op::Store(row, 16 + f.row, v, width(&f.ty)));
            } else {
                return Ok(v);
            }
        }
        row.ok_or_else(|| error(&self.inst.span, "empty @soa projection"))
    }

    pub(super) fn soa_write(&mut self, place: &Place, x: Value, t: &Ty) -> Result<()> {
        if !managed(t) {
            let addr = self.soa_address(place);
            self.store(addr, 0, x);
            return Ok(());
        }
        for f in &place.fields {
            let value = if value_record(self.module.analysis, t) {
                self.emit(Op::Load(x, 16 + f.row, width(&f.ty)))
            } else {
                x
            };
            let buf = self.load(place.owner, 16 + f.table);
            self.retain(value, &f.ty);
            let rc = self.rt("velo_words_set", vec![buf, place.index, value], Ret::I32);
            let zero = self.num(0);
            let ok = self.binary(Bin::Eq, rc, zero);
            self.guard(ok, "invalidated @soa index");
        }
        Ok(())
    }

    /// Both Vec.get and columnar Vec.pop produce an owned Option.
    pub(super) fn vec_option(
        &mut self,
        seq: Value,
        vec_ty: &Ty,
        t: &Ty,
        idx: Option<Value>,
    ) -> Result<Value> {
        let elem = &args(t, "Option").unwrap()[0];
        let len = self.collection_len(seq, vec_ty)?;
        let pos = if let Some(i) = idx {
            i
        } else {
            let one = self.num(1);
            self.binary(Bin::Sub, len, one)
        };
        let valid = self.binary(Bin::Ult, pos, len);
        let hit = self.fork();
        let miss = self.fork();
        let done = self.join(1);
        self.branch(valid, &hit, &miss);
        self.begin(&miss);
        let none = self.variant(t, "none", &[])?;
        self.jump(&done, &[none]);
        self.begin(&hit);
        let row = self.index(seq, pos, vec_ty, elem)?;
        if idx.is_none() {
            let slot = self.slot();
            for f in self.leaves(elem)? {
                let buf = self.load(seq, 16 + f.table);
                self.rt("velo_words_pop", vec![buf, slot], Ret::I32);
                if managed(&f.ty) {
                    let val = self.load(slot, 0);
                    self.release(val, &f.ty);
                }
            }
        }
        let some = self.variant(t, "Some", &[row])?;
        self.release(row, elem);
        self.jump(&done, &[some]);
        self.begin(&done);
        Ok(done.extra[0])
    }

    /// Native collection helpers take ordinary Words, never a column table.
    /// Keep reverse columnar. Transpose only at the two snapshot boundaries.
    pub(super) fn soa_external(&mut self, symbol: &str, mut xs: Vec<Value>) -> Result<Value> {
        let input = self.inst.params.first().and_then(|(_, ty)| args(ty, "Vec"));
        let output = args(&self.inst.result, "Vec");
        match (symbol, input, output) {
            ("velo_std_reverse", Some([elem]), _) => {
                for f in self.leaves(elem)? {
                    let column = self.load(xs[0], 16 + f.table);
                    let kind = self.num(expr::display_kind(&f.ty).unwrap());
                    self.rt(symbol, vec![column, kind], Ret::I64);
                }
                Ok(self.num(0))
            }
            ("velo_std_iter_snapshot", Some([elem]), _) => {
                let owner = xs[0];
                let n = self.collection_len(owner, &self.inst.params[0].1)?;
                let refs = self.num(1);
                let rows = self.rt("velo_words_with_capacity", vec![refs, n], Ret::I64);
                self.guard(rows, "cannot reserve @soa snapshot");
                self.indices(n, |b, i| {
                    let place = b.soa_row(owner, i, elem)?;
                    let row = b.soa_read(&place, elem)?;
                    b.rt("velo_words_push", vec![rows, row], Ret::I32);
                    Ok(())
                })?;
                xs[0] = rows;
                let snapshot = self.rt(symbol, xs, Ret::I64);
                // The cursor owns the transferred row buffer, not its outer handle.
                self.destroy(rows);
                Ok(snapshot)
            }
            ("velo_std_deque_items", _, Some([elem])) => {
                let rows = self.rt(symbol, xs, Ret::I64);
                let n = self.rt("velo_words_len", vec![rows], Ret::I64);
                let owner = self.soa_new(elem, n)?;
                self.indices(n, |b, i| {
                    let row = b.rt("velo_words_get", vec![rows, i], Ret::I64);
                    b.soa_push(owner, row, elem)
                })?;
                self.destroy(rows);
                Ok(owner)
            }
            _ => Err(error(
                &self.inst.span,
                format!("{symbol} requires a row-major vector"),
            )),
        }
    }
}
