//! 只读 SIMD 循环多版本化。先证明整段访问满足长度与对齐要求，再把
//! 借用的 Vec 数据地址留在快路径前置块。失败时原循环按原顺序报告错误。
use crate::analysis::{Cfg, Dominators, LoopInfo, NaturalLoop};
use crate::vector::Builder;
use Bin::*;
use std::collections::{HashMap, HashSet};
use velo_ir::*;

struct Access {
    offset: Value,
    len: Value,
    width: Value,
    last: Value,
}

struct Plan {
    pre: BlockId,
    header: BlockId,
    start: Vec<Value>,
    params: Vec<Value>,
    iv: usize,
    step: i64,
    cmp: Bin,
    upper: Value,
    bounds: Vec<Access>,
    masks: Vec<(Value, Value)>,
    body: Vec<Inst>,
    back: Vec<Value>,
}

type Ops<'a> = HashMap<Value, &'a Op>;

fn const_of(ops: &Ops<'_>, v: Value) -> Option<i64> {
    if let Op::Const(n) = **ops.get(&v)? {
        Some(n)
    } else {
        None
    }
}

impl Plan {
    fn recognize(f: &Function, lp: &NaturalLoop, ops: &Ops<'_>) -> Option<Self> {
        let pre = lp.preheader?;
        let header = lp.header;
        let Term::Jump(_, start) = &f.blocks[pre].term else {
            return None;
        };
        let h = &f.blocks[header];
        let [test] = h.insts.as_slice() else {
            return None;
        };
        let Term::Branch(c, mut at, ref yes, exit, _) = h.term else {
            return None;
        };
        if !yes.is_empty()
            || c != test.id
            || lp.blocks.contains(&exit)
            || lp.latches.len() != 1
            || lp.blocks.len() > 32
        {
            return None;
        }
        let Op::Binary(cmp @ (Lt | Le), index, upper) = test.op else {
            return None;
        };
        let iv = h.params.iter().position(|&v| v == index)?;
        if const_of(ops, start[iv])? != 0 {
            return None;
        }
        let local: HashSet<_> = lp
            .blocks
            .iter()
            .flat_map(|&b| {
                let bb = &f.blocks[b];
                bb.params
                    .iter()
                    .copied()
                    .chain(bb.insts.iter().map(|i| i.id))
            })
            .collect();
        if local.contains(&upper) || local.len() > 160 {
            return None;
        }
        let mut guards = vec![];
        let mut body = vec![];
        let mut holds = vec![];
        let mut reads = HashSet::new();
        let mut buffers = HashSet::new();
        let mut loaded = false;
        let mut back = None;
        for _ in 1..lp.blocks.len() {
            if at == header || !lp.blocks.contains(&at) {
                return None;
            }
            let b = &f.blocks[at];
            if !b.params.is_empty() {
                return None;
            }
            for i in &b.insts {
                match &i.op {
                    Op::Const(_) | Op::Binary(..) => {}
                    Op::Stack { size, align } if *size <= 32 && *align <= 32 => {}
                    Op::Simd(_, op, args) => {
                        if matches!(
                            op,
                            SimdOp::Store
                                | SimdOp::Dot
                                | SimdOp::FitsI16
                                | SimdOp::Scan
                                | SimdOp::Accumulate
                        ) || (*op != SimdOp::ReduceSum
                            && !matches!(ops.get(&args[0]), Some(Op::Stack { .. })))
                        {
                            return None;
                        }
                        loaded |= *op == SimdOp::Load;
                    }
                    // 仅配对消除临时借用。任何可能改变长度、发布地址或调用析构的
                    // 指令都阻止外提。快路径内只有写到局部固定槽的向量操作。
                    Op::Retain(v) if !local.contains(v) => holds.push(*v),
                    Op::Release(v) if holds.pop() == Some(*v) => {}
                    Op::Runtime(n, args, Ret::I64)
                        if args.len() == 1 && !local.contains(&args[0]) =>
                    {
                        match n.as_str() {
                            "velo_words_len" => {
                                reads.insert(args[0]);
                            }
                            "velo_words_data" => {
                                buffers.insert(args[0]);
                            }
                            _ => return None,
                        }
                    }
                    _ => return None,
                }
                body.push(i.clone());
            }
            match &b.term {
                Term::Jump(t, args) if *t == header => {
                    back = Some(args.clone());
                    at = *t;
                }
                Term::Jump(t, args) if args.is_empty() => at = *t,
                Term::Branch(cond, t, pass, fail, _)
                    if pass.is_empty() && matches!(f.blocks[*fail].term, Term::Unreachable) =>
                {
                    guards.push(*cond);
                    at = *t;
                }
                _ => return None,
            }
        }
        if at != header
            || !loaded
            || buffers.is_empty()
            || !buffers.is_subset(&reads)
            || !holds.is_empty()
        {
            return None;
        }
        let back = back?;
        let Op::Binary(Add, x, y) = **ops.get(&back[iv])? else {
            return None;
        };
        let step = const_of(
            ops,
            if x == index {
                y
            } else if y == index {
                x
            } else {
                return None;
            },
        )?;
        if !matches!(step, 4 | 8 | 16) {
            return None;
        }
        let offset = |v: Value| -> Option<Value> {
            if v == index {
                return Some(start[iv]);
            }
            let Op::Binary(Add, a, b) = **ops.get(&v)? else {
                return None;
            };
            let base = if a == index {
                b
            } else if b == index {
                a
            } else {
                return None;
            };
            (!local.contains(&base)).then_some(base)
        };
        let mut bounds = vec![];
        let mut masks = vec![];
        for g in guards {
            match **ops.get(&g)? {
                Op::Binary(And, lo, hi) => {
                    let Op::Binary(Ge, i, z) = **ops.get(&lo)? else {
                        return None;
                    };
                    let Op::Binary(Le, j, last) = **ops.get(&hi)? else {
                        return None;
                    };
                    let Op::Binary(Sub, len, width) = **ops.get(&last)? else {
                        return None;
                    };
                    if i != j
                        || const_of(ops, z)? != 0
                        || !matches!(const_of(ops, width)?, 4 | 8 | 16)
                        || local.contains(&width)
                        || !local.contains(&len)
                        || !matches!(ops.get(&len),Some(Op::Runtime(n,..)) if n=="velo_words_len")
                    {
                        return None;
                    }
                    bounds.push(Access {
                        offset: offset(i)?,
                        len,
                        width,
                        last,
                    });
                }
                Op::Binary(Eq, rem, z) => {
                    let Op::Binary(And, i, mask) = **ops.get(&rem)? else {
                        return None;
                    };
                    if const_of(ops, z)? != 0
                        || local.contains(&mask)
                        || step & const_of(ops, mask)? != 0
                        || const_of(ops, mask)? != step - 1
                    {
                        return None;
                    }
                    masks.push((offset(i)?, mask));
                }
                _ => return None,
            }
        }
        // 原头部的比较结果若也作为数据使用，由新头部重新生成。
        if bounds.is_empty()
            || back.contains(&c)
            || body.iter().any(|i| i.op.operands().any(|v| v == c))
        {
            return None;
        }
        Some(Self {
            pre,
            header,
            start: start.clone(),
            params: h.params.clone(),
            iv,
            step,
            cmp,
            upper,
            bounds,
            masks,
            body,
            back,
        })
    }

    fn emit(self, f: &mut Function) {
        let mut b = Builder {
            next: f.next_value,
            code: vec![],
        };
        let zero = self.start[self.iv];
        let meta = f.blocks.len();
        let head = meta + 3;
        let entered = b.bin(self.cmp, zero, self.upper);
        let pre = &mut f.blocks[self.pre];
        pre.insts.append(&mut b.code);
        pre.term = Term::Branch(entered, meta, vec![], self.header, self.start.clone());
        let mut rename = HashMap::new();
        let mut reads = HashMap::new();
        for i in &self.body {
            if let Op::Runtime(name, args, _) = &i.op {
                if name == "velo_words_len" {
                    let len = *reads.entry(args[0]).or_insert_with(|| b.inst(i.op.clone()));
                    rename.insert(i.id, len);
                }
            }
        }
        // 无符号比较同时排除负偏移，在下一块做 len - offset 才不会溢出。
        let mut ok = b.constant(1);
        for access in &self.bounds {
            if access.offset != zero {
                let valid = b.bin(Ule, access.offset, rename[&access.len]);
                ok = b.bin(And, ok, valid);
            }
        }
        for &(off, mask) in &self.masks {
            if off != zero {
                let low = b.bin(And, off, mask);
                let aligned = b.bin(Eq, low, zero);
                ok = b.bin(And, ok, aligned);
            }
        }
        f.blocks.push(b.block(
            vec![],
            Term::Branch(ok, meta + 1, vec![], self.header, self.start.clone()),
        ));
        // 首轮确定存在。把最大允许下标向下舍入到步幅的整数倍，
        // 不通过 index + lanes 计算终点，避免极端上界的新溢出。
        let end = if self.cmp == Lt {
            let one = b.constant(1);
            b.bin(Sub, self.upper, one)
        } else {
            self.upper
        };
        let neg = b.constant(-self.step);
        let last = b.bin(And, end, neg);
        let mut ok = b.constant(1);
        for a in &self.bounds {
            let limit = b.bin(Sub, rename[&a.len], a.width);
            rename.insert(a.last, limit);
            let available = if a.offset == zero {
                limit
            } else {
                b.bin(Sub, limit, a.offset)
            };
            let in_range = b.bin(Le, last, available);
            ok = b.bin(And, ok, in_range);
        }
        f.blocks.push(b.block(
            vec![],
            Term::Branch(ok, meta + 2, vec![], self.header, self.start.clone()),
        ));
        let mut pointers = HashMap::new();
        for i in &self.body {
            match &i.op {
                Op::Runtime(name, args, _) if name == "velo_words_data" => {
                    let data = *pointers
                        .entry(args[0])
                        .or_insert_with(|| b.inst(i.op.clone()));
                    rename.insert(i.id, data);
                }
                Op::Stack { .. } => {
                    rename.insert(i.id, b.inst(i.op.clone()));
                }
                Op::Retain(_) | Op::Release(_) => {
                    rename.insert(i.id, zero);
                }
                _ => {}
            }
        }
        f.blocks.push(b.block(vec![], Term::Jump(head, self.start)));
        let params: Vec<_> = self.params.iter().map(|_| b.fresh()).collect();
        rename.extend(self.params.into_iter().zip(params.iter().copied()));
        let next = b.bin(self.cmp, params[self.iv], self.upper);
        f.blocks.push(b.block(
            params.clone(),
            Term::Branch(next, head + 1, vec![], self.header, params),
        ));
        for mut i in self.body {
            if !rename.contains_key(&i.id) {
                i.op.rename(&rename);
                rename.insert(i.id, b.inst(i.op));
            }
        }
        let mut term = Term::Jump(head, self.back);
        term.rename(&rename);
        f.blocks.push(b.block(vec![], term));
        f.next_value = b.next;
    }
}

pub(crate) fn simd_licm(f: &mut Function) {
    if !f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.op, Op::Simd(_, SimdOp::Load, _)))
    {
        return;
    }
    let cfg = Cfg::new(f);
    let info = LoopInfo::new(&cfg, &Dominators::new(&cfg));
    let ops: Ops<'_> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .map(|i| (i.id, &i.op))
        .collect();
    let plans: Vec<_> = info
        .loops
        .iter()
        .filter_map(|lp| Plan::recognize(f, lp, &ops))
        .take(16)
        .collect();
    for plan in plans {
        if f.next_value.checked_add(1024).is_none() {
            break;
        }
        plan.emit(f);
    }
}
