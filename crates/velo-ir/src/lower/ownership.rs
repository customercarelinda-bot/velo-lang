//! Ownership lowering. A region mark dominates its lexical scope, and travels
//! with the cleanup stack on every branch. No per-allocation cleanup is queued.
use super::*;
use ast::UnaryOp as U;

impl Builder<'_, '_> {
    pub(super) fn noarc(&self) -> bool {
        self.inst.hints.noarc
    }

    pub(super) fn region(&mut self, name: &Name, body: &Block) -> Result<()> {
        let depth = self.env.len();
        let mark = self.rt("velo_region_enter", vec![], Ret::I64);
        self.guard(mark, "cannot enter region");
        self.env.push(Scope {
            region: Some((name.span.start, mark)),
            ..Scope::default()
        });
        self.statements(body)?;
        if self.live {
            self.cleanup(depth)?;
        }
        Ok(())
    }

    pub(super) fn region_storage(&mut self, size: u32, align: u32) -> Value {
        let n = self.num(i64::from(size));
        let alignment = self.num(i64::from(align));
        let address = self.rt("velo_region_alloc", vec![n, alignment], Ret::I64);
        self.guard(address, "region allocation failed");
        address
    }

    pub(super) fn region_value(&mut self, site: &Span, value: &Expr, ty: &Ty) -> Result<Value> {
        let active = self
            .env
            .iter()
            .rev()
            .find_map(|s| s.region)
            .map(|(name, _)| name);
        if active.is_none() || active != self.inst.regions.get(&site.start).copied() {
            return Err(error(
                site,
                "allocation must target the innermost active region",
            ));
        }
        let original = std::mem::replace(&mut self.allocating_region, true);
        // Affect only this constructor. A nested argument may itself be
        // passed to an ordinary ARC function and needs its normal allocator.
        let result = self.inner(value, ty);
        self.allocating_region = original;
        let v = result?;
        if matches!(ty, Ty::Int | Ty::UInt | Ty::Float | Ty::Char | Ty::Bool) {
            let address = self.region_storage(8, 8);
            self.store(address, 0, v);
            return Ok(self.load(address, 0));
        }
        if !self.views.contains(&v) {
            return Err(error(
                site,
                "construct the value directly inside arena.alloc(...)",
            ));
        }
        Ok(v)
    }

    pub(super) fn original_key(&self, key: usize) -> usize {
        self.env
            .iter()
            .rev()
            .flat_map(|s| &s.aliases)
            .find_map(|(alias, owner)| (*alias == key).then_some(*owner))
            .unwrap_or(key)
    }

    /// A local loan resolves to an existing SSA binding. Writes through a
    /// mutable loan update the same loop and branch parameters as its owner.
    pub(super) fn declare(&mut self, name: &Name, expr: &Expr, mutable: bool) -> Result<()> {
        let key = name.span.start;
        let ty = self.local(name)?;
        if self.inst.borrows.contains_key(&key) {
            let mut referent = expr;
            while let E::Group(inner)
            | E::Unary {
                op: U::Ref | U::RefMut,
                operand: inner,
            } = &referent.kind
            {
                referent = inner;
            }
            if let E::Name(n) = &referent.kind {
                if self.inst.names.contains_key(&n.span.start) {
                    let owner = self.key(n)?;
                    self.env.last_mut().unwrap().aliases.push((key, owner));
                    return Ok(());
                }
            }
            let val = self.eval(referent)?;
            self.bind(key, val, ty, mutable);
        } else {
            let val = self.binding_expr(expr, mutable)?;
            self.bind(key, val, ty, mutable);
        }
        Ok(())
    }

    /// Read-only uses do not acquire a second owner. If the parent expression
    /// created its base as a temporary, keep that base until its last use.
    pub(super) fn view_expr(&self, expr: &Expr) -> bool {
        let at = (expr.span.start, expr.span.end);
        if let Some(id) = self.inst.calls.get(&at) {
            return self
                .module
                .analysis
                .instances
                .get(id)
                .is_some_and(|f| f.borrowed_result);
        }
        if self.inst.globals.contains_key(&expr.span.start) {
            return false;
        }
        match &expr.kind {
            E::Name(n) => self.inst.names.get(&n.span.start).is_some_and(|key| {
                self.noarc()
                    || self.inst.borrows.contains_key(key)
                    || self
                        .find(self.original_key(*key))
                        .is_some_and(|v| self.views.contains(&v.val))
            }),
            E::Group(g) => self.view_expr(g),
            E::Unary {
                op: U::Ref | U::RefMut,
                ..
            } => true,
            E::Index { object, .. } => {
                if self.type_of(expr).is_ok_and(|t| self.soa(&t)) {
                    return false;
                }
                !self
                    .type_of(object)
                    .is_ok_and(|ty| args(&ty, "Map").is_some())
                    && (self.noarc() || self.view_expr(object))
            }
            E::Member { object, field } => {
                self.noarc() || self.view_expr(object) || self.borrowed_field(object, field)
            }
            _ => false,
        }
    }

    pub(super) fn borrowed_field(&self, object: &Expr, field: &Name) -> bool {
        self.type_of(object)
            .ok()
            .and_then(|ty| self.module.analysis.layouts.get(&ty.to_string()))
            .is_some_and(|def| def.borrowed_fields.contains(&field.text))
    }

    pub(super) fn destroy(&mut self, value: Value) {
        if self.views.contains(&value) {
            return;
        }
        if self.noarc() {
            // unique_destroy invokes __drop__ once, then destroys owned
            // fields and frees storage without touching the strong count.
            self.rt("velo_unique_destroy", vec![value], Ret::I32);
        } else {
            self.emit(Op::Release(value));
        }
    }

    pub(super) fn bind_holder(&mut self, value: Value, ty: Ty, source: &Expr) {
        let borrowed = self.view_expr(source);
        self.bind(usize::MAX, value, ty, false);
        if borrowed {
            self.env.last_mut().unwrap().vars.last_mut().unwrap().own = false;
        }
    }

    pub(super) fn store_value(&mut self, x: Value, t: &Ty) -> Result<Value> {
        if self.views.contains(&x) {
            return Ok(x);
        }
        if self.noarc() && self.managed(t) {
            self.handoff(x);
            return Ok(x);
        }
        self.duplicate(x, t)
    }

    /// Take an evaluated temporary out of the cleanup stack when the call
    /// or store commits. Prior early exits still see it on the stack.
    pub(super) fn handoff(&mut self, value: Value) {
        if let Some(i) = self.temps.iter().rposition(|&v| v == value) {
            self.temps.remove(i);
        }
    }
}
