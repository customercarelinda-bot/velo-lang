//! Compact, line-oriented SSA listings. Keep Debug unchanged for raw IR inspection
//! and the existing PGO fingerprint.
use crate::{Counter, Function, Op, Term, Value};
use std::fmt::{self, Display, Formatter, Write};

struct Values<'a>(&'a [Value]);

impl Display for Values<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_char('(')?;
        for (n, v) in self.0.iter().enumerate() {
            if n != 0 {
                f.write_str(", ")?;
            }
            write!(f, "%{v}")?;
        }
        f.write_char(')')
    }
}

impl Display for Function {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        for (id, b) in self.blocks.iter().enumerate() {
            let cold = if b.cold { " cold" } else { "" };
            writeln!(f, "  block{id}{}{cold}:", Values(&b.params))?;
            for i in &b.insts {
                // Match Cranelift SourceLoc's hexadecimal notation exactly.
                writeln!(f, "    @{:04x}  %{} = {}", i.id, i.id, i.op)?;
            }
            writeln!(f, "           {}", b.term)?;
        }
        Ok(())
    }
}

impl Display for Term {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Return(v) => write!(f, "return %{v}"),
            Self::Jump(dst, args) => write!(f, "jump block{dst}{}", Values(args)),
            Self::Branch(v, yes, a, no, b) => {
                write!(
                    f,
                    "branch %{v}, block{yes}{}, block{no}{}",
                    Values(a),
                    Values(b)
                )
            }
            Self::Switch {
                index,
                targets,
                default,
            } => {
                write!(f, "switch %{index}, default block{default}, [")?;
                for (i, target) in targets.iter().enumerate() {
                    if i != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "block{target}")?;
                }
                f.write_char(']')
            }
            Self::Unreachable => f.write_str("unreachable"),
        }
    }
}

impl Display for Op {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Const(n) => write!(f, "const {n}"),
            Self::Binary(op, x, y) => write!(f, "{op:?} %{x}, %{y}"),
            Self::Data(bytes) => {
                write!(f, "data [{}] b\"", bytes.len())?;
                for c in bytes.escape_ascii() {
                    f.write_char(c as char)?;
                }
                f.write_char('"')
            }
            Self::Call(name, args) => write!(f, "call {name}{}", Values(args)),
            Self::Runtime(name, args, result) => {
                write!(f, "runtime {name}{} -> {result:?}", Values(args))
            }
            Self::FuncAddr(name) => write!(f, "func_addr {name}"),
            Self::Indirect(v, args) => write!(f, "call_indirect %{v}{}", Values(args)),
            Self::Foreign(op, args) => write!(f, "extern_c {op:?}{}", Values(args)),
            Self::Stack { size, align } => write!(f, "stack {size} align {align}"),
            Self::Load(ptr, offset, width) => write!(f, "load.{width:?} [%{ptr}{offset:+}]"),
            Self::Store(ptr, offset, value, width) => {
                write!(f, "store.{width:?} [%{ptr}{offset:+}], %{value}")
            }
            Self::Retain(v) => write!(f, "retain %{v}"),
            Self::Release(v) => write!(f, "release %{v}"),
            Self::Simd(kind, op, args) => write!(f, "simd.{kind:?}.{op:?}{}", Values(args)),
            Self::Count(slot, Counter::Single) => write!(f, "count {slot}"),
            Self::Count(slot, Counter::Branch(cond)) => write!(f, "count.branch {slot}, %{cond}"),
            Self::Count(slot, Counter::Switch(index, n)) => {
                write!(f, "count.switch {slot}, %{index}, {n}")
            }
        }
    }
}
