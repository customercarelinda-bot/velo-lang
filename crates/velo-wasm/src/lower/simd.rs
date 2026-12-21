//! Scalar expansion of packed vector IR keeps modules runnable on core
//! WebAssembly engines without the optional SIMD extension. Load all lanes
//! before storing any result so in-place operations preserve overlapping inputs.
use super::{
    I, Value,
    function::{Emitter, mem},
};
use velo_ir::{SimdKind as Kind, SimdOp as Op};

impl Emitter<'_> {
    fn lane(&mut self, ty: Kind, base: Value, i: u64) {
        self.get(base);
        self.put(I::I32WrapI64);
        self.put(match ty {
            Kind::F64x4 => I::F64Load(mem(i * 8, 3)),
            Kind::F32x8 => I::F32Load(mem(i * 4, 2)),
            Kind::I64x4 => I::I64Load(mem(i * 8, 3)),
            Kind::I32x8 => I::I64Load32S(mem(i * 4, 2)),
            Kind::U8x16 => I::I64Load8U(mem(i, 0)),
        });
    }
    fn as_word(&mut self, ty: Kind) {
        if ty == Kind::F32x8 {
            self.put(I::F64PromoteF32);
        }
        if matches!(ty, Kind::F64x4 | Kind::F32x8) {
            self.put(I::I64ReinterpretF64);
        }
    }
    pub(super) fn simd(
        &mut self,
        ty: Kind,
        op: Op,
        args: &[Value],
        dst: u32,
    ) -> Result<(), String> {
        use Kind::*;
        let n = ty.lanes() as u64;
        let plus = || match ty {
            F64x4 => I::F64Add,
            F32x8 => I::F32Add,
            _ => I::I64Add,
        };
        if matches!(op, Op::Scan | Op::Accumulate) {
            // The result local carries the prefix while this instruction runs.
            self.get(args[0]);
            self.put(I::LocalSet(dst));
            for i in 0..n {
                self.put(I::LocalGet(dst));
                if ty == F64x4 {
                    self.put(I::F64ReinterpretI64);
                    self.lane(ty, args[1], i);
                    self.put(I::F64Add);
                    self.put(I::I64ReinterpretF64);
                } else {
                    // Keep the previous value on the stack. For checked signed
                    // addition, (sum < previous) must equal (input < 0).
                    self.put(I::LocalGet(dst));
                    self.lane(ty, args[1], i);
                    self.put(I::I64Add);
                    self.put(I::LocalTee(dst));
                    self.put(I::I64GtS);
                    self.lane(ty, args[1], i);
                    self.put(I::I64Const(0));
                    self.put(I::I64LtS);
                    self.put(I::I32Ne);
                    self.trap_if();
                    self.put(I::LocalGet(dst));
                }
                self.put(I::LocalSet(dst));
                if op == Op::Scan {
                    self.get(args[2]);
                    self.put(I::I32WrapI64);
                    self.put(I::LocalGet(dst));
                    self.put(I::I64Store(mem(i * 8, 3)));
                }
            }
            self.put(I::LocalGet(dst));
        } else if op == Op::FitsI16 {
            for i in 0..n {
                self.lane(I64x4, args[0], i);
                self.put(I::I64Const(32768));
                self.put(I::I64Add);
                if i != 0 {
                    self.put(I::I64Or);
                }
            }
            self.put(I::I64Const(65536));
            self.put(I::I64LtU);
            self.put(I::I64ExtendI32U);
        } else if op == Op::Dot {
            self.get(args[0]);
            self.put(I::F64ReinterpretI64);
            for i in 0..n {
                self.lane(ty, args[1], i);
                self.lane(ty, args[2], i);
                self.put(I::F64Mul);
                self.put(I::F64Add);
            }
            self.as_word(ty);
        } else if op == Op::ReduceSum {
            for i in 0..n {
                self.lane(ty, args[0], i);
                if i != 0 {
                    self.put(plus());
                }
            }
            self.as_word(ty);
        } else {
            for i in 0..n {
                self.get(args[0]);
                self.put(I::I32WrapI64);
                match op {
                    Op::Load | Op::Splat => {
                        if op == Op::Splat {
                            self.get(args[1]);
                        } else {
                            self.lane(I64x4, args[1], i);
                        }
                        if matches!(ty, F64x4 | F32x8) {
                            self.put(I::F64ReinterpretI64);
                        }
                        if ty == F32x8 {
                            self.put(I::F32DemoteF64);
                        }
                    }
                    Op::Store | Op::Copy => {
                        self.lane(ty, args[1], i);
                        if op == Op::Store {
                            self.as_word(ty);
                        }
                    }
                    _ => {
                        self.lane(ty, args[1], i);
                        self.lane(ty, args[2], i);
                        match op {
                            Op::Add => self.put(plus()),
                            Op::Sub => self.put(match ty {
                                F64x4 => I::F64Sub,
                                F32x8 => I::F32Sub,
                                _ => I::I64Sub,
                            }),
                            Op::Mul => self.put(match ty {
                                F64x4 => I::F64Mul,
                                F32x8 => I::F32Mul,
                                _ => I::I64Mul,
                            }),
                            Op::Div if ty == F64x4 => self.put(I::F64Div),
                            Op::Div if ty == F32x8 => self.put(I::F32Div),
                            Op::Div => {
                                // Vector integer division wraps MIN/-1 and traps on zero.
                                if ty == I64x4 {
                                    self.put(I::I64Const(1));
                                    self.lane(ty, args[1], i);
                                    self.put(I::I64Const(i64::MIN));
                                    self.put(I::I64Ne);
                                    self.lane(ty, args[2], i);
                                    self.put(I::I64Const(-1));
                                    self.put(I::I64Ne);
                                    self.put(I::I32Or);
                                    self.put(I::Select);
                                }
                                self.put(I::I64DivS);
                            }
                            Op::Fma if matches!(ty, F64x4 | F32x8) => {
                                return Err("Wasm core lacks correctly rounded vector fma".into());
                            }
                            Op::Fma => {
                                self.put(I::I64Mul);
                                self.lane(ty, args[3], i);
                                self.put(I::I64Add);
                            }
                            _ => unreachable!(),
                        }
                    }
                }
            }
            for i in (0..n).rev() {
                self.put(match if op == Op::Store { I64x4 } else { ty } {
                    F64x4 => I::F64Store(mem(i * 8, 3)),
                    F32x8 => I::F32Store(mem(i * 4, 2)),
                    I64x4 => I::I64Store(mem(i * 8, 3)),
                    I32x8 => I::I64Store32(mem(i * 4, 2)),
                    U8x16 => I::I64Store8(mem(i, 0)),
                });
            }
            self.get(args[0]);
        }
        Ok(())
    }
}
