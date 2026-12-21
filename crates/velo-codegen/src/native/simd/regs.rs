//! 只在 SIMD 指令间使用的紧凑栈槽可以直接映射为 CLIF 变量。
//! 由 FunctionBuilder 在回边和控制流合流点为向量分量构造块参数。
use super::{Kind, Op, vector_type};
use cranelift_codegen::ir::Value;
use cranelift_frontend::{FunctionBuilder, Variable};
use std::collections::{BTreeMap, BTreeSet};
use velo_ir::{Function, Op as Ir, Value as Id};

pub(in crate::native) type Registers = BTreeMap<Id, Vec<Variable>>;

pub(in crate::native) struct Args<'a> {
    pub ids: &'a [Id],
    pub values: &'a BTreeMap<Id, Value>,
    pub fp: &'a BTreeMap<Id, Value>,
    pub regs: &'a Registers,
}

impl Args<'_> {
    pub fn reg(&self, index: usize) -> Option<&[Variable]> {
        self.regs.get(&self.ids[index]).map(Vec::as_slice)
    }
    pub fn scalar(&self, index: usize) -> Value {
        self.values[&self.ids[index]]
    }
}

/// 只有 packed 操作数能在寄存器中传递。数组槽地址、标量、跨调用传址均保留内存表示。
fn packed(op: Op, pos: usize, result_used: bool) -> bool {
    match op {
        Op::FitsI16 | Op::Scan | Op::Accumulate => false,
        Op::Dot | Op::Store => pos != 0,
        Op::ReduceSum => true,
        Op::Load | Op::Splat => pos == 0 && !result_used,
        Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Fma | Op::Copy => pos != 0 || !result_used,
    }
}

pub(in crate::native) fn declare(b: &mut FunctionBuilder<'_>, f: &Function) -> Registers {
    let insts = || f.blocks.iter().flat_map(|bb| &bb.insts);
    if !insts().any(|i| matches!(i.op, Ir::Simd(..))) {
        return Registers::new();
    }
    // 如果 SIMD 返回的目的地址被使用，无法排除其它别名，不提升这个目的槽。
    let mut candidates = BTreeMap::<Id, (u32, Option<Kind>)>::new();
    let mut used = BTreeSet::new();
    for inst in insts() {
        if let Ir::Stack {
            size: size @ (16 | 32),
            ..
        } = inst.op
        {
            candidates.insert(inst.id, (size, None));
        }
        used.extend(inst.op.operands());
    }
    for bb in &f.blocks {
        let mut reject = |v: Id| {
            candidates.remove(&v);
            used.insert(v);
        };
        if let Some(v) = bb.term.selector() {
            reject(v);
        }
        bb.term
            .edges(|_, args| args.iter().copied().for_each(&mut reject));
    }
    for inst in insts() {
        for (pos, id) in inst.op.operands().enumerate() {
            let Some((size, ty)) = candidates.get_mut(&id) else {
                continue;
            };
            if let Ir::Simd(kind, op, _) = inst.op {
                if kind.bytes() == *size
                    && ty.is_none_or(|t| t == kind)
                    && packed(op, pos, used.contains(&inst.id))
                {
                    *ty = Some(kind);
                    continue;
                }
            }
            candidates.remove(&id);
        }
    }
    let mut regs = Registers::new();
    for (id, (size, kind)) in candidates {
        if let Some(kind) = kind {
            let ty = vector_type(kind);
            regs.insert(id, (0..size / 16).map(|_| b.declare_var(ty)).collect());
        }
    }
    regs
}
