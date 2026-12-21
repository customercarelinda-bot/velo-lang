use super::{I, Value, function::Emitter};
use velo_ir::Bin;
use wasm_encoder::BlockType::Empty;

impl Emitter<'_> {
    pub(super) fn binary(&mut self, op: Bin, x: Value, y: Value, dst: u32) {
        use Bin::*;
        // In WebAssembly rem_s(MIN,-1) is zero. Velo checks the same
        // exceptional pair for both signed division and signed remainder.
        if op == Rem {
            self.get(x);
            self.put(I::I64Const(i64::MIN));
            self.put(I::I64Eq);
            self.get(y);
            self.put(I::I64Const(-1));
            self.put(I::I64Eq);
            self.put(I::I32And);
            self.trap_if();
        }
        let float = matches!(
            op,
            FAdd | FSub | FMul | FDiv | FEq | FNe | FLt | FLe | FGt | FGe
        );
        for v in [x, y] {
            self.get(v);
            if float {
                self.put(I::F64ReinterpretI64);
            }
        }
        self.put(match op {
            Add | UAdd => I::I64Add,
            Sub | USub => I::I64Sub,
            Mul | UMul => I::I64Mul,
            Div => I::I64DivS,
            Rem => I::I64RemS,
            UDiv => I::I64DivU,
            URem => I::I64RemU,
            And => I::I64And,
            Or => I::I64Or,
            Eq => I::I64Eq,
            Ne => I::I64Ne,
            Lt => I::I64LtS,
            Le => I::I64LeS,
            Gt => I::I64GtS,
            Ge => I::I64GeS,
            Ult => I::I64LtU,
            Ule => I::I64LeU,
            Ugt => I::I64GtU,
            Uge => I::I64GeU,
            FAdd => I::F64Add,
            FSub => I::F64Sub,
            FMul => I::F64Mul,
            FDiv => I::F64Div,
            FEq => I::F64Eq,
            FNe => I::F64Ne,
            FLt => I::F64Lt,
            FLe => I::F64Le,
            FGt => I::F64Gt,
            FGe => I::F64Ge,
        });
        match op {
            Eq | Ne | Lt | Le | Gt | Ge | Ult | Ule | Ugt | Uge | FEq | FNe | FLt | FLe | FGt
            | FGe => self.put(I::I64ExtendI32U),
            FAdd | FSub | FMul | FDiv => self.put(I::I64ReinterpretF64),
            _ => (),
        }
        self.put(I::LocalSet(dst));
        // Arithmetic on Velo words is checked. The corresponding Wasm
        // add/sub/mul operations wrap, so check for lost bits explicitly.
        match op {
            Add | Sub => {
                self.get(x);
                self.put(I::LocalGet(dst));
                self.put(I::I64Xor);
                self.get(y);
                if op == Add {
                    self.put(I::LocalGet(dst));
                } else {
                    self.get(x);
                }
                self.put(I::I64Xor);
                self.put(I::I64And);
                self.put(I::I64Const(0));
                self.put(I::I64LtS);
                self.trap_if();
            }
            UAdd | USub => {
                if op == UAdd {
                    self.put(I::LocalGet(dst));
                    self.get(x);
                } else {
                    self.get(x);
                    self.get(y);
                }
                self.put(I::I64LtU);
                self.trap_if();
            }
            Mul | UMul => {
                self.get(x);
                self.put(I::I64Const(0));
                self.put(I::I64Ne);
                self.put(I::If(Empty));
                self.put(I::LocalGet(dst));
                self.get(x);
                self.put(if op == Mul { I::I64DivS } else { I::I64DivU });
                self.get(y);
                self.put(I::I64Ne);
                self.trap_if();
                self.put(I::End);
            }
            _ => (),
        }
    }
}
