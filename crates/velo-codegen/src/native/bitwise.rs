//! Exact 64-bit std.math primitives. No CPU feature is assumed here.
use super::arithmetic::{PanicBlocks, guard};
use cranelift_codegen::ir::{InstBuilder, Value, condcodes::IntCC};
use cranelift_frontend::FunctionBuilder;

pub(super) enum BitOp {
    And,
    Or,
    Xor,
    Not,
    Shl,
    Shr,
    Popcount,
    Clz,
    Ctz,
}

impl BitOp {
    pub(super) fn from_symbol(name: &str) -> Option<Self> {
        Some(match name.strip_prefix("velo_std_")? {
            "bit_and" => Self::And,
            "bit_or" => Self::Or,
            "bit_xor" => Self::Xor,
            "bit_not" => Self::Not,
            "shl" => Self::Shl,
            "shr" => Self::Shr,
            "popcount" => Self::Popcount,
            "clz" => Self::Clz,
            "ctz" => Self::Ctz,
            _ => return None,
        })
    }

    /// The caller validates the runtime ABI before indexing the operands.
    pub(super) fn emit(
        self,
        b: &mut FunctionBuilder<'_>,
        panics: &mut PanicBlocks,
        args: &[Value],
        valid_shift: bool,
    ) -> Value {
        let x = args[0];
        match self {
            Self::And => b.ins().band(x, args[1]),
            Self::Or => b.ins().bor(x, args[1]),
            Self::Xor => b.ins().bxor(x, args[1]),
            Self::Not => b.ins().bnot(x),
            Self::Popcount => b.ins().popcnt(x),
            Self::Clz => b.ins().clz(x),
            Self::Ctz => b.ins().ctz(x),
            Self::Shl | Self::Shr => {
                // Cranelift masks out-of-range counts. Velo must reject both
                // negative and oversized counts via the original velo_panic.
                let n = args[1];
                if !valid_shift {
                    let invalid = b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, n, 64);
                    guard(b, panics, invalid, "shift count must be in 0..64");
                }
                if matches!(self, Self::Shl) {
                    b.ins().ishl(x, n)
                } else {
                    b.ins().sshr(x, n)
                }
            }
        }
    }
}
