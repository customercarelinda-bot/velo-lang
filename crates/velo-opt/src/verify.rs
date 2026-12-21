//! 在生成机器码前检查控制流、调用约定和 SSA 的唯一定义与支配关系。
//! 裸内存地址和间接调用的动态类型仍由生成 IR 的语言前端保证。
use super::*;

type Check = Result<(), String>;

use crate::analysis::{Cfg, Dominators};

fn call(program: &Program, name: &str, arity: Option<usize>) -> Check {
    let callee = program
        .functions
        .get(name)
        .ok_or_else(|| format!("unknown function {name}"))?;
    let first = callee
        .blocks
        .first()
        .ok_or_else(|| format!("function {name} has no entry block"))?;
    if let Some(n) = arity {
        if first.params.len() != n {
            return Err(format!(
                "call to {name} expects {} arguments, got {n}",
                first.params.len()
            ));
        }
    }
    Ok(())
}

/// 函数和跳转的实参均按有序值槽传递。运行时符号的目标 ABI 由原生后端验证。
pub fn verify(program: &Program) -> Check {
    if program.functions.contains_key("main")
        || !program.functions.values().any(|f| f.hints.exported)
    {
        call(program, "main", Some(0))?;
    }
    verify_library(program)
}

/// Validate the SSA graph without assuming an executable entry point.
pub fn verify_library(program: &Program) -> Check {
    let mut runtime = HashMap::new();
    for (name, f) in &program.functions {
        if name.is_empty() || name.contains('\0') {
            return Err(format!("invalid function name {name:?}"));
        }
        check_function(program, f, &mut runtime).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

pub(super) fn check_function<'a>(
    program: &Program,
    f: &'a Function,
    runtime: &mut HashMap<&'a str, (usize, Ret)>,
) -> Check {
    if f.blocks.is_empty() {
        return Err("missing entry block".into());
    }
    let mut defs = HashMap::new();
    let mut indirect = vec![];
    let mut stack_size = 0u64;
    for (b, block) in f.blocks.iter().enumerate() {
        let mut define = |v, pos| -> Check {
            if v >= f.next_value {
                return Err(format!("block {b}: value %{v} exceeds next_value"));
            }
            if defs.insert(v, (b, pos)).is_some() {
                return Err(format!("block {b}: duplicate definition %{v}"));
            }
            Ok(())
        };
        for &v in &block.params {
            define(v, 0)?;
        }
        for (i, inst) in block.insts.iter().enumerate() {
            define(inst.id, i + 1)?;
            if f.hints.noarc
                && (matches!(inst.op, Op::Retain(_) | Op::Release(_))
                    || matches!(&inst.op, Op::Runtime(n, ..) if n.starts_with("velo_arc_") || n == "velo_record_begin_drop"))
            {
                return Err(format!("block {b}: ARC operation in @noarc function"));
            }
            match &inst.op {
                Op::Count(start, counter)
                    if u64::from(*start) + counter.slots() > u64::from(u32::MAX) =>
                {
                    return Err(format!("block {b}: invalid profile counter range"));
                }
                Op::Simd(kind, op, args) => {
                    if args.len() != op.arity()
                        || *op == SimdOp::Dot && *kind != SimdKind::F64x4
                        || matches!(op, SimdOp::Scan | SimdOp::Accumulate)
                            && !matches!(kind, SimdKind::F64x4 | SimdKind::I64x4)
                        || *op == SimdOp::FitsI16 && *kind != SimdKind::I32x8
                    {
                        return Err(format!(
                            "block {b}: invalid SIMD operation {kind:?}.{op:?} with {} operands",
                            args.len()
                        ));
                    }
                }
                Op::Stack { size, align } => {
                    if *size == 0 || !align.is_power_of_two() || *align > 4096 {
                        return Err(format!(
                            "block {b}: invalid stack slot size {size} alignment {align}"
                        ));
                    }
                    stack_size += u64::from(*size) + u64::from((*align).max(16)) - 1;
                    if stack_size > i32::MAX as u64 {
                        return Err(format!("block {b}: stack frame too large"));
                    }
                }
                Op::Call(target, args) => call(program, target, Some(args.len()))?,
                Op::Foreign(op, args) => {
                    use velo_ir::{COp, CType};
                    let arity = match &**op {
                        COp::Read(..) => 1,
                        COp::Write(..) => 2,
                        COp::Call { params, result } => {
                            if params.contains(&CType::Void) {
                                return Err(format!("block {b}: void C parameter"));
                            }
                            1 + params.len() + usize::from(matches!(result, CType::Record { .. }))
                        }
                    };
                    if args.len() != arity {
                        return Err(format!("block {b}: invalid C ABI operand count"));
                    }
                }
                Op::FuncAddr(name) => call(program, name, None)?,
                Op::Indirect(ptr, args) => indirect.push((*ptr, args.len())),
                Op::Runtime(name, args, ret) => {
                    if !name.starts_with("velo_") || name.contains('\0') {
                        return Err(format!("invalid runtime symbol {name:?}"));
                    }
                    let sig = (args.len(), *ret);
                    if runtime.insert(name, sig).is_some_and(|prev| prev != sig) {
                        return Err(format!("inconsistent ABI for {name}"));
                    }
                }
                _ => {}
            }
        }

        let mut invalid = None;
        block.term.edges(|t, args| {
            if t == 0 {
                invalid = Some(format!("block {b}: cannot jump to the function entry"));
            } else if let Some(dest) = f.blocks.get(t) {
                if args.len() != dest.params.len() {
                    invalid = Some(format!(
                        "block {b} -> {t}: expected {} block arguments, got {}",
                        dest.params.len(),
                        args.len()
                    ));
                }
            } else {
                invalid = Some(format!("block {b}: unknown target {t}"));
            }
        });
        if let Some(msg) = invalid {
            return Err(msg);
        }
    }
    let dominators = Dominators::for_verification(&Cfg::new(f));
    for (b, block) in f.blocks.iter().enumerate() {
        let check = |v, pos| -> Check {
            let Some(&(from, defined)) = defs.get(&v) else {
                return Err(format!("block {b}: undefined value %{v}"));
            };
            if from == b && defined >= pos {
                return Err(format!("block {b}: use before definition of %{v}"));
            }
            if dominators.reachable(b) && !dominators.dominates(from, b) {
                return Err(format!(
                    "block {from} does not dominate use of %{v} in block {b}"
                ));
            }
            Ok(())
        };
        for (i, inst) in block.insts.iter().enumerate() {
            for v in inst.op.operands() {
                check(v, i + 1)?;
            }
        }
        let end = block.insts.len() + 1;
        if let Some(v) = block.term.selector() {
            check(v, end)?;
        }
        let mut result = Ok(());
        block.term.edges(|_, args| {
            if result.is_ok() {
                result = args.iter().try_for_each(|&v| check(v, end));
            }
        });
        result?;
    }
    if indirect.is_empty() {
        return Ok(());
    }
    // 追溯 φ 的所有可能来源，包括回边。不同分支允许不同函数，但签名必须一致。
    let incoming = cfg::incoming(f);
    let mut checked = HashMap::new();
    while let Some((ptr, arity)) = indirect.pop() {
        if let Some(expected) = checked.insert(ptr, arity) {
            if expected != arity {
                return Err(format!("inconsistent indirect call signatures for %{ptr}"));
            }
            continue;
        }
        let (b, pos) = defs[&ptr];
        if pos == 0 {
            if let Some(args) = incoming.get(&ptr) {
                indirect.extend(args.iter().map(|&arg| (arg, arity)));
            }
            continue;
        }
        match &f.blocks[b].insts[pos - 1].op {
            Op::FuncAddr(target) => call(program, target, Some(arity))?,
            // 动态函数值（闭包、虚表槽等）的调用约定由前端保证。
            Op::Load(_, _, Width::I64)
            | Op::Call(..)
            | Op::Indirect(..)
            | Op::Runtime(_, _, Ret::I64) => {}
            _ => return Err(format!("block {b}: %{ptr} is not a function pointer")),
        }
    }
    Ok(())
}
