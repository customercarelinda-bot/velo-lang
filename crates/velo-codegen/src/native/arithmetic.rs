//! Velo 整数错误必须在调用机器指令前进入语言级 panic 路径。
//! 同一函数内相同的错误消息共享冷块，正常路径不创建消息对象。
use cranelift_codegen::ir::{
    Block, InstBuilder, MemFlags, Value,
    condcodes::{FloatCC, IntCC},
    types::{F64, I64},
};
use cranelift_frontend::FunctionBuilder;
use std::collections::BTreeMap;
use velo_ir::Bin;

pub(super) type PanicBlocks = BTreeMap<&'static str, Block>;

pub(super) fn guard(
    b: &mut FunctionBuilder<'_>,
    sites: &mut PanicBlocks,
    test: Value,
    message: &'static str,
) {
    let fail = *sites.entry(message).or_insert_with(|| {
        let block = b.create_block();
        b.set_cold_block(block);
        block
    });
    let next = b.create_block();
    b.ins().brif(test, fail, &[], next, &[]);
    b.switch_to_block(next);
}

pub(super) fn binary(
    b: &mut FunctionBuilder<'_>,
    sites: &mut PanicBlocks,
    op: Bin,
    x: Value,
    y: Value,
) -> Value {
    use Bin::*;
    let (value, overflow) = match op {
        Add => b.ins().sadd_overflow(x, y),
        Sub => b.ins().ssub_overflow(x, y),
        Mul => b.ins().smul_overflow(x, y),
        UAdd => b.ins().uadd_overflow(x, y),
        USub => b.ins().usub_overflow(x, y),
        UMul => b.ins().umul_overflow(x, y),
        Div | Rem | UDiv | URem => {
            let zero = b.ins().icmp_imm(IntCC::Equal, y, 0);
            guard(b, sites, zero, "integer division by zero");
            if matches!(op, Div | Rem) {
                let min = b.ins().icmp_imm(IntCC::Equal, x, i64::MIN);
                let neg_one = b.ins().icmp_imm(IntCC::Equal, y, -1);
                let overflow = b.ins().band(min, neg_one);
                guard(b, sites, overflow, "integer overflow");
            }
            return match op {
                Div => b.ins().sdiv(x, y),
                Rem => b.ins().srem(x, y),
                UDiv => b.ins().udiv(x, y),
                URem => b.ins().urem(x, y),
                _ => unreachable!(),
            };
        }
        And => return b.ins().band(x, y),
        Or => return b.ins().bor(x, y),
        Eq | Ne | Lt | Le | Gt | Ge | Ult | Ule | Ugt | Uge => {
            let cc = match op {
                Eq => IntCC::Equal,
                Ne => IntCC::NotEqual,
                Lt => IntCC::SignedLessThan,
                Le => IntCC::SignedLessThanOrEqual,
                Gt => IntCC::SignedGreaterThan,
                Ge => IntCC::SignedGreaterThanOrEqual,
                Ult => IntCC::UnsignedLessThan,
                Ule => IntCC::UnsignedLessThanOrEqual,
                Ugt => IntCC::UnsignedGreaterThan,
                Uge => IntCC::UnsignedGreaterThanOrEqual,
                _ => unreachable!(),
            };
            let value = b.ins().icmp(cc, x, y);
            return b.ins().uextend(I64, value);
        }
        FAdd | FSub | FMul | FDiv | FEq | FNe | FLt | FLe | FGt | FGe => {
            let a = b.ins().bitcast(F64, MemFlags::new(), x);
            let c = b.ins().bitcast(F64, MemFlags::new(), y);
            let result = match op {
                FAdd => b.ins().fadd(a, c),
                FSub => b.ins().fsub(a, c),
                FMul => b.ins().fmul(a, c),
                FDiv => b.ins().fdiv(a, c),
                _ => {
                    let cc = match op {
                        FEq => FloatCC::Equal,
                        FNe => FloatCC::NotEqual,
                        FLt => FloatCC::LessThan,
                        FLe => FloatCC::LessThanOrEqual,
                        FGt => FloatCC::GreaterThan,
                        FGe => FloatCC::GreaterThanOrEqual,
                        _ => unreachable!(),
                    };
                    let value = b.ins().fcmp(cc, a, c);
                    return b.ins().uextend(I64, value);
                }
            };
            return b.ins().bitcast(I64, MemFlags::new(), result);
        }
    };
    guard(b, sites, overflow, "integer overflow");
    value
}
