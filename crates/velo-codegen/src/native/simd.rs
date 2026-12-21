//! Cranelift 0.123 的可移植定长 SIMD 寄存器是 128 位。256 位值分别发射低半和高半。
//! 只有数组边界使用 64 位语言槽，向量内部始终使用紧凑的原生通道。
mod regs;
use super::{
    Result,
    arithmetic::{PanicBlocks, guard},
    translate::Unit,
};
use cranelift_codegen::ir::{
    Endianness, InstBuilder, MemFlags, Type, Value,
    condcodes::IntCC,
    types::{F32, F32X4, F64, F64X2, I8, I8X16, I16, I16X8, I32, I32X4, I64, I64X2},
};
use cranelift_frontend::FunctionBuilder;
use cranelift_module::Module;
pub(super) use regs::{Args, Registers, declare};
use velo_ir::{Ret, SimdKind as Kind, SimdOp as Op};

fn vector_type(kind: Kind) -> Type {
    match kind {
        Kind::F64x4 => F64X2,
        Kind::F32x8 => F32X4,
        Kind::I64x4 => I64X2,
        Kind::I32x8 => I32X4,
        Kind::U8x16 => I8X16,
    }
}

fn narrow(b: &mut FunctionBuilder<'_>, kind: Kind, x: Value) -> Value {
    match kind {
        Kind::F64x4 => b.ins().bitcast(F64, MemFlags::new(), x),
        Kind::F32x8 => {
            let x = b.ins().bitcast(F64, MemFlags::new(), x);
            b.ins().fdemote(F32, x)
        }
        Kind::I64x4 => x,
        Kind::I32x8 => b.ins().ireduce(I32, x),
        Kind::U8x16 => b.ins().ireduce(I8, x),
    }
}

fn widen(b: &mut FunctionBuilder<'_>, kind: Kind, x: Value) -> Value {
    match kind {
        Kind::F64x4 => b.ins().bitcast(I64, MemFlags::new(), x),
        Kind::F32x8 => {
            let x = b.ins().fpromote(F64, x);
            b.ins().bitcast(I64, MemFlags::new(), x)
        }
        Kind::I64x4 => x,
        Kind::I32x8 => b.ins().sextend(I64, x),
        Kind::U8x16 => b.ins().uextend(I64, x),
    }
}

fn pack(
    b: &mut FunctionBuilder<'_>,
    ty: Type,
    mut value: impl FnMut(&mut FunctionBuilder<'_>, u8) -> Result<Value>,
) -> Result<Value> {
    let first = value(b, 0)?;
    let mut v = b.ins().splat(ty, first);
    for lane in 1..ty.lane_count() as u8 {
        let x = value(b, lane)?;
        v = b.ins().insertlane(v, x, lane);
    }
    Ok(v)
}

/// 从两个 128 位值选择四个 32 位元素。CLIF 的 shuffle 掩码以字节为单位。
fn shuffle32(b: &mut FunctionBuilder<'_>, ty: Type, x: Value, y: Value, lanes: [u8; 4]) -> Value {
    let bytes = lanes
        .into_iter()
        .flat_map(|i| 4 * i..4 * i + 4)
        .collect::<Vec<_>>();
    let mask = b.func.dfg.immediates.push(bytes.into());
    let flags = MemFlags::new().with_endianness(Endianness::Little);
    let x = b.ins().bitcast(I8X16, flags, x);
    let y = b.ins().bitcast(I8X16, flags, y);
    let result = b.ins().shuffle(x, y, mask);
    b.ins().bitcast(ty, flags, result)
}

/// Vec 和 Array 的元素槽宽 8 字节。64 位通道可直接成组读写，地址不要求物理对齐。
fn load_slots(b: &mut FunctionBuilder<'_>, kind: Kind, addr: Value, part: i32) -> Result<Value> {
    let ty = vector_type(kind);
    if matches!(kind, Kind::F64x4 | Kind::I64x4) {
        return Ok(b.ins().load(ty, MemFlags::new(), addr, part * 16));
    }
    if cfg!(target_endian = "little") && matches!(kind, Kind::I32x8 | Kind::F32x8) {
        let source = if kind == Kind::I32x8 { I32X4 } else { F64X2 };
        let x = b.ins().load(source, MemFlags::new(), addr, part * 32);
        let y = b.ins().load(source, MemFlags::new(), addr, part * 32 + 16);
        if kind == Kind::I32x8 {
            // 每个 i64 槽只取最低 32 位，不进行饱和窄化。
            return Ok(shuffle32(b, ty, x, y, [0, 2, 4, 6]));
        }
        let x = b.ins().fvdemote(x);
        let y = b.ins().fvdemote(y);
        return Ok(shuffle32(b, ty, x, y, [0, 1, 4, 5]));
    }
    let start = part * ty.lane_count() as i32;
    pack(b, ty, |b, i| {
        let x = b
            .ins()
            .load(I64, MemFlags::new(), addr, 8 * (start + i as i32));
        Ok(narrow(b, kind, x))
    })
}

fn store_slots(b: &mut FunctionBuilder<'_>, kind: Kind, addr: Value, part: i32, v: Value) {
    if matches!(kind, Kind::F64x4 | Kind::I64x4) {
        b.ins().store(MemFlags::new(), v, addr, part * 16);
        return;
    }
    if cfg!(target_endian = "little") && matches!(kind, Kind::I32x8 | Kind::F32x8) {
        let (lo, hi) = if kind == Kind::I32x8 {
            (b.ins().swiden_low(v), b.ins().swiden_high(v))
        } else {
            let hi = shuffle32(b, F32X4, v, v, [2, 3, 6, 7]);
            (b.ins().fvpromote_low(v), b.ins().fvpromote_low(hi))
        };
        b.ins().store(MemFlags::new(), lo, addr, part * 32);
        b.ins().store(MemFlags::new(), hi, addr, part * 32 + 16);
        return;
    }
    let lanes = vector_type(kind).lane_count() as i32;
    for i in 0..lanes {
        let x = b.ins().extractlane(v, i as u8);
        let x = widen(b, kind, x);
        b.ins()
            .store(MemFlags::new(), x, addr, (part * lanes + i) * 8);
    }
}

/// 8 位向量先无符号扩宽，两组 16 位乘法再截取低字节。掩码保证窄化不发生饱和。
fn integer_mul(b: &mut FunctionBuilder<'_>, kind: Kind, x: Value, y: Value) -> Value {
    if kind != Kind::U8x16 {
        return b.ins().imul(x, y);
    }
    let byte = b.ins().iconst(I16, 255);
    let mask = b.ins().splat(I16X8, byte);
    let xl = b.ins().uwiden_low(x);
    let yl = b.ins().uwiden_low(y);
    let xh = b.ins().uwiden_high(x);
    let yh = b.ins().uwiden_high(y);
    let lo = b.ins().imul(xl, yl);
    let hi = b.ins().imul(xh, yh);
    let lo = b.ins().band(lo, mask);
    let hi = b.ins().band(hi, mask);
    b.ins().unarrow(lo, hi)
}

fn integer_div(
    b: &mut FunctionBuilder<'_>,
    panics: &mut PanicBlocks,
    kind: Kind,
    x: Value,
    y: Value,
) -> Result<Value> {
    // Cranelift 没有整数向量除法。扩宽后逐通道除，零除走 Velo panic。
    pack(b, vector_type(kind), |b, lane| {
        let a = b.ins().extractlane(x, lane);
        let c = b.ins().extractlane(y, lane);
        let a = widen(b, kind, a);
        let c = widen(b, kind, c);
        let zero = b.ins().icmp_imm(IntCC::Equal, c, 0);
        guard(b, panics, zero, "integer division by zero");
        // 补码回绕时 MIN / -1 == MIN。将这个除数变为 1，避免硬件溢出。
        let divisor = if kind == Kind::I64x4 {
            let min = b.ins().icmp_imm(IntCC::Equal, a, i64::MIN);
            let neg = b.ins().icmp_imm(IntCC::Equal, c, -1);
            let overflow = b.ins().band(min, neg);
            let one = b.ins().iconst(I64, 1);
            b.ins().select(overflow, one, c)
        } else {
            c
        };
        let result = b.ins().sdiv(a, divisor);
        Ok(narrow(b, kind, result))
    })
}

/// 按原始标量先后次序累加，自动向量化不重排浮点规约，也不进行隐式 FMA 收缩。
fn reduce(
    b: &mut FunctionBuilder<'_>,
    kind: Kind,
    parts: &[Value],
    initial: Option<Value>,
) -> Value {
    let ty = vector_type(kind);
    let float = ty.lane_type().is_float();
    let mut sum = initial;
    for &part in parts {
        for i in 0..ty.lane_count() as u8 {
            let x = b.ins().extractlane(part, i);
            let x = if float { x } else { widen(b, kind, x) };
            sum = Some(match sum {
                None => x,
                Some(y) if float => b.ins().fadd(y, x),
                Some(y) => b.ins().iadd(y, x),
            });
        }
    }
    let sum = sum.unwrap();
    if float && initial.is_none() {
        widen(b, kind, sum)
    } else {
        sum
    }
}

/// 仅在全部原始值均可表示为 i16 时才允许选用相应的 i32 向量快路径。
fn fits_i16(b: &mut FunctionBuilder<'_>, addr: Value) -> Value {
    // 模 2^64 加偏置后，合法值恰好在 0..65536。聚合检查所有高位，
    // 极值也不经过会饱和或丢失符号信息的窄化步骤。
    let bias = b.ins().iconst(I64, 32768);
    let bias = b.ins().splat(I64X2, bias);
    let shifted = |b: &mut FunctionBuilder<'_>, offset: i32| {
        let x = b.ins().load(I64X2, MemFlags::new(), addr, offset);
        b.ins().iadd(x, bias)
    };
    let x = shifted(b, 0);
    let y = shifted(b, 16);
    let z = shifted(b, 32);
    let w = shifted(b, 48);
    let xy = b.ins().bor(x, y);
    let zw = b.ins().bor(z, w);
    let all = b.ins().bor(xy, zw);
    let high = b.ins().ushr_imm(all, 16);
    let bad = b.ins().vany_true(high);
    let ok = b.ins().icmp_imm(IntCC::Equal, bad, 0);
    b.ins().uextend(I64, ok)
}

/// A pair-wise scan is valid modulo 2^64, including when the partial
/// sum excluding the carry would have overflowed as a signed integer.
/// Check the sign bit of (previous ^ result) & (input ^ result) for
/// every *original* scalar addition, never just the final sum.
fn prefix(
    b: &mut FunctionBuilder<'_>,
    sites: &mut PanicBlocks,
    kind: Kind,
    initial: Value,
    input: Value,
    output: Option<Value>,
) -> Value {
    let ty = vector_type(kind);
    let lo = b.ins().load(ty, MemFlags::new(), input, 0);
    let hi = b.ins().load(ty, MemFlags::new(), input, 16);
    if kind == Kind::F64x4 {
        // No reassociation, including signed zero, subnormals and cancellation.
        let mut acc = narrow(b, kind, initial);
        for (i, x) in [lo, hi].into_iter().enumerate() {
            let a = b.ins().extractlane(x, 0);
            let z = b.ins().extractlane(x, 1);
            let first = b.ins().fadd(acc, a);
            acc = b.ins().fadd(first, z);
            if let Some(dst) = output {
                let pair = b.ins().splat(ty, first);
                let pair = b.ins().insertlane(pair, acc, 1);
                b.ins().store(MemFlags::new(), pair, dst, (i * 16) as i32);
            }
        }
        return widen(b, kind, acc);
    }
    let zero = b.ins().iconst(I64, 0);
    let zero = b.ins().splat(ty, zero);
    let mut carry = b.ins().splat(ty, initial);
    let mut overflow = zero;
    let mut result = [lo, hi];
    for pair in &mut result {
        let shifted = shuffle32(b, ty, zero, *pair, [0, 1, 4, 5]);
        let subtotal = b.ins().iadd(*pair, shifted);
        let sum = b.ins().iadd(carry, subtotal);
        let prev = shuffle32(b, ty, carry, sum, [0, 1, 4, 5]);
        let a = b.ins().bxor(prev, sum);
        let c = b.ins().bxor(*pair, sum);
        let both = b.ins().band(a, c);
        overflow = b.ins().bor(overflow, both);
        carry = shuffle32(b, ty, sum, sum, [2, 3, 2, 3]);
        *pair = sum;
    }
    let a = b.ins().extractlane(overflow, 0);
    let z = b.ins().extractlane(overflow, 1);
    let mask = b.ins().bor(a, z);
    let bad = b.ins().icmp_imm(IntCC::SignedLessThan, mask, 0);
    guard(b, sites, bad, "integer overflow");
    if let Some(dst) = output {
        b.ins().store(MemFlags::new(), result[0], dst, 0);
        b.ins().store(MemFlags::new(), result[1], dst, 16);
    }
    b.ins().extractlane(result[1], 1)
}

impl<M: Module> Unit<'_, M> {
    fn fused(
        &mut self,
        b: &mut FunctionBuilder<'_>,
        kind: Kind,
        x: Value,
        y: Value,
        z: Value,
    ) -> Result<Value> {
        if self.module.isa().has_native_fma() {
            return Ok(b.ins().fma(x, y, z));
        }
        // 在没有硬件 FMA 的机器上仍保证一次舍入。位模式 ABI 让 JIT 与 AOT
        // 使用同一套已注册的 Rust 运行时符号，无需从进程中查找系统数学库。
        let short = kind == Kind::F32x8;
        let name = if short {
            "velo_fma_f32"
        } else {
            "velo_fma_f64"
        };
        let bits = if short { I32 } else { I64 };
        let ty = vector_type(kind);
        pack(b, ty, |b, lane| {
            let mut argv = Vec::with_capacity(3);
            for v in [x, y, z] {
                let value = b.ins().extractlane(v, lane);
                let word = b.ins().bitcast(bits, MemFlags::new(), value);
                argv.push(if short {
                    b.ins().uextend(I64, word)
                } else {
                    word
                });
            }
            let result = self.runtime(b, name, argv, Ret::I64)?;
            let result = if short {
                b.ins().ireduce(I32, result)
            } else {
                result
            };
            Ok(b.ins().bitcast(ty.lane_type(), MemFlags::new(), result))
        })
    }

    pub(super) fn simd(
        &mut self,
        b: &mut FunctionBuilder<'_>,
        panics: &mut PanicBlocks,
        kind: Kind,
        op: Op,
        args: Args<'_>,
    ) -> Result<Option<Value>> {
        if args.ids.len() != op.arity()
            || (op == Op::Dot && kind != Kind::F64x4)
            || matches!(op, Op::Scan | Op::Accumulate) && !matches!(kind, Kind::F64x4 | Kind::I64x4)
            || (op == Op::FitsI16 && kind != Kind::I32x8)
        {
            return Err(format!("invalid SIMD instruction {kind:?} {op:?}"));
        }
        if op == Op::FitsI16 {
            return Ok(Some(fits_i16(b, args.scalar(0))));
        }
        if matches!(op, Op::Scan | Op::Accumulate) {
            return Ok(Some(prefix(
                b,
                panics,
                kind,
                args.scalar(0),
                args.scalar(1),
                (op == Op::Scan).then(|| args.scalar(2)),
            )));
        }
        let ty = vector_type(kind);
        let float = ty.lane_type().is_float();
        // 先读完全部输入再写回，保持源和目的地址相同或重叠时的值语义。
        let mut result = Vec::with_capacity(2);
        for part in 0..(kind.bytes() / 16) as i32 {
            let get = |b: &mut FunctionBuilder<'_>, i: usize| match args.reg(i) {
                Some(vars) => b.use_var(vars[part as usize]),
                None => b.ins().load(ty, MemFlags::new(), args.scalar(i), part * 16),
            };
            let v = match op {
                Op::FitsI16 => unreachable!(),
                Op::Load => load_slots(b, kind, args.scalar(1), part)?,
                Op::Store | Op::Copy => get(b, 1),
                Op::ReduceSum => get(b, 0),
                Op::Splat => {
                    let x = narrow(b, kind, args.scalar(1));
                    b.ins().splat(ty, x)
                }
                _ => {
                    let x = get(b, 1);
                    let y = get(b, 2);
                    match op {
                        Op::Add if float => b.ins().fadd(x, y),
                        Op::Add => b.ins().iadd(x, y),
                        Op::Sub if float => b.ins().fsub(x, y),
                        Op::Sub => b.ins().isub(x, y),
                        Op::Mul | Op::Dot if float => b.ins().fmul(x, y),
                        Op::Mul => integer_mul(b, kind, x, y),
                        Op::Div if float => b.ins().fdiv(x, y),
                        Op::Div => integer_div(b, panics, kind, x, y)?,
                        Op::Fma => {
                            let z = get(b, 3);
                            if float {
                                self.fused(b, kind, x, y, z)?
                            } else {
                                let product = integer_mul(b, kind, x, y);
                                b.ins().iadd(product, z)
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            };
            result.push(v);
        }
        if matches!(op, Op::ReduceSum | Op::Dot) {
            let init = (op == Op::Dot).then(|| {
                args.fp
                    .get(&args.ids[0])
                    .copied()
                    .unwrap_or_else(|| narrow(b, kind, args.scalar(0)))
            });
            return Ok(Some(reduce(b, kind, &result, init)));
        }
        if let Some(vars) = args.reg(0) {
            for (&var, v) in vars.iter().zip(result) {
                b.def_var(var, v);
            }
            return Ok(None);
        }
        let address = args.scalar(0);
        for (i, v) in result.into_iter().enumerate() {
            if op == Op::Store {
                store_slots(b, kind, address, i as i32, v);
            } else {
                b.ins().store(MemFlags::new(), v, address, i as i32 * 16);
            }
        }
        Ok(Some(address))
    }
}
