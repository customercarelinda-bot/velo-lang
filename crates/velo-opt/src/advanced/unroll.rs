use crate::analysis::{Cfg, Dominators, LoopInfo, NaturalLoop};
use crate::cfg;
use std::collections::HashMap;
use velo_ir::*;

struct Counted {
    pre: BlockId,
    head: BlockId,
    exit: Term,
    initial: Vec<Value>,
    params: Vec<Value>,
    next: Vec<Value>,
    body: Vec<Inst>,
    cmp: Bin,
    iv: usize,
    update: Value,
    step: i64,
    bound: Value,
    limit: Option<i64>,
    trips: Option<i128>,
    cost: usize,
}

fn step(op: &Op, param: Value, constants: &HashMap<Value, i64>) -> Option<i64> {
    match *op {
        Op::Binary(Bin::Add, x, k) if x == param => constants.get(&k).copied(),
        Op::Binary(Bin::Add, k, x) if x == param => constants.get(&k).copied(),
        Op::Binary(Bin::Sub, x, k) if x == param => constants.get(&k)?.checked_neg(),
        _ => None,
    }
}

impl Counted {
    /// 只处理单入口、单回边的直线循环。逐条合并内部跳转的块实参，记录
    /// 一轮执行后的整组状态。头部以外的退出边、嵌套循环和条件体均保留原状。
    fn find(f: &Function, lp: &NaturalLoop, constants: &HashMap<Value, i64>) -> Option<Self> {
        let pre = lp.preheader?;
        let head = lp.header;
        let entry = &f.blocks[head];
        if entry.cold || lp.latches.len() != 1 {
            return None;
        }
        let Term::Jump(_, initial) = &f.blocks[pre].term else {
            return None;
        };
        let Term::Branch(test, to, yes, exit, no) = &entry.term else {
            return None;
        };
        if !lp.blocks.contains(to) || lp.blocks.contains(exit) {
            return None;
        }
        let Op::Binary(cmp, x, y) = entry.insts.iter().find(|i| i.id == *test)?.op else {
            return None;
        };
        let (cmp, index, bound) = if entry.params.contains(&x) {
            (cmp, x, y)
        } else {
            let reversed = match cmp {
                Bin::Gt => Bin::Lt,
                Bin::Ge => Bin::Le,
                Bin::Lt => Bin::Gt,
                Bin::Le => Bin::Ge,
                _ => return None,
            };
            (reversed, y, x)
        };
        let iv = entry.params.iter().position(|&p| p == index)?;
        let limit = constants.get(&bound).copied();
        if limit.is_none()
            && (entry.params.contains(&bound) || entry.insts.iter().any(|i| i.id == bound))
        {
            return None;
        }
        let mut body = entry.insts.clone();
        let mut aliases = HashMap::new();
        let mut next = yes.clone();
        let mut b = *to;
        for _ in 1..lp.blocks.len() {
            if b == head || !lp.blocks.contains(&b) {
                return None;
            }
            let block = &f.blocks[b];
            aliases.extend(block.params.iter().copied().zip(next));
            for i in &block.insts {
                let mut clone = i.clone();
                clone.op.rename(&aliases);
                body.push(clone);
            }
            let Term::Jump(t, args) = &block.term else {
                return None;
            };
            b = *t;
            next = args
                .iter()
                .map(|x| aliases.get(x).copied().unwrap_or(*x))
                .collect();
        }
        if b != head {
            return None;
        }
        // 若条件也被循环体消费，仍要为它提供 SSA 定义。
        if !next.contains(test) && !body.iter().any(|i| i.op.operands().any(|v| v == *test)) {
            body.retain(|i| i.id != *test);
        }
        let mut cost = 0;
        for i in &body {
            cost += match i.op {
                Op::Simd(_, SimdOp::Dot | SimdOp::Accumulate, _) => 8,
                Op::Simd(..) | Op::Stack { .. } | Op::Data(_) => return None,
                Op::Call(..) | Op::Runtime(..) | Op::Indirect(..) => 8,
                _ => 1,
            };
        }
        let update = next[iv];
        let step = step(&body.iter().find(|i| i.id == update)?.op, index, constants)?;
        match cmp {
            Bin::Lt | Bin::Le if step > 0 => {}
            Bin::Gt | Bin::Ge if step < 0 => {}
            _ => return None,
        }
        // 在 i128 中计算次数，不在编译器里触发 i64 边界溢出。
        let trips = constants.get(&initial[iv]).zip(limit).map(|(&a, z)| {
            let distance = if step > 0 {
                z as i128 - a as i128
            } else {
                a as i128 - z as i128
            };
            let n = distance + i128::from(matches!(cmp, Bin::Le | Bin::Ge));
            let stride = (step as i128).abs();
            (n.max(0) + stride - 1) / stride
        });
        Some(Self {
            pre,
            head,
            exit: Term::Jump(*exit, no.clone()),
            initial: initial.clone(),
            params: entry.params.clone(),
            next,
            body,
            cmp,
            iv,
            update,
            step,
            bound,
            limit,
            trips,
            cost,
        })
    }

    fn copies(&self, fresh: &mut Value, mut args: Vec<Value>, n: usize) -> (Vec<Inst>, Vec<Value>) {
        let mut out = Vec::new();
        let mut map = HashMap::new();
        let base = args[self.iv];
        for lane in 0..n {
            map.extend(self.params.iter().copied().zip(args));
            for i in &self.body {
                let mut op = i.op.clone();
                op.rename(&map);
                // 各副本均从组首下标直接寻址，打断 i+1、(i+1)+1 的依赖链。
                // 检查运算仍留在对应迭代的原位置，不能将末轮的溢出提前。
                if i.id == self.update && lane != 0 {
                    if let Some(d) = self.step.checked_mul(lane as i64 + 1) {
                        let stride = emit(fresh, &mut out, Op::Const(d));
                        op = Op::Binary(Bin::Add, base, stride);
                    }
                }
                let id = emit(fresh, &mut out, op);
                map.insert(i.id, id);
            }
            args = self
                .next
                .iter()
                .map(|x| map.get(x).copied().unwrap_or(*x))
                .collect();
        }
        (out, args)
    }

    fn full(self, f: &mut Function, n: usize) {
        let (ops, values) = self.copies(&mut f.next_value, self.initial.clone(), n);
        f.blocks[self.pre].insts.extend(ops);
        f.blocks[self.pre].term = Term::Jump(self.head, values);
        // 保留最后一次头部求值及所有出口使用的原 SSA 定义。
        f.blocks[self.head].term = self.exit;
    }

    fn partial(self, f: &mut Function, n: usize) {
        let Some(delta) = self.step.checked_mul(n as i64 - 1) else {
            return;
        };
        let group = f.blocks.len();
        let body = group + 1;
        let next = &mut f.next_value;
        let pre = &mut f.blocks[self.pre];
        // 一组内最后一轮也通过原条件等价于 i < bound - (n-1)*step。
        // 动态上界在前置块检查一次减法是否可表示，极值直接走原标量循环。
        let mut setup = None;
        let end = if let Some(c) = self.limit {
            let Some(end) = c.checked_sub(delta) else {
                return;
            };
            pre.term = Term::Jump(group, self.initial.clone());
            emit(next, &mut pre.insts, Op::Const(end))
        } else {
            let (op, edge) = if delta > 0 {
                (Bin::Ge, i64::MIN + delta)
            } else {
                (Bin::Le, i64::MAX + delta)
            };
            let edge = emit(next, &mut pre.insts, Op::Const(edge));
            let ok = emit(next, &mut pre.insts, Op::Binary(op, self.bound, edge));
            pre.term = Term::Branch(ok, group + 2, vec![], self.head, self.initial.clone());
            let mut insts = vec![];
            let d = emit(next, &mut insts, Op::Const(delta));
            let end = emit(next, &mut insts, Op::Binary(Bin::Sub, self.bound, d));
            setup = Some(BasicBlock {
                cold: false,
                params: vec![],
                insts,
                term: Term::Jump(group, self.initial.clone()),
            });
            end
        };
        let params: Vec<_> = (*next..*next + self.params.len() as Value).collect();
        *next += params.len() as Value;
        let mut insts = vec![];
        let test = emit(next, &mut insts, Op::Binary(self.cmp, params[self.iv], end));
        let (ops, args) = self.copies(next, params.clone(), n);
        f.blocks.push(BasicBlock {
            cold: false,
            params: params.clone(),
            insts,
            term: Term::Branch(test, body, vec![], self.head, params),
        });
        f.blocks.push(BasicBlock {
            cold: false,
            params: vec![],
            insts: ops,
            term: Term::Jump(group, args),
        });
        f.blocks.extend(setup);
    }
}

fn emit(fresh: &mut Value, out: &mut Vec<Inst>, op: Op) -> Value {
    let id = *fresh;
    *fresh += 1;
    out.push(Inst { id, op });
    id
}

pub(crate) fn unroll(f: &mut Function, level: OptLevel) {
    let (factor, cap) = match level {
        OptLevel::O2 => (4, 160),
        OptLevel::O3 => (8, 384),
        _ => return,
    };
    let cfg = Cfg::new(f);
    let info = LoopInfo::new(&cfg, &Dominators::new(&cfg));
    if info.loops.is_empty() {
        return;
    }
    let constants = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| {
            if let Op::Const(c) = i.op {
                Some((i.id, c))
            } else {
                None
            }
        })
        .collect();
    let mut budget = 2048;
    let mut prune = false;
    for lp in &info.loops {
        let Some(plan) = Counted::find(f, lp, &constants) else {
            continue;
        };
        // A reduction pack already consumes four values in strict order.
        // Pair packs at O3, leaving the one-pack loop as a remainder. Cloning
        // eight whole packs would hurt instruction cache and register pressure.
        let packed = plan.body.iter().any(|i| matches!(i.op, Op::Simd(..)));
        let factor = if packed { 2 } else { factor };
        let full = plan.trips.filter(|&n| n <= 2 * factor as i128);
        let n = full.map_or(factor, |n| n as usize);
        let cost = n * (plan.cost + 1) + plan.params.len() + 6;
        if cost > cap.min(budget) || f.next_value.checked_add(cost as Value).is_none() {
            continue;
        }
        budget -= cost;
        if full.is_some() {
            plan.full(f, n);
            prune = true;
        } else {
            plan.partial(f, n);
        }
    }
    if prune {
        cfg::prune(f);
    }
}
