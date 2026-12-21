//! 循环变换共用块参数分析。每次改变 CFG 后重新构造支配树和自然循环信息。
//! 有符号整数是检查运算，前置块和最后一次回边均不得引入新的溢出路径。
use crate::analysis::{Cfg, Dominators, LoopInfo, NaturalLoop};
use crate::cfg;
use std::collections::{HashMap, HashSet};
use velo_ir::*;

mod bounds;
mod licm;
mod ranges;
pub use ranges::{IntegerFacts, integer_facts};
mod strength;
pub use bounds::{bounds, fixed_word_buffers, proven_word_accesses};
pub use licm::licm;
pub use strength::strength_reduce;

#[cfg(test)]
mod tests;

fn analyze(f: &Function) -> (Cfg, Dominators, LoopInfo) {
    let cfg = Cfg::new(f);
    let dom = Dominators::new(&cfg);
    let info = LoopInfo::new(&cfg, &dom);
    (cfg, dom, info)
}

struct Values<'a> {
    ops: HashMap<Value, &'a Op>,
    defs: HashMap<Value, BlockId>,
    aliases: HashMap<Value, Value>,
}

impl<'a> Values<'a> {
    fn new(f: &'a Function) -> Self {
        let mut ops = HashMap::new();
        let mut defs = HashMap::new();
        for (b, block) in f.blocks.iter().enumerate() {
            for &v in &block.params {
                defs.insert(v, b);
            }
            for i in &block.insts {
                ops.insert(i.id, &i.op);
                defs.insert(i.id, b);
            }
        }
        // 单来源的 φ 只是跨块转发。忽略参数原样传回自身的边。
        let aliases = cfg::incoming(f)
            .into_iter()
            .filter_map(|(p, values)| {
                let first = *values.first()?;
                values.iter().all(|&v| v == first).then_some((p, first))
            })
            .collect();
        Self { ops, defs, aliases }
    }
    fn root(&self, mut v: Value) -> Value {
        // 非正规或不可达区域可能包含 φ 环，不把它看成已解析的常量。
        for _ in 0..self.aliases.len() {
            let Some(&source) = self.aliases.get(&v) else {
                break;
            };
            v = source;
        }
        v
    }
    fn op(&self, v: Value) -> Option<&Op> {
        self.ops.get(&self.root(v)).copied()
    }
    fn constant(&self, v: Value) -> Option<i64> {
        if let Some(Op::Const(n)) = self.op(v) {
            Some(*n)
        } else {
            None
        }
    }
    fn step(&self, iv: Value, arg: Value) -> Option<i64> {
        let Op::Binary(bin, x, y) = *self.op(arg)? else {
            return None;
        };
        match bin {
            Bin::Add if self.root(x) == iv => self.constant(y),
            Bin::Add if self.root(y) == iv => self.constant(x),
            Bin::Sub if self.root(x) == iv => self.constant(y)?.checked_neg(),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Induction {
    value: Value,
    first: i64,
    step: i64,
}

/// 所有进入边必须有同一初始值，所有回边必须具有同一检查递推式。
fn induction(
    f: &Function,
    cfg: &Cfg,
    values: &Values<'_>,
    lp: &NaturalLoop,
    pos: usize,
) -> Option<Induction> {
    let value = f.blocks[lp.header].params[pos];
    let mut first = None;
    let mut step = None;
    let mut valid = true;
    for &from in &cfg.preds[lp.header] {
        f.blocks[from].term.edges(|dest, args| {
            if dest != lp.header {
                return;
            }
            let (current, incoming) = if lp.latches.contains(&from) {
                (&mut step, values.step(value, args[pos]))
            } else {
                (&mut first, values.constant(args[pos]))
            };
            if incoming.is_none() || current.is_some() && *current != incoming {
                valid = false
            }
            *current = incoming;
        });
    }
    if !valid {
        return None;
    }
    Some(Induction {
        value,
        first: first?,
        step: step?,
    })
}
