use super::*;

/// 把入口边合并到独立前置块，保留每条边原来的 φ 实参，包括平行边。
fn preheaders(f: &mut Function, cfg: &Cfg, info: &LoopInfo) -> bool {
    let mut changed = false;
    for lp in &info.loops {
        if lp
            .preheader
            .is_some_and(|p| matches!(f.blocks[p].term, Term::Jump(..)))
        {
            continue;
        }
        let count = f.blocks[lp.header].params.len() as Value;
        let Some(next) = f.next_value.checked_add(count) else {
            break;
        };
        let pre = f.blocks.len();
        for &from in &cfg.preds[lp.header] {
            if lp.blocks.contains(&from) {
                continue;
            }
            let redirect = |target: &mut BlockId| {
                if *target == lp.header {
                    *target = pre
                }
            };
            match &mut f.blocks[from].term {
                Term::Jump(t, _) => redirect(t),
                Term::Branch(_, a, _, b, _) => {
                    redirect(a);
                    redirect(b);
                }
                Term::Switch {
                    targets, default, ..
                } => {
                    targets.iter_mut().for_each(redirect);
                    redirect(default);
                }
                _ => {}
            }
        }
        let params: Vec<_> = (f.next_value..next).collect();
        f.next_value = next;
        f.blocks.push(BasicBlock {
            cold: false,
            params: params.clone(),
            insts: vec![],
            term: Term::Jump(lp.header, params),
        });
        changed = true;
    }
    changed
}

fn invariant(op: &Op, defined: &HashSet<Value>) -> bool {
    matches!(op, Op::Binary(..) | Op::Const(_) | Op::FuncAddr(_))
        && op.operands().all(|operand| !defined.contains(&operand))
}

fn local_values(f: &Function, lp: &NaturalLoop) -> HashSet<Value> {
    lp.blocks
        .iter()
        .flat_map(|&b| {
            let block = &f.blocks[b];
            block
                .params
                .iter()
                .copied()
                .chain(block.insts.iter().map(|i| i.id))
        })
        .collect()
}

/// 可投机的纯运算直接外提。头部在进入循环时必然执行，故在首次可观察
/// 操作之前还可外提不会改变异常顺序的、受溢出检查的整数表达式。
fn speculate(f: &mut Function, cfg: &Cfg, lp: &NaturalLoop, pre: BlockId) {
    let mut defined = local_values(f, lp);
    let mut moved = vec![];
    for &b in cfg.rpo.iter().filter(|b| lp.blocks.contains(b)) {
        let mut mandatory = b == lp.header;
        f.blocks[b].insts.retain(|i| {
            if (mandatory || i.op.discardable()) && invariant(&i.op, &defined) {
                defined.remove(&i.id);
                moved.push(i.clone());
                false
            } else {
                mandatory &= i.op.discardable();
                true
            }
        });
    }
    f.blocks[pre].insts.extend(moved);
}

/// 例如 for i in 0..n: ... x * y ... 。即使 x 和 y 不变，n <= 0 时
/// 执行乘法也可能引入新陷阱。只在首轮条件为真时计算这一段纯算术，
/// 空循环路径用占位常量合流，原条件不变，空路径上没有算术结果的使用。
fn guarded(f: &mut Function, lp: &NaturalLoop, pre: BlockId) {
    let head = &f.blocks[lp.header];
    let Term::Branch(c, body, _, exit, _) = head.term else {
        return;
    };
    if !lp.blocks.contains(&body)
        || lp.blocks.contains(&exit)
        || body == lp.header
        || head.insts.iter().any(|i| !i.op.discardable())
    {
        return;
    }
    let Term::Jump(_, actual) = &f.blocks[pre].term else {
        return;
    };
    let mut defined = local_values(f, lp);
    let mut condition = if let Some(i) = head.insts.iter().find(|i| i.id == c) {
        i.op.clone()
    } else {
        return;
    };
    let mapping: HashMap<_, _> = head
        .params
        .iter()
        .copied()
        .zip(actual.iter().copied())
        .collect();
    condition.rename(&mapping);
    if !matches!(condition, Op::Binary(..)) || !invariant(&condition, &defined) {
        return;
    }
    let mut selected = HashSet::new();
    for i in &f.blocks[body].insts {
        if invariant(&i.op, &defined) {
            defined.remove(&i.id);
            selected.insert(i.id);
        } else if !i.op.discardable() {
            // 不得让检查运算跨越用户副作用或更早的潜在陷阱。
            break;
        }
    }
    if selected.is_empty() {
        return;
    }
    let n = selected.len() as Value;
    let Some(next) = f.next_value.checked_add(n + 2) else {
        return;
    };
    let test = f.next_value;
    let zero = test + 1;
    f.next_value = next;

    let mut params = Vec::new();
    let mut lifted = Vec::new();
    let mut incoming = Vec::new();
    let mut rename = HashMap::new();
    f.blocks[body].insts.retain(|i| {
        if !selected.contains(&i.id) {
            return true;
        }
        let id = zero + 1 + params.len() as Value;
        let mut op = i.op.clone();
        op.rename(&rename);
        rename.insert(i.id, id);
        params.push(i.id);
        incoming.push(id);
        lifted.push(Inst { id, op });
        false
    });
    let calc = f.blocks.len();
    let merge = calc + 1;
    f.blocks[pre].insts.extend([
        Inst {
            id: test,
            op: condition,
        },
        Inst {
            id: zero,
            op: Op::Const(0),
        },
    ]);
    let term = std::mem::replace(
        &mut f.blocks[pre].term,
        Term::Branch(test, calc, vec![], merge, vec![zero; params.len()]),
    );
    f.blocks.push(BasicBlock {
        cold: false,
        params: vec![],
        insts: lifted,
        term: Term::Jump(merge, incoming),
    });
    f.blocks.push(BasicBlock {
        cold: false,
        params,
        insts: vec![],
        term,
    });
}

pub fn licm(f: &mut Function) {
    let (mut cfg, _, mut info) = analyze(f);
    if preheaders(f, &cfg, &info) {
        (cfg, _, info) = analyze(f);
    }
    for lp in &info.loops {
        if let Some(pre) = lp.preheader {
            speculate(f, &cfg, lp, pre);
        }
    }
    // 从外到内拆入口，前面插入的块不属于尚未处理的子循环。
    for lp in info.loops.iter().rev() {
        if let Some(pre) = lp.preheader {
            guarded(f, lp, pre);
        }
    }
}
