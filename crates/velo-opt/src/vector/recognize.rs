use super::*;

struct Scan<'a> {
    ops: &'a HashMap<Value, &'a Op>,
    local: HashSet<Value>,
    used: HashSet<Value>,
    iv: Value,
    streams: BTreeSet<Access>,
    products: BTreeSet<Value>,
    splats: BTreeSet<Value>,
    setup: Vec<Inst>,
}

impl Scan<'_> {
    fn constant(&self, v: Value) -> Option<i64> {
        if let Op::Const(n) = **self.ops.get(&v)? {
            Some(n)
        } else {
            None
        }
    }

    // 循环外的量可直接用。仅允许把局部常量或外部引用参数的解引用移到守卫内。
    fn invariant(&mut self, v: Value, address: bool) -> Option<Value> {
        if self.local.contains(&v) && self.used.insert(v) {
            let op = *self.ops.get(&v)?;
            match op {
                Op::Const(_) if !address => {}
                Op::Load(p, 0, Width::I64) if address && !self.local.contains(p) => {}
                _ => return None,
            }
            self.setup.push(Inst {
                id: v,
                op: op.clone(),
            });
        } else if self.local.contains(&v) && !self.setup.iter().any(|i| i.id == v) {
            return None;
        }
        Some(v)
    }

    fn vector(&mut self, base: Value, index: Value) -> Option<Access> {
        let offset = if self.iv == index {
            None
        } else {
            let Op::Binary(Bin::Add, x, y) = **self.ops.get(&index)? else {
                return None;
            };
            let offset = if x == self.iv {
                y
            } else if y == self.iv {
                x
            } else {
                return None;
            };
            self.used.insert(index);
            // Common i-k-j matrix form: b[k*n + j]. A versioning guard
            // proves nonnegative i32 factors before replaying k*n. A failed
            // guard keeps all original trap sites in their original order.
            if let (true, Some(&&Op::Binary(Bin::Mul, l, r))) =
                (self.local.contains(&offset), self.ops.get(&offset))
            {
                for arg in [l, r] {
                    if let Some(c) = self.constant(arg) {
                        if !(0..=i64::from(i32::MAX)).contains(&c) {
                            return None;
                        }
                        self.invariant(arg, false)?;
                    } else if self.local.contains(&arg) {
                        return None;
                    } else {
                        self.products.insert(arg);
                    }
                }
                if self.used.insert(offset) {
                    self.setup.push(Inst {
                        id: offset,
                        op: Op::Binary(Bin::Mul, l, r),
                    });
                }
                Some(offset)
            } else {
                Some(self.invariant(offset, false)?)
            }
        };
        let access = Access {
            base: self.invariant(base, true)?,
            offset,
            vector: true,
        };
        self.streams.insert(access);
        Some(access)
    }

    fn array(&mut self, addr: Value) -> Option<Access> {
        let Op::Binary(Bin::Add, x, y) = **self.ops.get(&addr)? else {
            return None;
        };
        for (base, delta) in [(x, y), (y, x)] {
            let Some(&&Op::Binary(Bin::Mul, a, b)) = self.ops.get(&delta) else {
                continue;
            };
            if a == self.iv && self.constant(b) == Some(8)
                || b == self.iv && self.constant(a) == Some(8)
            {
                self.used.extend([addr, delta]);
                // A direct scalar @soa projection computes data(column) + i*8.
                // Replay the immutable column-table load inside vector setup,
                // then reuse the normal dynamic length and alias guards.
                if let Some(Op::Runtime(name, xs, Ret::I64)) = self.ops.get(&base) {
                    if name == "velo_words_data" && xs.len() == 1 {
                        let column = xs[0];
                        self.used.insert(base);
                        if self.local.contains(&column) && !self.used.contains(&column) {
                            let op = *self.ops.get(&column)?;
                            let Op::Load(owner, offset, Width::I64) = *op else {
                                return None;
                            };
                            if offset < 16 || offset % 8 != 0 {
                                return None;
                            }
                            self.invariant(owner, true)?;
                            self.setup.push(Inst {
                                id: column,
                                op: op.clone(),
                            });
                            self.used.insert(column);
                        }
                        return self.vector(column, self.iv);
                    }
                }
                let access = Access {
                    base: self.invariant(base, true)?,
                    offset: None,
                    vector: false,
                };
                self.streams.insert(access);
                return Some(access);
            }
        }
        None
    }

    fn input(&mut self, v: Value) -> Option<Access> {
        if !self.local.contains(&v) {
            return None;
        }
        self.used.insert(v);
        match *self.ops.get(&v)? {
            Op::Load(addr, 0, Width::I64) => self.array(*addr),
            Op::Runtime(n, args, Ret::I64) if n == "velo_words_get" && args.len() == 2 => {
                self.vector(args[0], args[1])
            }
            _ => None,
        }
    }

    fn output(&mut self, store: &Inst) -> Option<(Access, Value)> {
        self.used.insert(store.id);
        match &store.op {
            Op::Store(p, 0, v, Width::I64) => Some((self.array(*p)?, *v)),
            Op::Runtime(n, args, Ret::I32) if n == "velo_words_set" && args.len() == 3 => {
                Some((self.vector(args[0], args[1])?, args[2]))
            }
            _ => None,
        }
    }

    fn same_base(&self, x: Value, y: Value) -> bool {
        x == y
            || matches!((self.ops.get(&x), self.ops.get(&y)),
            (Some(Op::Load(a,0,Width::I64)),Some(Op::Load(b,0,Width::I64))) if a == b)
    }

    // Int 仍为检查型 i64。输入通过 i16 守卫后，在编译期证明整个表达式
    // 的每个中间结果都落在 i32 内，否则不采用窄化版本。
    fn expr(&mut self, v: Value, kind: SimdKind, depth: usize) -> Option<(Expr, i64)> {
        if depth > 3 {
            return None;
        }
        if kind == SimdKind::F64x4 && (!self.local.contains(&v) || self.constant(v).is_some()) {
            self.invariant(v, false)?;
            self.splats.insert(v);
            return Some((Expr::Broadcast(v), 0));
        }
        if !self.local.contains(&v) {
            return None;
        }
        let Op::Binary(bin, x, y) = **self.ops.get(&v)? else {
            return Some((Expr::Input(self.input(v)?), 32768));
        };
        self.used.insert(v);
        let op = match (kind, bin) {
            (SimdKind::F64x4, Bin::FAdd) | (SimdKind::I32x8, Bin::Add) => SimdOp::Add,
            (SimdKind::F64x4, Bin::FSub) | (SimdKind::I32x8, Bin::Sub) => SimdOp::Sub,
            (SimdKind::F64x4, Bin::FMul) | (SimdKind::I32x8, Bin::Mul) => SimdOp::Mul,
            (SimdKind::F64x4, Bin::FDiv) => SimdOp::Div,
            _ => return None,
        };
        let (left, l) = self.expr(x, kind, depth + 1)?;
        let (right, r) = self.expr(y, kind, depth + 1)?;
        let bound = if kind == SimdKind::I32x8 {
            let max = if op == SimdOp::Mul { l * r } else { l + r };
            if max > i32::MAX as i64 {
                return None;
            }
            max
        } else {
            0
        };
        Some((Expr::Binary(op, Box::new(left), Box::new(right)), bound))
    }
}

fn failure(b: &BasicBlock, ops: &HashMap<Value, &Op>) -> bool {
    let Some((last, prefix)) = b.insts.split_last() else {
        return false;
    };
    let Op::Runtime(n, args, Ret::Void) = &last.op else {
        return false;
    };
    n == "velo_panic"
        && matches!(b.term, Term::Unreachable)
        && prefix
            .iter()
            .all(|i| matches!(i.op, Op::Const(_) | Op::Data(_)))
        && args.len() == 2
        && [INDEX_BOUNDS_MESSAGE, SOA_BOUNDS_MESSAGE].iter().any(|message| {
            matches!(ops.get(&args[0]), Some(Op::Data(data)) if data == message.as_bytes())
                && matches!(ops.get(&args[1]), Some(Op::Const(size)) if *size == message.len() as i64)
        })
}

impl Plan {
    pub(super) fn recognize(
        f: &Function,
        lp: &NaturalLoop,
        ops: &HashMap<Value, &Op>,
    ) -> Option<Self> {
        let pre = lp.preheader?;
        let head = &f.blocks[lp.header];
        if lp.latches.len() != 1 || head.cold || head.params.len() > 2 {
            return None;
        }
        let Term::Jump(_, initial) = &f.blocks[pre].term else {
            return None;
        };
        let Term::Branch(test, mut b, ref yes, exit, _) = head.term else {
            return None;
        };
        if !yes.is_empty() || lp.blocks.contains(&exit) {
            return None;
        }
        let Op::Binary(Bin::Lt, iv, limit) = **ops.get(&test)? else {
            return None;
        };
        let index = head.params.iter().position(|v| *v == iv)?;
        let mut local: HashSet<_> = head.params.iter().copied().collect();
        let mut insts = Vec::new();
        let mut guards = Vec::new();
        let mut blocks = HashSet::from([lp.header]);
        let mut back = None;
        while lp.blocks.contains(&b) && blocks.insert(b) {
            let bb = &f.blocks[b];
            if !bb.params.is_empty() {
                return None;
            }
            insts.extend(&bb.insts);
            match &bb.term {
                Term::Jump(h, next) if *h == lp.header => {
                    back = Some(next);
                    break;
                }
                Term::Jump(to, args) if args.is_empty() => b = *to,
                Term::Branch(cond, to, a, fail, c)
                    if a.is_empty()
                        && c.is_empty()
                        && !lp.blocks.contains(fail)
                        && failure(&f.blocks[*fail], ops) =>
                {
                    guards.push(*cond);
                    b = *to;
                }
                _ => return None,
            }
        }
        if blocks != lp.blocks.iter().copied().collect() || insts.len() + head.insts.len() > 96 {
            return None;
        }
        let back = back?;
        local.extend(insts.iter().copied().chain(&head.insts).map(|i| i.id));
        let mut s = Scan {
            ops,
            local,
            iv,
            used: HashSet::new(),
            streams: BTreeSet::new(),
            products: BTreeSet::new(),
            splats: BTreeSet::new(),
            setup: vec![],
        };
        let start = s.constant(initial[index])?;
        if !matches!(start, 0 | 1) {
            return None;
        }
        let step = back[index];
        let Op::Binary(Bin::Add, x, y) = **ops.get(&step)? else {
            return None;
        };
        if !(x == iv && s.constant(y) == Some(1) || y == iv && s.constant(x) == Some(1)) {
            return None;
        }
        s.used.insert(step);
        // 零次循环也会先执行头部。只可复制稳定的长度读取或常量。
        let mut before = vec![];
        let mut holds = BTreeMap::<Value, usize>::new();
        for i in &head.insts {
            if i.id == test {
                continue;
            }
            match &i.op {
                Op::Const(_) => before.push(i.clone()),
                Op::Runtime(n, args, Ret::I64)
                    if n == "velo_words_len" && args.len() == 1 && !s.local.contains(&args[0]) =>
                {
                    before.push(i.clone())
                }
                Op::Retain(p) if !s.local.contains(p) => *holds.entry(*p).or_default() += 1,
                Op::Release(p) => {
                    let k = holds.get_mut(p)?;
                    *k = k.checked_sub(1)?;
                }
                _ => return None,
            }
        }
        if holds.values().any(|n| *n != 0)
            || s.local.contains(&limit) && !before.iter().any(|i| i.id == limit)
        {
            return None;
        }
        let store = insts.iter().copied().find(|i| {
            matches!(i.op, Op::Store(..))
                || matches!(&i.op, Op::Runtime(n,..) if n=="velo_words_set")
        });
        let mut previous = None;
        let (kind, kernel) = if head.params.len() == 2 {
            let acc = 1 - index;
            let Op::Binary(op @ (Bin::FAdd | Bin::Add), a, prod) = **ops.get(&back[acc])? else {
                return None;
            };
            if a != head.params[acc] {
                return None;
            }
            s.used.insert(back[acc]);
            if let Op::Binary(Bin::FMul, l, r) = **ops.get(&prod)? {
                if op != Bin::FAdd || store.is_some() {
                    return None;
                }
                s.used.insert(prod);
                (
                    SimdKind::F64x4,
                    Kernel::Dot {
                        acc,
                        a: s.input(l)?,
                        b: s.input(r)?,
                    },
                )
            } else {
                let src = s.input(prod)?;
                let out = if let Some(store) = store {
                    let (dst, value) = s.output(store)?;
                    if value != back[acc] {
                        return None;
                    }
                    Some(dst)
                } else {
                    None
                };
                let kind = if op == Bin::FAdd {
                    SimdKind::F64x4
                } else {
                    SimdKind::I64x4
                };
                (
                    kind,
                    Kernel::Fold {
                        acc: Some(acc),
                        src,
                        out,
                    },
                )
            }
        } else if start == 1 {
            let (out, value) = s.output(store?)?;
            let Op::Binary(op @ (Bin::Add | Bin::FAdd), prev, cur) = **ops.get(&value)? else {
                return None;
            };
            let src = s.input(cur)?;
            let Op::Runtime(n, args, Ret::I64) = *ops.get(&prev)? else {
                return None;
            };
            if !out.vector
                || !src.vector
                || src.offset.is_some()
                || out.offset.is_some()
                || n != "velo_words_get"
                || args.len() != 2
                || !s.local.contains(&prev)
                || !s.same_base(args[0], out.base)
                || !matches!(ops.get(&args[1]), Some(Op::Binary(Bin::Sub,x,y)) if *x == iv && s.constant(*y)==Some(1))
            {
                return None;
            }
            s.invariant(args[0], true)?;
            s.used.extend([value, prev, args[1]]);
            previous = Some((args[0], args[1]));
            let kind = if op == Bin::FAdd {
                SimdKind::F64x4
            } else {
                SimdKind::I64x4
            };
            (
                kind,
                Kernel::Fold {
                    acc: None,
                    src,
                    out: Some(out),
                },
            )
        } else {
            let (out, value) = s.output(store?)?;
            let kind = match ops.get(&value)? {
                Op::Binary(Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv, ..) => SimdKind::F64x4,
                Op::Binary(Bin::Add | Bin::Sub | Bin::Mul, ..) => SimdKind::I32x8,
                _ => return None,
            };
            let (expr, _) = s.expr(value, kind, 0)?;
            if s.streams
                .iter()
                .any(|a| a.offset != out.offset && s.same_base(a.base, out.base))
            {
                return None;
            }
            (kind, Kernel::Map { out, expr })
        };
        if s.constant(limit)
            .is_some_and(|n| n < kind.lanes() as i64 + start)
        {
            return None;
        }
        let mut raw_max = i32::MAX as i64 / 8;
        for cond in guards {
            let Op::Binary(Bin::Ult, idx, bound) = **ops.get(&cond)? else {
                return None;
            };
            if let Some(n) = s.constant(bound) {
                if idx != iv || n < 0 {
                    return None;
                }
                raw_max = raw_max.min(n);
            } else {
                let Op::Runtime(n, args, Ret::I64) = *ops.get(&bound)? else {
                    return None;
                };
                let matches_stream = |a: &Access| {
                    a.vector
                        && args == &[a.base]
                        && match a.offset {
                            None => idx == iv,
                            Some(d) => matches!(ops.get(&idx), Some(Op::Binary(Bin::Add,x,y))
                            if (*x == iv && *y == d) || (*x == d && *y == iv)),
                        }
                };
                if n != "velo_words_len"
                    || !(s.streams.iter().any(matches_stream)
                        || previous.is_some_and(|(p, sub)| idx == sub && args == &[p]))
                {
                    return None;
                }
                s.used.insert(bound);
            }
            s.used.insert(cond);
        }
        // 不能丢弃未识别的调用、写入、算术陷阱或具有可观察效果的最后一次释放。
        for i in insts {
            if s.used.contains(&i.id) {
                continue;
            }
            match &i.op {
                Op::Const(_) => {}
                Op::Retain(p)
                    if s.streams.iter().any(|a| a.vector && a.base == *p)
                        || previous.is_some_and(|(base, _)| base == *p) =>
                {
                    *holds.entry(*p).or_default() += 1
                }
                Op::Release(p) => {
                    let k = holds.get_mut(p)?;
                    *k = k.checked_sub(1)?;
                }
                _ => return None,
            }
        }
        if holds.values().any(|n| *n != 0) {
            return None;
        }
        Some(Self {
            kind,
            kernel,
            pre,
            header: lp.header,
            initial: initial.clone(),
            index,
            limit,
            before,
            setup: s.setup,
            streams: s.streams,
            products: s.products,
            splats: s.splats,
            raw_max,
        })
    }
}
