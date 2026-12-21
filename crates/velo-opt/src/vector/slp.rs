//! 在无写屏障的直线代码上寻找四个独立的相同运算。把两列等距的
//! Load 和算术组合为一个包，保留其余标量使用点的原始值编号。
use super::*;

#[derive(Clone, Copy)]
struct Pair {
    id: Value,
    left: Value,
    right: Value,
    a: (Value, i64),
    b: (Value, i64),
}
fn address(v: Value, ops: &HashMap<Value, &Op>) -> Option<(Value, i64)> {
    let Op::Load(p, off, Width::I64) = **ops.get(&v)? else {
        return None;
    };
    if let Some(&&Op::Binary(Bin::Add, base, offset)) = ops.get(&p) {
        if let Some(Op::Const(n)) = ops.get(&offset) {
            return Some((base, n.checked_add(off as i64)?));
        }
    }
    Some((p, off as i64))
}

fn packs(f: &Function) -> Vec<(SimdOp, [Pair; 4])> {
    let ops: HashMap<_, _> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .map(|i| (i.id, &i.op))
        .collect();
    let mut uses = HashMap::new();
    for b in &f.blocks {
        let mut read = |v| *uses.entry(v).or_insert(0usize) += 1;
        for i in &b.insts {
            i.op.operands().for_each(&mut read);
        }
        if let Some(v) = b.term.selector() {
            read(v);
        }
        b.term
            .edges(|_, args| args.iter().copied().for_each(&mut read));
    }
    let cfg = Cfg::new(f);
    let mut seen = HashSet::new();
    let mut groups = vec![];
    for &start in &cfg.rpo {
        let mut block = start;
        let mut candidates: Vec<Pair> = vec![];
        let mut kind = SimdOp::Add;
        let mut reads = HashSet::new();
        while seen.insert(block) {
            let bb = &f.blocks[block];
            for i in &bb.insts {
                if i.op
                    .operands()
                    .any(|x| candidates.iter().any(|p| p.id == x))
                {
                    candidates.clear();
                }
                if matches!(i.op, Op::Load(..)) {
                    reads.insert(i.id);
                    continue;
                }
                if !matches!(i.op, Op::Binary(..)) && !i.op.discardable() {
                    candidates.clear();
                    reads.clear();
                    continue;
                }
                let Op::Binary(op, x, y) = i.op else {
                    continue;
                };
                let k = match op {
                    Bin::FAdd => SimdOp::Add,
                    Bin::FSub => SimdOp::Sub,
                    Bin::FMul => SimdOp::Mul,
                    Bin::FDiv => SimdOp::Div,
                    _ => continue,
                };
                if ![x, y]
                    .iter()
                    .all(|v| reads.contains(v) && uses.get(v) == Some(&1))
                {
                    continue;
                }
                let (Some(a), Some(b)) = (address(x, &ops), address(y, &ops)) else {
                    continue;
                };
                if let Some(last) = candidates.last() {
                    let next = |(base, off): (Value, i64), (p, d): (Value, i64)| {
                        base == p && off.checked_add(8) == Some(d)
                    };
                    if k != kind || !next(last.a, a) || !next(last.b, b) {
                        candidates.clear();
                    }
                }
                kind = k;
                candidates.push(Pair {
                    id: i.id,
                    left: x,
                    right: y,
                    a,
                    b,
                });
                if candidates.len() == 4 {
                    groups.push((
                        kind,
                        std::mem::take(&mut candidates)
                            .try_into()
                            .unwrap_or_else(|_| unreachable!()),
                    ));
                    if groups.len() == 64 {
                        return groups;
                    }
                }
            }
            match &bb.term {
                Term::Jump(to, args) if args.is_empty() && cfg.preds[*to].len() == 1 => block = *to,
                _ => break,
            }
        }
    }
    groups
}

pub(crate) fn slp(f: &mut Function) {
    let groups = packs(f);
    if groups.is_empty() || f.next_value.checked_add(512).is_none() {
        return;
    }
    let mut remove = HashSet::new();
    let mut insert = HashMap::new();
    let mut b = Builder {
        next: f.next_value,
        code: vec![],
    };
    for (op, pairs) in groups {
        let first = pairs[0];
        let slot = b.inst(Op::Stack {
            size: 32,
            align: 16,
        });
        let [a, c] = [first.a, first.b].map(|(base, off)| {
            if off == 0 {
                return base;
            }
            let offset = b.constant(off);
            b.bin(Bin::Add, base, offset)
        });
        b.inst(Op::Simd(SimdKind::F64x4, op, vec![slot, a, c]));
        for (lane, p) in pairs.iter().enumerate() {
            remove.extend([p.left, p.right, p.id]);
            b.code.push(Inst {
                id: p.id,
                op: Op::Load(slot, lane as i32 * 8, Width::I64),
            });
        }
        insert.insert(pairs[3].id, std::mem::take(&mut b.code));
    }
    for block in &mut f.blocks {
        let old = std::mem::take(&mut block.insts);
        for i in old {
            if let Some(pack) = insert.remove(&i.id) {
                block.insts.extend(pack);
            } else if !remove.contains(&i.id) {
                block.insts.push(i);
            }
        }
    }
    f.next_value = b.next;
}
