//! 为无依赖的连续访问创建向量版本。原始循环既是未通过守卫时的回退路径，
//! 也是主循环结束时的标量尾部，不复制可能触发 panic 的标量代码。
use crate::analysis::{Cfg, Dominators, LoopInfo, NaturalLoop};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use velo_ir::*;

mod emit;
mod recognize;
mod slp;
#[cfg(test)]
mod tests;
pub(super) use slp::slp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Access {
    base: Value,
    // Vec 的下标可以是一个不变量加 i，用于对矩阵的一行做点积。
    offset: Option<Value>,
    vector: bool,
}

enum Kernel {
    Dot {
        acc: usize,
        a: Access,
        b: Access,
    },
    Fold {
        // With no loop-carried accumulator, the previous output element
        // supplies the carry (a[i] = a[i-1] + a[i], starting at one).
        acc: Option<usize>,
        src: Access,
        out: Option<Access>,
    },
    Map {
        out: Access,
        expr: Expr,
    },
}

enum Expr {
    Input(Access),
    Broadcast(Value),
    Binary(SimdOp, Box<Expr>, Box<Expr>),
}

struct Plan {
    kind: SimdKind,
    kernel: Kernel,
    pre: BlockId,
    header: BlockId,
    initial: Vec<Value>,
    index: usize,
    limit: Value,
    // 可安全复制的常量、容量读取以及可写引用槽。
    before: Vec<Inst>,
    setup: Vec<Inst>,
    streams: BTreeSet<Access>,
    products: BTreeSet<Value>,
    splats: BTreeSet<Value>,
    raw_max: i64,
}

pub(super) fn vectorize(f: &mut Function) {
    let cfg = Cfg::new(f);
    let dom = Dominators::new(&cfg);
    let info = LoopInfo::new(&cfg, &dom);
    if info.loops.is_empty() {
        return;
    }
    let ops: HashMap<_, _> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .map(|i| (i.id, &i.op))
        .collect();
    // 仅识别原始的内层直线循环。所有版本只追加新块，不更改其它循环的编号。
    let plans: Vec<_> = info
        .loops
        .iter()
        .filter_map(|lp| Plan::recognize(f, lp, &ops))
        .take(32)
        .collect();
    for p in plans {
        if f.next_value.checked_add(512).is_none() {
            break;
        }
        p.emit(f);
    }
}

pub(crate) struct Builder {
    pub(crate) next: Value,
    pub(crate) code: Vec<Inst>,
}

impl Builder {
    pub(crate) fn fresh(&mut self) -> Value {
        let v = self.next;
        self.next += 1;
        v
    }
    pub(crate) fn inst(&mut self, op: Op) -> Value {
        let id = self.fresh();
        self.code.push(Inst { id, op });
        id
    }
    pub(crate) fn bin(&mut self, k: Bin, l: Value, r: Value) -> Value {
        self.inst(Op::Binary(k, l, r))
    }
    pub(crate) fn constant(&mut self, x: i64) -> Value {
        self.inst(Op::Const(x))
    }
    pub(crate) fn block(&mut self, params: Vec<Value>, term: Term) -> BasicBlock {
        BasicBlock {
            params,
            insts: std::mem::take(&mut self.code),
            term,
            cold: false,
        }
    }
}
