//! 控制流分析和基于值依赖的死代码消除。
use super::*;

/// 迭代 DFS，逆后序中支配块总是排在被支配块之前。忽略不可达块。
pub(super) fn rpo(f: &Function) -> Vec<BlockId> {
    let mut seen = vec![false; f.blocks.len()];
    let mut order = vec![];
    let mut stack = vec![(0, false)];
    while let Some((b, done)) = stack.pop() {
        if done {
            order.push(b);
        } else if !seen[b] {
            seen[b] = true;
            stack.push((b, true));
            f.blocks[b]
                .term
                .edges(|target, _| stack.push((target, false)));
        }
    }
    order.reverse();
    order
}

pub(super) fn prune(f: &mut Function) {
    let order = rpo(f);
    if order.len() == f.blocks.len() {
        return;
    }
    let mut mapping = vec![None; f.blocks.len()];
    for b in order {
        mapping[b] = Some(0);
    }
    for (next, id) in mapping.iter_mut().flatten().enumerate() {
        *id = next;
    }
    let mut flags = mapping.iter();
    f.blocks.retain(|_| flags.next().unwrap().is_some());
    let rewrite = |t: &mut BlockId| *t = mapping[*t].unwrap();
    for block in &mut f.blocks {
        match &mut block.term {
            Term::Jump(t, _) => rewrite(t),
            Term::Branch(_, a, _, b, _) => {
                rewrite(a);
                rewrite(b);
            }
            Term::Switch {
                targets, default, ..
            } => {
                targets.iter_mut().for_each(rewrite);
                rewrite(default);
            }
            _ => {}
        }
    }
}

/// 收集每个块参数可能取到的值。参数原样回传时不增加新的取值。
pub(super) fn incoming(f: &Function) -> HashMap<Value, Vec<Value>> {
    let mut sources: HashMap<Value, Vec<Value>> = HashMap::new();
    for block in &f.blocks {
        block.term.edges(|t, args| {
            for (&param, &arg) in f.blocks[t].params.iter().zip(args) {
                if param != arg {
                    sources.entry(param).or_default().push(arg);
                }
            }
        });
    }
    sources
}

/// 从控制流和有副作用的指令逆向追踪，不把跳转实参直接视作根。
/// 只有 φ 结果被使用时才需要其传入值，从而可整体删除自引用的死 φ 环。
pub(super) fn dce(f: &mut Function) {
    let mut definitions = HashMap::new();
    let incoming = incoming(f);
    let mut work = vec![];
    for block in &f.blocks {
        for inst in &block.insts {
            definitions.insert(inst.id, &inst.op);
            if !inst.op.discardable() {
                work.push(inst.id);
            }
        }
        work.extend(block.term.selector());
    }
    let mut live = HashSet::new();
    while let Some(id) = work.pop() {
        if !live.insert(id) {
            continue;
        }
        if let Some(op) = definitions.get(&id) {
            work.extend(op.operands());
        }
        if let Some(args) = incoming.get(&id) {
            work.extend(args);
        }
    }

    let formals: Vec<_> = f.blocks.iter().map(|b| b.params.clone()).collect();
    for (b, block) in f.blocks.iter_mut().enumerate() {
        if b != 0 {
            block.params.retain(|v| live.contains(v));
        }
        block.insts.retain(|i| live.contains(&i.id));
        block.term.args_mut(|target, args| {
            let mut params = formals[target].iter();
            args.retain(|_| live.contains(params.next().unwrap()));
        });
    }
}
