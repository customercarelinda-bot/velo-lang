//! Cranelift's native call convention plus the aggregate classification that
//! precedes it in a C frontend. SSA words carry IEEE f64 bits, including when
//! the corresponding C value is a float.
use super::Result;
use cranelift_codegen::{
    ir::{
        AbiParam, ArgumentPurpose, InstBuilder, MemFlags, StackSlotData, StackSlotKind, Type,
        Value, types::*,
    },
    isa::CallConv,
};
use cranelift_frontend::FunctionBuilder;
use cranelift_module::Module;
use velo_ir::{COp, CScalar as S, CType};

fn scalar(k: S) -> Type {
    match k {
        S::I8 | S::U8 => I8,
        S::I16 | S::U16 => I16,
        S::I32 | S::U32 => I32,
        S::I64 | S::U64 => I64,
        S::F32 => F32,
        S::F64 => F64,
    }
}
fn param(k: S) -> AbiParam {
    let abi = AbiParam::new(scalar(k));
    match k {
        S::I8 | S::I16 => abi.sext(),
        S::U8 | S::U16 => abi.uext(),
        _ => abi,
    }
}
fn narrow(b: &mut FunctionBuilder<'_>, x: Value, k: S) -> Value {
    match k {
        S::F32 | S::F64 => {
            let d = b.ins().bitcast(F64, MemFlags::new(), x);
            if k == S::F32 {
                b.ins().fdemote(F32, d)
            } else {
                d
            }
        }
        S::I64 | S::U64 => x,
        _ => b.ins().ireduce(scalar(k), x),
    }
}
fn widen(b: &mut FunctionBuilder<'_>, x: Value, k: S) -> Value {
    match k {
        S::F32 | S::F64 => {
            let d = if k == S::F32 {
                b.ins().fpromote(F64, x)
            } else {
                x
            };
            b.ins().bitcast(I64, MemFlags::new(), d)
        }
        S::I64 | S::U64 => x,
        S::I8 | S::I16 | S::I32 => b.ins().sextend(I64, x),
        _ => b.ins().uextend(I64, x),
    }
}

#[derive(Clone, Copy)]
struct Part {
    at: u32,
    len: u32,
    ty: Type,
}
impl Part {
    // Non-power-of-two records must not read past the last accessible byte.
    fn load(self, b: &mut FunctionBuilder<'_>, p: Value) -> Value {
        if self.len == self.ty.bytes() {
            return b.ins().load(self.ty, MemFlags::new(), p, self.at as i32);
        }
        let mut x = b.ins().iconst(I64, 0);
        for i in (0..self.len).rev() {
            let byte = b
                .ins()
                .uload8(I64, MemFlags::new(), p, (self.at + i) as i32);
            let high = b.ins().ishl_imm(x, 8);
            x = b.ins().bor(high, byte);
        }
        x
    }
    fn store(self, b: &mut FunctionBuilder<'_>, p: Value, mut x: Value) {
        if self.len == self.ty.bytes() {
            b.ins().store(MemFlags::new(), x, p, self.at as i32);
        } else {
            for i in 0..self.len {
                b.ins().istore8(MemFlags::new(), x, p, (self.at + i) as i32);
                x = b.ins().ushr_imm(x, 8);
            }
        }
    }
}
/// None means MEMORY in SysV, indirect passing in Win64 and AAPCS64.
fn parts(cc: CallConv, arm: bool, size: u32, fields: &[(u32, S)]) -> Option<Vec<Part>> {
    if cc == CallConv::WindowsFastcall {
        if !matches!(size, 1 | 2 | 4 | 8) {
            return None;
        }
        return Some(vec![Part {
            at: 0,
            len: size,
            ty: Type::int((size * 8) as u16)?,
        }]);
    }
    if arm && (1..=4).contains(&fields.len()) {
        let first = fields[0].1;
        if matches!(first, S::F32 | S::F64) && fields.iter().all(|(_, k)| *k == first) {
            return Some(
                fields
                    .iter()
                    .map(|&(at, k)| Part {
                        at,
                        len: k.bytes(),
                        ty: scalar(k),
                    })
                    .collect(),
            );
        }
    }
    if size > 16 {
        return None;
    }
    Some(
        (0..size)
            .step_by(8)
            .map(|at| {
                let len = (size - at).min(8);
                let float = !arm
                    && fields
                        .iter()
                        .filter(|(p, _)| *p >= at && *p < at + len)
                        .all(|(_, k)| matches!(k, S::F32 | S::F64));
                let ty = match (float, len) {
                    (true, 4) => F32,
                    (true, 8) => F64,
                    _ => I64,
                };
                Part { at, len, ty }
            })
            .collect(),
    )
}

pub(super) fn emit<M: Module>(
    module: &M,
    b: &mut FunctionBuilder<'_>,
    op: &COp,
    xs: &[Value],
) -> Result<Value> {
    let (params, result) = match (op, xs) {
        (COp::Read(k, at), [p]) => {
            let x = b.ins().load(scalar(*k), MemFlags::new(), *p, *at);
            return Ok(widen(b, x, *k));
        }
        (COp::Write(k, at), [p, x]) => {
            let x = narrow(b, *x, *k);
            b.ins().store(MemFlags::new(), x, *p, *at);
            return Ok(b.ins().iconst(I64, 0));
        }
        (COp::Call { params, result }, _)
            if xs.len()
                == 1 + params.len() + usize::from(matches!(result, CType::Record { .. })) =>
        {
            (params, result)
        }
        _ => return Err("invalid native ABI operands".into()),
    };
    let mut sig = module.make_signature();
    let cc = sig.call_conv;
    let arm = matches!(
        module.isa().triple().architecture,
        target_lexicon::Architecture::Aarch64(_)
    );
    let sysv = !arm && cc != CallConv::WindowsFastcall;
    let mut actual = Vec::new();
    let mut returns = vec![];
    let dst = xs[xs.len() - 1];
    match result {
        CType::Void => {}
        CType::Scalar(k) => sig.returns.push(param(*k)),
        CType::Record { size, fields } => {
            if let Some(chunks) = parts(cc, arm, *size, fields) {
                sig.returns
                    .extend(chunks.iter().map(|p| AbiParam::new(p.ty)));
                returns = chunks;
            } else {
                sig.params
                    .push(AbiParam::special(I64, ArgumentPurpose::StructReturn));
                actual.push(dst);
            }
        }
    }
    let mut gpr = usize::from(!actual.is_empty() && !arm);
    let mut fp = 0;
    for (arg, &x) in params.iter().zip(&xs[1..]) {
        match arg {
            CType::Void => return Err("void is not a C parameter".into()),
            CType::Scalar(k) => {
                if scalar(*k).is_float() {
                    fp += 1;
                } else {
                    gpr += 1;
                }
                sig.params.push(param(*k));
                actual.push(narrow(b, x, *k));
            }
            CType::Record { size, fields } => {
                let mut chunks = parts(cc, arm, *size, fields);
                if let Some(ref parts) = chunks {
                    let floats = parts.iter().filter(|p| p.ty.is_float()).count();
                    let ints = parts.len() - floats;
                    // SysV spills the entire argument if either class overflows.
                    if sysv && ((ints > 0 && gpr + ints > 6) || (floats > 0 && fp + floats > 8)) {
                        chunks = None;
                    } else if arm
                        && ((ints > 1 && gpr < 8 && gpr + ints > 8)
                            || (floats > 1 && fp < 8 && fp + floats > 8))
                    {
                        return Err("C aggregate straddles the AArch64 register limit; pass the record by ref".into());
                    } else {
                        gpr += ints;
                        fp += floats;
                    }
                }
                if let Some(parts) = chunks {
                    for part in parts {
                        sig.params.push(AbiParam::new(part.ty));
                        actual.push(part.load(b, x));
                    }
                } else {
                    // A private aligned copy prevents a by-value argument from
                    // aliasing its Velo source. SysV needs a padded stack slot.
                    let n = size.checked_add(7).ok_or("C record size overflow")? & !7;
                    let slot = b.create_sized_stack_slot(StackSlotData::new(
                        StackSlotKind::ExplicitSlot,
                        n,
                        4,
                    ));
                    let p = b.ins().stack_addr(I64, slot, 0);
                    if n > *size {
                        let zero = b.ins().iconst(I64, 0);
                        b.ins().store(MemFlags::new(), zero, p, (n - 8) as i32);
                    }
                    b.emit_small_memory_copy(
                        module.target_config(),
                        p,
                        x,
                        u64::from(*size),
                        8,
                        1,
                        true,
                        MemFlags::new(),
                    );
                    sig.params.push(if sysv {
                        AbiParam::special(I64, ArgumentPurpose::StructArgument(n))
                    } else {
                        gpr += 1;
                        AbiParam::new(I64)
                    });
                    actual.push(p);
                }
            }
        }
    }
    let signature = b.import_signature(sig);
    let call = b.ins().call_indirect(signature, xs[0], &actual);
    let out = b.inst_results(call).to_vec();
    if let CType::Scalar(k) = result {
        return Ok(widen(b, out[0], *k));
    }
    for (part, x) in returns.into_iter().zip(out) {
        part.store(b, dst, x);
    }
    Ok(b.ins().iconst(I64, 0))
}
