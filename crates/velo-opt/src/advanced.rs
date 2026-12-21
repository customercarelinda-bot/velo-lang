//! 自身尾调用复用栈帧，计次循环展开按迭代顺序复制带检查的运算。
use crate::cfg;
use std::collections::{HashMap, HashSet};
use velo_ir::*;

mod unroll;
pub(super) use unroll::unroll;
mod simd_licm;
pub(super) use simd_licm::simd_licm;

#[cfg(test)]
mod tests;

/// 允许分支末尾的自调用经空的合流块直接返回。返回单元的函数忽略递归
/// 结果，必须证明所有正常出口返回同一常量才能作相同的转换。
fn tail(f: &Function, mut b: BlockId, call: Value, uniform: bool) -> bool {
    let mut returns = HashSet::from([call]);
    let mut seen = HashSet::new();
    while seen.insert(b) {
        match &f.blocks[b].term {
            Term::Return(v) => return uniform || returns.contains(v),
            Term::Jump(to, args)
                if f.blocks[*to]
                    .insts
                    .iter()
                    .all(|i| matches!(i.op, Op::Const(_))) =>
            {
                for (&arg, &param) in args.iter().zip(&f.blocks[*to].params) {
                    if returns.contains(&arg) {
                        returns.insert(param);
                    }
                }
                b = *to;
            }
            _ => break,
        }
    }
    false
}

pub(super) fn tco(name: &str, f: &mut Function) {
    let candidates: Vec<_> = f
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(b, block)| {
            // A Unit epilogue can materialize zero after the self call.
            // Keep every potentially observable cleanup or trap as a barrier.
            let pos = block
                .insts
                .iter()
                .rposition(|i| !matches!(i.op, Op::Const(_)))?;
            matches!(&block.insts[pos].op, Op::Call(n, _) if n == name).then_some((b, pos))
        })
        .collect();
    if candidates.is_empty() {
        return;
    }
    // 递归实参或之前发布的指针可能借用当前帧。只在栈对象已全部标量化时复用帧。
    let mut constants = HashMap::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        match i.op {
            Op::Stack { .. } => return,
            Op::Const(c) => {
                constants.insert(i.id, c);
            }
            _ => {}
        }
    }
    let mut common = None;
    let uniform = f.blocks.iter().all(|b| {
        let Term::Return(v) = b.term else { return true };
        constants
            .get(&v)
            .is_some_and(|&c| *common.get_or_insert(c) == c)
    });
    let sites: Vec<_> = candidates
        .into_iter()
        .filter(|&(b, pos)| tail(f, b, f.blocks[b].insts[pos].id, uniform))
        .collect();
    if sites.is_empty() {
        return;
    }
    // 块 0 只能由 ABI 入口进入。将原入口连同原参数整体移作循环头，
    // 递归实参作为一条边上的并行赋值传入，支持参数轮换和多个返回点。
    let header = f.blocks.len();
    let Some(next) = f.next_value.checked_add(f.blocks[0].params.len() as Value) else {
        return;
    };
    let params: Vec<_> = (f.next_value..next).collect();
    f.next_value = next;
    for (site, pos) in sites {
        let b = &mut f.blocks[site];
        b.insts.truncate(pos + 1);
        let Op::Call(_, args) = b.insts.pop().unwrap().op else {
            unreachable!()
        };
        b.term = Term::Jump(header, args);
    }
    let entry = BasicBlock {
        cold: false,
        term: Term::Jump(header, params.clone()),
        params,
        insts: vec![],
    };
    let body = std::mem::replace(&mut f.blocks[0], entry);
    f.blocks.push(body);
    cfg::prune(f);
}
