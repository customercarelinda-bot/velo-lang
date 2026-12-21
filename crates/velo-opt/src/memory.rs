//! 内存优化只接受已证明不逃逸的分配。独占地址、直接读写和 ARC 授权分开检查。
mod aggregate;
mod escape;
pub use aggregate::aggregate;
mod parse;
mod tokens;
pub use tokens::token_slots;
mod sroa;
#[cfg(test)]
mod tests;

pub use escape::{escape, local_buffers};
pub use parse::{scalar_parse, short_keys};
pub use sroa::sroa;

use crate::analysis::{Cfg, Dominators};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use velo_ir::*;

fn bytes(width: Width) -> u32 {
    match width {
        Width::I64 => 8,
        Width::U32 => 4,
        Width::U8 => 1,
    }
}

fn emit(out: &mut Vec<Inst>, next: &mut Value, op: Op) -> Value {
    let id = *next;
    *next += 1;
    out.push(Inst { id, op });
    id
}

/// 仅沿单一出口、单一前驱的边延续配对。调用、内存操作、陷阱和决策点都是屏障。
/// Retain/Release 的 SSA 状态值恒为零，仍有使用点时须保留该定义。
pub fn arc(f: &mut Function) {
    if !f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.op, Op::Retain(_)))
    {
        return;
    }
    let cfg = Cfg::new(f);
    let all = || f.blocks.iter().flat_map(|b| &b.insts);
    let zeros: HashSet<_> = all()
        .filter(|i| matches!(i.op, Op::Const(0)))
        .map(|i| i.id)
        .collect();
    let scalars: HashSet<_> = all()
        .filter_map(|i| {
            let Op::Runtime(n, a, _) = &i.op else {
                return None;
            };
            let scalar = match n.as_str() {
                "velo_dict_new" | "velo_dict_with_capacity" => {
                    a.get(1).is_some_and(|x| zeros.contains(x))
                }
                "velo_words_filled" => true,
                "velo_words_new" | "velo_words_with_capacity" => {
                    a.first().is_some_and(|x| zeros.contains(x))
                }
                _ => false,
            };
            scalar.then_some(i.id)
        })
        .collect();
    let mut seen = vec![false; f.blocks.len()];
    for &head in &cfg.rpo {
        let mut holds = Vec::new();
        let mut b = head;
        while !std::mem::replace(&mut seen[b], true) {
            for i in 0..f.blocks[b].insts.len() {
                match f.blocks[b].insts[i].op {
                    Op::Retain(v) => holds.push((v, b, i)),
                    Op::Release(v) if holds.last().is_some_and(|&(owner, _, _)| v == owner) => {
                        let (_, block, pos) = holds.pop().unwrap();
                        f.blocks[block].insts[pos].op = Op::Const(0);
                        f.blocks[b].insts[i].op = Op::Const(0);
                    }
                    // These operations only borrow a live handle. They
                    // cannot observe the temporary reference, resize the
                    // vector, run destructors, or re-enter user code.
                    Op::Runtime(ref n, ..)
                        if matches!(
                            n.as_str(),
                            "velo_words_len"
                                | "velo_words_get"
                                | "velo_words_data"
                                | "velo_str_len"
                                | "velo_str_slice"
                                | "velo_std_str_parse_int"
                                | "velo_std_str_parse_float"
                                | "velo_str_try_parse_i64"
                                | "velo_std_str_char_len"
                                | "velo_dict_len"
                                | "velo_dict_get"
                                | "velo_std_input_int"
                                | "velo_std_input_float"
                                | "velo_std_fast_writer_int"
                                | "velo_std_fast_writer_bytes"
                        ) => {}
                    Op::Load(..) | Op::Binary(Bin::Add | Bin::Sub | Bin::Mul, ..) => {}
                    // Replacing a scalar slot cannot run a payload destructor.
                    Op::Runtime(ref n, ref args, _)
                        if matches!(
                            n.as_str(),
                            "velo_dict_insert" | "velo_words_set" | "velo_words_push"
                        ) && args.first().is_some_and(|x| scalars.contains(x)) => {}
                    Op::Binary(Bin::Rem, ..)
                        if holds.iter().all(|(x, _, _)| scalars.contains(x)) => {}
                    ref op if !op.discardable() => holds.clear(),
                    _ => {}
                }
            }
            match f.blocks[b].term {
                Term::Jump(next, _) if cfg.preds[next].len() == 1 => b = next,
                Term::Branch(_, next, _, fail, _)
                    if cfg.preds[next].len() == 1
                        && matches!(f.blocks[fail].term, Term::Unreachable)
                        && f.blocks[fail].insts.iter().all(|i| {
                            matches!(&i.op, Op::Data(_) | Op::Const(_))
                                || matches!(&i.op,Op::Runtime(n,..) if n=="velo_panic")
                        }) =>
                {
                    b = next
                }
                _ => break,
            }
        }
    }
}
