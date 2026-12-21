//! 支配树上的全局值编号。只复用已经执行过的定义，不把有陷阱的计算提前。
//! 内存使用保守的单一别名集合，在不同写入历史的汇合点创建新的内存版本。
use crate::analysis::{Cfg, Dominators};
use std::collections::{HashMap, VecDeque};
use velo_ir::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Memory {
    Entry,
    Write(Value),
    Merge(BlockId),
}

fn writes(op: &Op) -> bool {
    matches!(
        op,
        Op::Store(..)
            | Op::Simd(..)
            | Op::Call(..)
            | Op::Indirect(..)
            | Op::Foreign(..)
            | Op::Runtime(..)
            | Op::Retain(_)
            | Op::Release(_)
    )
}

/// 即使循环首次到达时尚未见到回边的写入，也要先完成版本传播，再编号加载。
/// 合流点只会从未知提升到具体版本，随后至多提升一次为合流版本。
/// 单前驱块直接继承前驱最新的输出，包括来自循环回边的更新。
fn memory_versions(f: &Function, cfg: &Cfg) -> Vec<Option<Memory>> {
    let writes: Vec<_> = f
        .blocks
        .iter()
        .map(|b| {
            b.insts
                .iter()
                .rev()
                .find(|i| writes(&i.op))
                .map(|i| Memory::Write(i.id))
        })
        .collect();
    let mut input = vec![None; f.blocks.len()];
    input[0] = Some(Memory::Entry);
    let mut queue = VecDeque::from([0]);
    while let Some(b) = queue.pop_front() {
        let outgoing = writes[b].or(input[b]);
        for &succ in &cfg.succs[b] {
            if input[succ] == outgoing || input[succ] == Some(Memory::Merge(succ)) {
                continue;
            }
            input[succ] = if input[succ].is_none() || cfg.preds[succ].len() == 1 {
                outgoing
            } else {
                Some(Memory::Merge(succ))
            };
            queue.push_back(succ);
        }
    }
    input
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Const(i64),
    FuncAddr(String),
    Binary(Bin, Value, Value),
    Load(Memory, Value, i32, Width),
}

fn key(op: &Op, memory: Memory) -> Option<Key> {
    use Bin::*;
    Some(match *op {
        Op::Const(v) => Key::Const(v),
        Op::FuncAddr(ref name) => Key::FuncAddr(name.clone()),
        Op::Load(p, off, w) => Key::Load(memory, p, off, w),
        Op::Binary(op, x, y) => match op {
            // 浮点加法和乘法的 NaN 载荷可能取决于操作数次序，不做交换。
            Add | Mul | UAdd | UMul | And | Or | Eq | Ne | FEq | FNe if x > y => {
                Key::Binary(op, y, x)
            }
            Gt => Key::Binary(Lt, y, x),
            Ge => Key::Binary(Le, y, x),
            Ugt => Key::Binary(Ult, y, x),
            Uge => Key::Binary(Ule, y, x),
            FGt => Key::Binary(FLt, y, x),
            FGe => Key::Binary(FLe, y, x),
            _ => Key::Binary(op, x, y),
        },
        // 栈对象各有身份，外部调用可能有不可见的读写或错误状态。
        _ => return None,
    })
}

enum Visit {
    Enter(BlockId),
    Leave(usize),
}

/// Velo 把活动变量作为块参数传递。所有非自环输入同值的 φ 与输入共享编号。
/// 先按边收集实参，不能因两个分支目标相同就忽略第二组参数。
fn number_params(f: &Function, cfg: &Cfg, b: BlockId, aliases: &mut HashMap<Value, Value>) {
    let params = &f.blocks[b].params;
    if params.is_empty() || b == 0 {
        return;
    }
    let mut candidates = vec![None; params.len()];
    for &pred in &cfg.preds[b] {
        f.blocks[pred].term.edges(|target, args| {
            if target != b {
                return;
            }
            for (index, (&arg, &param)) in args.iter().zip(params).enumerate() {
                let value = aliases.get(&arg).copied().unwrap_or(arg);
                if value != param {
                    let previous = candidates[index].get_or_insert(value);
                    if *previous != value {
                        *previous = param;
                    }
                }
            }
        });
    }
    for (&param, representative) in params.iter().zip(candidates) {
        if let Some(id) = representative.filter(|&id| id != param) {
            aliases.insert(param, id);
        }
    }
}

/// 已在支配子树中可用的表达式可直接替换。离开子树时撤销新编号，避免把
/// 兄弟分支中的定义带到汇合块。SSA 编号唯一，用户到代表值的映射无需撤销。
pub fn run(f: &mut Function) {
    if f.blocks.is_empty() {
        return;
    }
    let cfg = Cfg::new(f);
    let dom = Dominators::new(&cfg);
    let input = memory_versions(f, &cfg);
    let mut aliases = HashMap::new();
    let mut available = HashMap::<Key, Value>::new();
    let mut undo = Vec::new();
    let mut pending = vec![Visit::Enter(0)];
    while let Some(visit) = pending.pop() {
        match visit {
            Visit::Leave(mark) => {
                for k in undo.drain(mark..) {
                    available.remove(&k);
                }
            }
            Visit::Enter(b) => {
                let mut memory = input[b].expect("dominator tree contains only reachable blocks");
                pending.push(Visit::Leave(undo.len()));
                pending.extend(dom.children[b].iter().rev().copied().map(Visit::Enter));
                number_params(f, &cfg, b, &mut aliases);
                let block = &mut f.blocks[b];
                block.insts.retain_mut(|inst| {
                    inst.op.rename(&aliases);
                    if writes(&inst.op) {
                        memory = Memory::Write(inst.id);
                    }
                    if let Some(k) = key(&inst.op, memory) {
                        if let Some(&id) = available.get(&k) {
                            aliases.insert(inst.id, id);
                            return false;
                        }
                        undo.push(k.clone());
                        available.insert(k, inst.id);
                    }
                    true
                });
                block.term.rename(&aliases);
            }
        }
    }
    // 不可达块也必须满足所有值有唯一定义。它们可能引用已删除的值。
    for (b, block) in f.blocks.iter_mut().enumerate() {
        if input[b].is_none() {
            for inst in &mut block.insts {
                inst.op.rename(&aliases);
            }
            block.term.rename(&aliases);
        }
    }
}
