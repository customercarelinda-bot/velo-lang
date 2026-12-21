use super::*;
use Bin::*;

fn replay(code: &[Inst], b: &mut Builder, map: &mut HashMap<Value, Value>) {
    for i in code {
        let mut op = i.op.clone();
        op.rename(map);
        map.insert(i.id, b.inst(op));
    }
}

impl Expr {
    fn emit(
        &self,
        b: &mut Builder,
        k: SimdKind,
        ptrs: &BTreeMap<Access, Value>,
        splats: &BTreeMap<Value, Value>,
        dst: Option<Value>,
    ) -> Value {
        match self {
            Self::Broadcast(v) => splats[v],
            Self::Input(a) => {
                if k == SimdKind::F64x4 {
                    return ptrs[a];
                }
                let slot = b.inst(Op::Stack {
                    size: 32,
                    align: 16,
                });
                b.inst(Op::Simd(k, SimdOp::Load, vec![slot, ptrs[a]]));
                slot
            }
            Self::Binary(op, l, r) => {
                let x = l.emit(b, k, ptrs, splats, None);
                let y = r.emit(b, k, ptrs, splats, None);
                let slot = dst.unwrap_or_else(|| {
                    b.inst(Op::Stack {
                        size: 32,
                        align: 16,
                    })
                });
                b.inst(Op::Simd(k, *op, vec![slot, x, y]));
                slot
            }
        }
    }
}

impl Plan {
    pub(super) fn emit(self, f: &mut Function) {
        let mut b = Builder {
            next: f.next_value,
            code: vec![],
        };
        let mut map = HashMap::new();
        replay(&self.before, &mut b, &mut map);
        let limit = map.get(&self.limit).copied().unwrap_or(self.limit);
        let width = b.constant(self.kind.lanes() as i64);
        // 先分支再求地址。极端 n 可能使 n * 8 溢出，标量版却会先在下标处报错。
        let max_len = b.constant(self.raw_max);
        let representable = b.bin(Le, limit, max_len);
        let first_pack = b.bin(Add, self.initial[self.index], width);
        let nonempty = b.bin(Ge, limit, first_pack);
        let mut enough = b.bin(And, nonempty, representable);
        for &factor in &self.products {
            let max = b.constant(i64::from(i32::MAX));
            let safe = b.bin(Ule, factor, max);
            enough = b.bin(And, enough, safe);
        }
        f.blocks[self.pre].insts.append(&mut b.code);
        let setup = f.blocks.len();
        let head = setup + 2;
        let addr = head + 1;
        let chunk = addr + 1;
        let tail = self.header;
        let init = self.initial.clone();
        f.blocks[self.pre].term = Term::Branch(enough, setup, vec![], tail, init.clone());

        // 到达此处至少有一整组。仅比较 offset <= len - n，避免非法下标在守卫里溢出。
        replay(&self.setup, &mut b, &mut map);
        let val = |id| map.get(&id).copied().unwrap_or(id);
        let zero = b.constant(0);
        let stride = b.constant(8);
        let mut ok = b.constant(1);
        let mut bases = BTreeMap::new();
        let mut handles = BTreeMap::new();
        for &a in &self.streams {
            let base = val(a.base);
            if a.vector {
                let (ptr, len) = *handles.entry(base).or_insert_with(|| {
                    let len = b.inst(Op::Runtime("velo_words_len".into(), vec![base], Ret::I64));
                    let ptr = b.inst(Op::Runtime("velo_words_data".into(), vec![base], Ret::I64));
                    (ptr, len)
                });
                let nz = b.bin(Ne, ptr, zero);
                ok = b.bin(And, ok, nz);
                let room = b.bin(Sub, len, limit);
                let offset = a.offset.map(val).unwrap_or(zero);
                let nonnegative = b.bin(Ge, offset, zero);
                let fits = b.bin(Le, offset, room);
                ok = b.bin(And, ok, nonnegative);
                ok = b.bin(And, ok, fits);
                bases.insert(a, ptr);
            } else {
                bases.insert(a, base);
            }
        }
        // Compute row pointers once, only after proving their offsets are in
        // range. In particular, do not speculate offset*8 on the failure edge.
        f.blocks.push(b.block(
            vec![],
            Term::Branch(ok, setup + 1, vec![], tail, init.clone()),
        ));
        ok = b.constant(1);
        for (a, base) in &mut bases {
            if let Some(d) = a.offset {
                let bytes = b.bin(Mul, val(d), stride);
                *base = b.bin(Add, *base, bytes);
            }
        }
        let mut splats = BTreeMap::new();
        for &v in &self.splats {
            let slot = b.inst(Op::Stack {
                size: 32,
                align: 16,
            });
            b.inst(Op::Simd(self.kind, SimdOp::Splat, vec![slot, val(v)]));
            splats.insert(v, slot);
        }
        // 同址逐项更新安全；部分重叠有跨迭代依赖，保留原路径。
        if let Kernel::Map { out, .. } | Kernel::Fold { out: Some(out), .. } = &self.kernel {
            let dst = bases[out];
            let size = b.bin(Mul, limit, stride);
            let end = b.bin(Add, dst, size);
            for &ptr in bases.values().filter(|&&p| p != dst) {
                let other = b.bin(Add, ptr, size);
                let left = b.bin(Ule, end, ptr);
                let right = b.bin(Ule, other, dst);
                let separate = b.bin(Or, left, right);
                let same = b.bin(Eq, dst, ptr);
                let compatible = b.bin(Or, separate, same);
                ok = b.bin(And, ok, compatible);
            }
        }
        let last = b.bin(Sub, limit, width);
        let mut packed_init = init.clone();
        // Turn x[i-1] into an SSA carry. The original scalar loop still
        // reads the preceding element if it handles a suffix or fallback.
        // The length and null guards above dominate this seed load.
        if let Kernel::Fold {
            acc: None,
            out: Some(out),
            ..
        } = &self.kernel
        {
            packed_init.push(b.inst(Op::Load(bases[out], 0, Width::I64)));
        }
        let state: Vec<_> = packed_init.iter().map(|_| b.fresh()).collect();
        f.blocks.push(b.block(
            vec![],
            Term::Branch(ok, head, packed_init, tail, init.clone()),
        ));
        let i = state[self.index];
        let more = b.bin(Le, i, last);
        f.blocks.push(b.block(
            state.clone(),
            Term::Branch(more, addr, vec![], tail, state[..init.len()].to_vec()),
        ));

        let mut ptrs = BTreeMap::new();
        let mut valid = None;
        let bytes = b.bin(Mul, i, stride);
        for (a, base) in bases {
            let ptr = b.bin(Add, base, bytes);
            ptrs.insert(a, ptr);
            if self.kind == SimdKind::I32x8 && self.reads(a) {
                let small = b.inst(Op::Simd(self.kind, SimdOp::FitsI16, vec![ptr]));
                valid = Some(if let Some(test) = valid {
                    b.bin(And, test, small)
                } else {
                    small
                });
            }
        }
        let mut next = state.clone();
        if let Some(test) = valid {
            f.blocks.push(b.block(
                vec![],
                Term::Branch(test, chunk, vec![], tail, state.clone()),
            ));
        }
        match self.kernel {
            Kernel::Fold { acc, src, out } => {
                let acc = acc.unwrap_or(init.len());
                let mut args = vec![state[acc], ptrs[&src]];
                let op = if let Some(dst) = out {
                    args.push(ptrs[&dst]);
                    SimdOp::Scan
                } else {
                    SimdOp::Accumulate
                };
                next[acc] = b.inst(Op::Simd(self.kind, op, args));
            }
            Kernel::Dot { acc, a, b: rhs } => {
                next[acc] = b.inst(Op::Simd(
                    self.kind,
                    SimdOp::Dot,
                    vec![state[acc], ptrs[&a], ptrs[&rhs]],
                ));
            }
            Kernel::Map { out, expr } => {
                let dst = ptrs[&out];
                let result = expr.emit(
                    &mut b,
                    self.kind,
                    &ptrs,
                    &splats,
                    (self.kind == SimdKind::F64x4).then_some(dst),
                );
                if self.kind != SimdKind::F64x4 {
                    b.inst(Op::Simd(self.kind, SimdOp::Store, vec![dst, result]));
                }
            }
        }
        next[self.index] = b.bin(Add, i, width);
        f.blocks.push(b.block(vec![], Term::Jump(head, next)));
        f.next_value = b.next;
    }

    fn reads(&self, stream: Access) -> bool {
        fn contains(e: &Expr, a: Access) -> bool {
            match e {
                Expr::Input(x) => *x == a,
                Expr::Broadcast(_) => false,
                Expr::Binary(_, l, r) => contains(l, a) || contains(r, a),
            }
        }
        match &self.kernel {
            Kernel::Map { expr, .. } => contains(expr, stream),
            Kernel::Dot { .. } | Kernel::Fold { .. } => true,
        }
    }
}
