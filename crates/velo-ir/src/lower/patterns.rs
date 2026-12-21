//! 对平坦、稠密的键发出 Switch。带守卫或递归子模式的分支按源码顺序测试。
//! 测试阶段只借用目标值，完整匹配后再复制绑定，避免失败分支取得部分所有权。
use super::*;
use ast::Literal;

struct Case<'a> {
    pattern: &'a Pattern,
    guard: Option<&'a Expr>,
    body: &'a Block,
}

fn binds_any(pattern: &Pattern) -> bool {
    matches!(pattern.kind, P::Wildcard | P::Binding(_))
}

struct Table {
    base: u64,
    targets: Vec<Option<usize>>,
    fallback: Option<usize>,
}

impl Builder<'_, '_> {
    fn pattern_variant(&self, p: &Pattern, ty: &Ty) -> Result<(i64, Vec<Ty>)> {
        let name = match &p.kind {
            P::Constructor { path, .. } => {
                let original = &path
                    .last()
                    .ok_or_else(|| error(&p.span, "empty variant path"))?
                    .text;
                self.inst
                    .globals
                    .get(&p.span.start)
                    .and_then(|id| id.rsplit('.').next())
                    .unwrap_or(original)
            }
            P::Literal(Literal::None) => "none",
            _ => return Err(error(&p.span, "expected a variant pattern")),
        };
        self.variant_info(ty, name)
    }

    /// 仅可在已判定模式成立的路径上，或不可反驳的 for 模式上调用。
    pub(super) fn bind_pattern(&mut self, p: &Pattern, v: Value, ty: &Ty) -> Result<()> {
        match &p.kind {
            P::Binding(name) => {
                if self.noarc() || self.views.contains(&v) {
                    self.bind(name.span.start, v, ty.clone(), false);
                    self.env.last_mut().unwrap().vars.last_mut().unwrap().own = false;
                    return Ok(());
                }
                let copy = self.duplicate(v, ty)?;
                self.bind(name.span.start, copy, ty.clone(), false);
            }
            P::Constructor { fields, .. } if ty.tuple_fields().is_some() => {
                let types = ty.tuple_fields().unwrap();
                for (i, (child, field_ty)) in fields.iter().zip(types).enumerate() {
                    if matches!(child.kind, P::Binding(_) | P::Constructor { .. }) {
                        let part = self.borrow_tuple_field(v, ty, i, field_ty)?;
                        self.bind_pattern(child, part, field_ty)?;
                    }
                }
            }
            P::Constructor { fields, .. } => {
                let (_, types) = self.pattern_variant(p, ty)?;
                for (i, (p, field_ty)) in fields.iter().zip(types).enumerate() {
                    if matches!(p.kind, P::Binding(_) | P::Constructor { .. }) {
                        let child = self.load(v, 24 + 8 * i as i32);
                        self.bind_pattern(p, child, &field_ty)?;
                    }
                }
            }
            P::Wildcard | P::Literal(_) => {}
        }
        Ok(())
    }

    fn test_pattern(&mut self, p: &Pattern, v: Value, ty: &Ty, miss: &Join) -> Result<()> {
        let mut children = None;
        let test = match &p.kind {
            P::Wildcard | P::Binding(_) => return Ok(()),
            P::Constructor { fields, .. } if ty.tuple_fields().is_some() => {
                let types = ty.tuple_fields().unwrap();
                for (i, (child, field_ty)) in fields.iter().zip(types).enumerate() {
                    if !binds_any(child) {
                        let part = self.borrow_tuple_field(v, ty, i, field_ty)?;
                        self.test_pattern(child, part, field_ty, miss)?;
                    }
                }
                return Ok(());
            }
            P::Constructor { .. } | P::Literal(Literal::None) => {
                let (tag, types) = self.pattern_variant(p, ty)?;
                if let P::Constructor { fields, .. } = &p.kind {
                    children = Some((fields, types));
                }
                let actual = self.load(v, 16);
                let expected = self.num(tag);
                self.binary(Bin::Eq, actual, expected)
            }
            P::Literal(lit) => {
                let other = self.literal(lit, ty)?;
                let eq = match ty {
                    Ty::String => {
                        let order = self.rt("velo_str_compare", vec![v, other], Ret::I64);
                        let zero = self.num(0);
                        self.binary(Bin::Eq, order, zero)
                    }
                    Ty::Float => self.binary(Bin::FEq, v, other),
                    _ => self.binary(Bin::Eq, v, other),
                };
                if self.managed(ty) {
                    self.destroy(other);
                }
                eq
            }
        };
        let yes = self.fork();
        self.branch(test, &yes, miss);
        self.begin(&yes);
        // 不同变体的内存大小可能不同。载荷读取必须由本层标签测试支配。
        if let Some((fields, types)) = children {
            for (i, (p, field_ty)) in fields.iter().zip(types).enumerate() {
                if !binds_any(p) {
                    let child = self.load(v, 24 + 8 * i as i32);
                    self.test_pattern(p, child, &field_ty, miss)?;
                }
            }
        }
        Ok(())
    }

    fn dense_table(&self, ty: &Ty, arms: &[ast::MatchArm]) -> Result<Option<Table>> {
        if ty.tuple_fields().is_some() {
            return Ok(None);
        }
        let mut keys = Vec::new();
        let mut fallback = None;
        for (i, arm) in arms.iter().enumerate() {
            if arm.guard.is_some() {
                return Ok(None);
            }
            let key = match &arm.pattern.kind {
                P::Wildcard | P::Binding(_) if i + 1 == arms.len() => {
                    fallback = Some(i);
                    break;
                }
                P::Constructor { fields, .. } if fields.iter().all(binds_any) => {
                    self.pattern_variant(&arm.pattern, ty)?.0 as u64
                }
                P::Literal(Literal::None) => self.pattern_variant(&arm.pattern, ty)?.0 as u64,
                P::Literal(Literal::Bool(b)) => u64::from(*b),
                P::Literal(Literal::Char(c)) => *c as u64,
                P::Literal(Literal::Integer(text)) => {
                    let Some(n) = super::expr::integer(text) else {
                        return Ok(None);
                    };
                    n
                }
                _ => return Ok(None),
            };
            keys.push(key);
        }
        if keys.len() < 2 {
            return Ok(None);
        }
        let base = *keys.iter().min().unwrap();
        let distance = keys.iter().max().unwrap() - base;
        // 稀疏或跨度过大的整数键改用比较链，不按任意用户整数分配数组。
        if distance >= 4096 || distance >= keys.len() as u64 * 2 {
            return Ok(None);
        }
        let mut targets = vec![None; distance as usize + 1];
        for (i, key) in keys.into_iter().enumerate() {
            if targets[(key - base) as usize].replace(i).is_some() {
                return Ok(None);
            }
        }
        Ok(Some(Table {
            base,
            targets,
            fallback,
        }))
    }

    fn dispatch(
        &mut self,
        value: Value,
        ty: &Ty,
        arms: &[ast::MatchArm],
        table: Table,
    ) -> Result<()> {
        let done = self.join(0);
        let entries: Vec<_> = arms.iter().map(|_| self.fork()).collect();
        let fallback = table
            .fallback
            .map(|i| entries[i].clone())
            .unwrap_or_else(|| self.fork());
        let mut index = if matches!(ty, Ty::Named(..)) {
            self.load(value, 16)
        } else {
            value
        };
        if table.base != 0 {
            // 先无符号检查下界，再减去最小键，使高位 UInt 和负 Int 不会触发减法溢出。
            let min = self.num(table.base as i64);
            let valid = self.binary(Bin::Uge, index, min);
            let pass = self.fork();
            self.branch(valid, &pass, &fallback);
            self.begin(&pass);
            index = self.binary(Bin::USub, index, min);
        }
        let default = fallback.block;
        let targets = table
            .targets
            .into_iter()
            .map(|case| case.map_or(default, |i| entries[i].block))
            .collect();
        self.end(Term::Switch {
            index,
            targets,
            default,
        });
        let mut reaches = false;
        for (entry, arm) in entries.iter().zip(arms) {
            self.begin(entry);
            let depth = self.env.len();
            self.env.push(Scope::default());
            self.bind_pattern(&arm.pattern, value, ty)?;
            self.scoped(&arm.body)?;
            if self.live {
                self.cleanup(depth)?;
                self.jump(&done, &[]);
                reaches = true;
            }
        }
        if reaches {
            self.begin(&done);
        }
        Ok(())
    }

    fn sequential<'a>(
        &mut self,
        value: Value,
        ty: &Ty,
        cases: impl Iterator<Item = Case<'a>>,
        handler: bool,
    ) -> Result<()> {
        let done = self.join(0);
        let mut reaches = false;
        for arm in cases {
            let next = self.join(0);
            let miss = self.fork();
            self.test_pattern(arm.pattern, value, ty, &miss)?;
            let depth = self.env.len();
            self.env.push(Scope::default());
            self.bind_pattern(arm.pattern, value, ty)?;
            if let Some(guard) = arm.guard {
                let mark = self.temps.len();
                let condition = self.eval(guard)?;
                self.clear(mark);
                let yes = self.fork();
                let no = self.fork();
                self.branch(condition, &yes, &no);
                self.begin(&no);
                self.cleanup(depth)?;
                // 守卫可通过 ref var 改变外层变量。失败时也要合并这些写入。
                self.jump(&next, &[]);
                self.begin(&yes);
            }
            self.scoped(arm.body)?;
            if self.live {
                self.cleanup(depth)?;
                self.jump(&done, &[]);
                reaches = true;
            }
            if binds_any(arm.pattern) && arm.guard.is_none() {
                break;
            }
            self.begin(&miss);
            self.jump(&next, &[]);
            self.begin(&next);
        }
        if self.live {
            if handler && (!self.handlers.is_empty() || args(&self.result, "Result").is_some()) {
                if self.noarc() {
                    if let Some(holder) = self
                        .env
                        .iter_mut()
                        .rev()
                        .flat_map(|s| s.vars.iter_mut())
                        .find(|v| v.key == usize::MAX && v.val == value)
                    {
                        holder.own = false;
                    }
                } else {
                    self.retain(value, ty);
                }
                self.raise(value, ty)?;
            } else {
                // 前端已证明普通 match 和没有外层错误边界的 catch 穷尽。
                self.end(Term::Unreachable);
            }
        }
        if reaches {
            self.begin(&done);
        }
        Ok(())
    }

    pub(super) fn match_subject(&mut self, value: &Expr, arms: &[ast::MatchArm]) -> Result<()> {
        let ty = self.type_of(value)?;
        if self.match_scalar_lookup(value, &ty, arms)? {
            return Ok(());
        }
        let v = self.owned_expr(value)?;
        let depth = self.env.len();
        self.env.push(Scope::default());
        self.bind_holder(v, ty.clone(), value);
        self.match_arms(v, &ty, arms)?;
        if self.live {
            self.cleanup(depth)?;
        }
        Ok(())
    }

    /// Fuse the map ABI's (status, output slot) with a direct two-arm match.
    /// No Option value can escape: its only consumer is this statement, and
    /// only the scalar payload may be bound. Guarded/nested patterns, escaping
    /// Options and reference-valued maps keep ordinary variant ownership.
    fn match_scalar_lookup(
        &mut self,
        value: &Expr,
        ty: &Ty,
        arms: &[ast::MatchArm],
    ) -> Result<bool> {
        let Some([payload]) = args(ty, "Option") else {
            return Ok(false);
        };
        if !matches!(
            payload,
            Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char
        ) || arms.len() != 2
            || arms.iter().any(|a| a.guard.is_some())
        {
            return Ok(false);
        }
        let (object, key) = match &value.kind {
            E::Call {
                callee,
                args: inputs,
                ..
            } if self
                .inst
                .calls
                .get(&(value.span.start, value.span.end))
                .is_some_and(|id| id.split('[').next() == Some("Map.get")) =>
            {
                let (E::Member { object, .. }, [input]) = (&callee.kind, inputs.as_slice()) else {
                    return Ok(false);
                };
                (object.as_ref(), &input.value)
            }
            E::Index { object, index } if !self.is_operator(&value.span) => {
                (object.as_ref(), index.as_ref())
            }
            _ => return Ok(false),
        };
        if !matches!(args(&self.type_of(object)?,"Map"),Some([_,t]) if t==payload) {
            return Ok(false);
        }
        let hit = match (&arms[0].pattern.kind, &arms[1].pattern.kind) {
            (P::Constructor { .. }, P::Literal(Literal::None) | P::Wildcard) => 0,
            (P::Literal(Literal::None), P::Constructor { .. }) => 1,
            _ => return Ok(false),
        };
        let P::Constructor { fields, .. } = &arms[hit].pattern.kind else {
            unreachable!()
        };
        let [child] = fields.as_slice() else {
            return Ok(false);
        };
        if !binds_any(child) {
            return Ok(false);
        }
        let mark = self.temps.len();
        let map = self.sequence_base(object)?;
        let key = self.eval(key)?;
        let slot = self.slot();
        let status = self.rt("velo_dict_get", vec![map, key, slot], Ret::I32);
        // A successful lookup copied the full scalar word. As in eval(),
        // release temporary receiver and key before entering either branch.
        self.clear(mark);
        let entries = [self.fork(), self.fork()];
        let done = self.join(0);
        self.branch(status, &entries[1 - hit], &entries[hit]);
        let mut reaches = false;
        for (i, arm) in arms.iter().enumerate() {
            self.begin(&entries[i]);
            let depth = self.env.len();
            self.env.push(Scope::default());
            if i == hit && matches!(child.kind, P::Binding(_)) {
                // The ABI leaves the output uninitialized on a miss.
                let scalar = self.load(slot, 0);
                self.bind_pattern(child, scalar, payload)?;
            }
            self.scoped(&arm.body)?;
            if self.live {
                self.cleanup(depth)?;
                self.jump(&done, &[]);
                reaches = true;
            }
        }
        if reaches {
            self.begin(&done);
        }
        Ok(true)
    }

    fn match_arms(&mut self, value: Value, ty: &Ty, arms: &[ast::MatchArm]) -> Result<()> {
        if let Some(table) = self.dense_table(ty, arms)? {
            return self.dispatch(value, ty, arms, table);
        }
        let cases = arms.iter().map(|arm| Case {
            pattern: &arm.pattern,
            guard: arm.guard.as_ref(),
            body: &arm.body,
        });
        self.sequential(value, ty, cases, false)
    }

    pub(super) fn handle(&mut self, value: Value, ty: &Ty, arms: &[ast::Handler]) -> Result<()> {
        let cases = arms.iter().map(|arm| Case {
            pattern: &arm.pattern,
            guard: None,
            body: &arm.body,
        });
        self.sequential(value, ty, cases, true)
    }
}
