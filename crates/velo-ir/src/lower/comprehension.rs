//! 范围直接对应 SSA 循环归纳变量。推导式只分配一个结果容器，筛选失败不求值键和值。
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Interval {
    first: Value,
    end: Value,
    inclusive: bool,
}

/// 跨迭代保留三个机器字的栈槽。不构造键值对数组或迭代器对象。
struct MapInput {
    dict: Value,
    ty: Ty,
    cursor: Value,
    key: Value,
    value: Value,
}

enum Input {
    Range,
    Sequence(Value, Ty, Ty),
    Map(MapInput),
}

impl Builder<'_, '_> {
    pub(super) fn range_bounds(&mut self, mut e: &Expr) -> Result<Option<Interval>> {
        while let E::Group(g) = &e.kind {
            e = g;
        }
        let E::Range {
            start,
            end,
            inclusive,
        } = &e.kind
        else {
            return Ok(None);
        };
        Ok(Some(Interval {
            first: self.eval(start)?,
            end: self.eval(end)?,
            inclusive: *inclusive,
        }))
    }

    fn interval_len(&mut self, range: Interval) -> Value {
        // 必须先判断空区间。直接求差再取 max(0, n) 可能在降序边界溢出。
        let len = self.join(1);
        let filled = self.fork();
        let empty = self.fork();
        let test = self.binary(Bin::Le, range.first, range.end);
        self.branch(test, &filled, &empty);
        self.begin(&empty);
        let zero = self.num(0);
        self.jump(&len, &[zero]);
        self.begin(&filled);
        let mut n = self.binary(Bin::Sub, range.end, range.first);
        if range.inclusive {
            let one = self.num(1);
            n = self.binary(Bin::Add, n, one);
        }
        self.jump(&len, &[n]);
        self.begin(&len);
        len.extra[0]
    }

    pub(super) fn counted(
        &mut self,
        n: usize,
        body: impl FnOnce(&mut Self, Value) -> Result<()>,
    ) -> Result<()> {
        let end = self.num(n as i64);
        self.indices(end, body)
    }

    pub(super) fn indices(
        &mut self,
        end: Value,
        body: impl FnOnce(&mut Self, Value) -> Result<()>,
    ) -> Result<()> {
        let range = Interval {
            first: self.num(0),
            end,
            inclusive: false,
        };
        self.interval_loop(range, None, body)
    }

    fn interval_loop(
        &mut self,
        range: Interval,
        site: Option<usize>,
        body: impl FnOnce(&mut Self, Value) -> Result<()>,
    ) -> Result<()> {
        let head = self.join(1);
        let done = self.join(0);
        self.jump(&head, &[range.first]);
        self.begin(&head);
        if let Some(site) = site {
            self.debug_point(site);
        }
        let i = head.extra[0];
        let cmp = if range.inclusive { Bin::Le } else { Bin::Lt };
        let test = self.binary(cmp, i, range.end);
        self.continue_if(test, &done);
        let next = self.join(0);
        self.loops.push(Loop {
            next: next.clone(),
            end: done.clone(),
        });
        self.env.push(Scope::default());
        body(self, i)?;
        if self.live {
            self.cleanup(next.depth)?;
            self.jump(&next, &[]);
        }
        self.loops.pop();
        self.begin(&next);
        // 闭区间末项可以是 i64::MAX，此时 continue 也应正常退出。
        if range.inclusive {
            let more = self.binary(Bin::Ne, i, range.end);
            self.continue_if(more, &done);
        }
        let one = self.num(1);
        let inc = self.binary(Bin::Add, i, one);
        self.jump(&head, &[inc]);
        self.begin(&done);
        Ok(())
    }

    fn continue_if(&mut self, test: Value, otherwise: &Join) {
        let yes = self.fork();
        let no = self.fork();
        self.branch(test, &yes, &no);
        self.begin(&no);
        self.jump(otherwise, &[]);
        self.begin(&yes);
    }

    /// Both next() and loops must distinguish a failed read from exhaustion.
    pub(super) fn cursor_next(&mut self, cursor: Value, slot: Value) -> Value {
        let status = self.rt("velo_iter_next", vec![cursor, slot], Ret::I32);
        let limit = self.num(2);
        let valid = self.binary(Bin::Ult, status, limit);
        self.guard(valid, "iterator advance failed");
        status
    }

    /// The caller owns the cursor. Read one borrowed word directly into a
    /// reusable slot, without constructing an Option for each loop iteration.
    pub(super) fn cursor_loop(
        &mut self,
        cursor: Value,
        elem: &Ty,
        pattern: &Pattern,
        site: Option<usize>,
        body: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let slot = self.slot();
        let head = self.join(0);
        let done = self.join(0);
        self.jump(&head, &[]);
        self.begin(&head);
        if let Some(site) = site {
            self.debug_point(site);
        }
        let status = self.cursor_next(cursor, slot);
        let zero = self.num(0);
        let present = self.binary(Bin::Eq, status, zero);
        self.continue_if(present, &done);
        self.loops.push(Loop {
            next: head.clone(),
            end: done.clone(),
        });
        self.env.push(Scope::default());
        let item = self.load(slot, 0);
        self.bind_pattern(pattern, item, elem)?;
        body(self)?;
        if self.live {
            self.cleanup(head.depth)?;
            self.jump(&head, &[]);
        }
        self.loops.pop();
        self.begin(&done);
        Ok(())
    }

    pub(super) fn range_for(
        &mut self,
        range: Interval,
        p: &Pattern,
        body: &Block,
        site: usize,
    ) -> Result<()> {
        self.interval_loop(range, Some(site), |b, i| {
            b.bind_pattern(p, i, &Ty::Int)?;
            b.statements(body)
        })
    }

    fn map_input(&mut self, dict: Value, ty: Ty) -> MapInput {
        let cursor = self.slot();
        let zero = self.num(0);
        self.store(cursor, 0, zero);
        MapInput {
            dict,
            ty,
            cursor,
            key: self.slot(),
            value: self.slot(),
        }
    }

    fn bind_entry(&mut self, source: MapInput, pattern: &Pattern) -> Result<()> {
        let MapInput {
            dict,
            ty,
            cursor,
            key,
            value,
        } = source;
        let Some([k, v]) = args(&ty, "Map") else {
            return Err(error(&pattern.span, "map iteration type"));
        };
        let status = self.rt("velo_dict_next", vec![dict, cursor, key, value], Ret::I32);
        let zero = self.num(0);
        let ok = self.binary(Bin::Eq, status, zero);
        self.guard(ok, "cannot read map entry during iteration");
        let key = self.load(key, 0);
        let value = self.load(value, 0);
        match &pattern.kind {
            P::Constructor { fields, .. } if fields.len() == 2 => {
                self.bind_pattern(&fields[0], key, k)?;
                self.bind_pattern(&fields[1], value, v)?;
            }
            P::Binding(name) => {
                let pair = Ty::tuple(vec![k.clone(), v.clone()]);
                let entry = self.construct(&pair, &[key, value])?;
                self.bind(name.span.start, entry, pair, false);
            }
            P::Wildcard => {}
            _ => return Err(error(&pattern.span, "map entry pattern")),
        }
        // The runtime materializes each text key as an independent owner.
        // Destructured @noarc bindings borrow it for this iteration, whereas
        // a materialized tuple has already taken ownership of its key.
        if self.noarc() && self.managed(k) && !matches!(pattern.kind, P::Binding(_)) {
            self.bind(usize::MAX, key, k.clone(), false);
        } else {
            self.release(key, k);
        }
        Ok(())
    }

    pub(super) fn map_for(
        &mut self,
        iterable: &Expr,
        p: &Pattern,
        body: &Block,
        site: usize,
    ) -> Result<()> {
        let depth = self.env.len();
        self.env.push(Scope::default());
        let ty = self.type_of(iterable)?;
        let dict = self.owned_expr(iterable)?;
        self.bind_holder(dict, ty.clone(), iterable);
        let range = Interval {
            first: self.num(0),
            end: self.collection_len(dict, &ty)?,
            inclusive: false,
        };
        let source = self.map_input(dict, ty);
        self.interval_loop(range, Some(site), |b, _| {
            b.bind_entry(source, p)?;
            b.statements(body)
        })?;
        self.cleanup(depth)
    }

    fn collection_with_capacity(&mut self, t: &Ty, n: Value, span: &Span) -> Result<Value> {
        let out = if let Some([elem]) = args(t, "Vec") {
            if self.soa(elem) {
                self.soa_new(elem, n)?
            } else {
                let refs = self.num(managed(elem) as i64);
                self.rt("velo_words_with_capacity", vec![refs, n], Ret::I64)
            }
        } else if let Some([key, value]) = args(t, "Map") {
            if managed(key) && *key != Ty::String {
                return Err(error(span, "map key type"));
            }
            let text = self.num((*key == Ty::String) as i64);
            let refs = self.num(managed(value) as i64);
            self.rt("velo_dict_with_capacity", vec![text, refs, n], Ret::I64)
        } else {
            return Err(error(span, "collection type"));
        };
        self.guard(out, "cannot reserve collection capacity");
        // 元素里的 ? 可能提前退出整个函数，半成品也必须参与清理。
        self.temps.push(out);
        Ok(out)
    }

    fn append_item(&mut self, out: Value, key: Option<&Expr>, value: &Expr) -> Result<()> {
        let mark = self.temps.len();
        if let Some(key) = key {
            let k = self.eval(key)?;
            let v = self.owned_expr(value)?;
            self.rt("velo_dict_insert", vec![out, k, v], Ret::I32);
        } else if self.soa(&self.type_of(value)?) {
            let elem = self.type_of(value)?;
            let v = self.eval(value)?;
            self.soa_push(out, v, &elem)?;
        } else {
            let v = self.owned_expr(value)?;
            self.rt("velo_words_push", vec![out, v], Ret::I32);
        }
        self.clear(mark);
        Ok(())
    }

    pub(super) fn collection_literal<'a>(
        &mut self,
        items: impl ExactSizeIterator<Item = (Option<&'a Expr>, &'a Expr)>,
        t: &Ty,
        span: &Span,
    ) -> Result<Value> {
        let n = self.num(items.len() as i64);
        let out = self.collection_with_capacity(t, n, span)?;
        for (key, value) in items {
            self.append_item(out, key, value)?;
        }
        Ok(self.consume(out, t))
    }

    pub(super) fn repeated_vector(&mut self, item: &Expr, count: &Expr, t: &Ty) -> Result<Value> {
        let value = self.eval(item)?;
        let n = self.eval(count)?;
        let elem = self.type_of(item)?;
        if !managed(&elem) {
            let out = self.rt("velo_words_filled", vec![value, n], Ret::I64);
            self.guard(out, "cannot allocate filled vector");
            return Ok(out);
        }
        let range = Interval {
            first: self.num(0),
            end: n,
            inclusive: false,
        };
        let capacity = self.interval_len(range);
        let out = self.collection_with_capacity(t, capacity, &item.span)?;
        self.interval_loop(range, None, |b, _| {
            if b.soa(&elem) {
                return b.soa_push(out, value, &elem);
            }
            let x = b.duplicate(value, &elem)?;
            b.rt("velo_words_push", vec![out, x], Ret::I32);
            Ok(())
        })?;
        Ok(self.consume(out, t))
    }

    pub(super) fn comprehension(&mut self, e: &Expr, t: &Ty) -> Result<Value> {
        let E::Comprehension {
            key,
            value,
            pattern,
            iterable,
            filter,
        } = &e.kind
        else {
            unreachable!()
        };
        let append = |b: &mut Self, out| {
            if let Some(test) = filter {
                let cond = b.eval(test)?;
                let merge = b.join(0);
                b.continue_if(cond, &merge);
                b.append_item(out, key.as_deref(), value)?;
                b.jump(&merge, &[]);
                b.begin(&merge);
            } else {
                b.append_item(out, key.as_deref(), value)?;
            }
            Ok(())
        };
        let (range, source, capacity) = if let Some(range) = self.range_bounds(iterable)? {
            (range, Input::Range, self.interval_len(range))
        } else {
            let ty = self.type_of(iterable)?;
            let seq = self.eval(iterable)?;
            if let Some([elem]) = args(&ty, "Iterator") {
                let kind = self.num(expr::display_kind(elem).unwrap_or(6));
                let n = self.rt("velo_std_iter_remaining", vec![seq, kind], Ret::I64);
                let out = self.collection_with_capacity(t, n, &e.span)?;
                self.cursor_loop(seq, elem, pattern, None, |b| append(b, out))?;
                return Ok(self.consume(out, t));
            }
            let n = self.collection_len(seq, &ty)?;
            let source = if args(&ty, "Map").is_some() {
                Input::Map(self.map_input(seq, ty))
            } else {
                let elem = args(&ty, "Vec")
                    .or_else(|| args(&ty, "Slice"))
                    .or_else(|| args(&ty, "Array"))
                    .and_then(|ts| ts.first())
                    .cloned()
                    .ok_or_else(|| error(&iterable.span, "iterator type"))?;
                Input::Sequence(seq, ty, elem)
            };
            (
                Interval {
                    first: self.num(0),
                    end: n,
                    inclusive: false,
                },
                source,
                n,
            )
        };
        let out = self.collection_with_capacity(t, capacity, &e.span)?;
        self.interval_loop(range, None, |b, i| {
            match source {
                Input::Range => b.bind_pattern(pattern, i, &Ty::Int)?,
                Input::Map(map) => b.bind_entry(map, pattern)?,
                Input::Sequence(seq, ty, elem) => {
                    let item = b.index(seq, i, &ty, &elem)?;
                    b.bind_pattern(pattern, item, &elem)?;
                    b.release(item, &elem);
                }
            }
            append(b, out)
        })?;
        Ok(self.consume(out, t))
    }
}
