//! Structured lowering of SSA with arbitrary edges. Forward branches can jump
//! straight to an enclosing Wasm block. Back edges carry a PC into a br_table.
//! Grouping bounds the number of nested labels even after heavy inlining.
use super::*;
use velo_ir::{BlockId, Ret, Term, Width};
use wasm_encoder::{BlockType::Empty, MemArg};

const GROUP: usize = 128;

pub(super) fn mem(offset: u64, align: u32) -> MemArg {
    MemArg {
        offset,
        align,
        memory_index: 0,
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Local(u32),
    Imm(i64),
    Stack(u32),
}

pub(super) struct Emitter<'a> {
    body: Body,
    f: &'a Function,
    symbols: &'a Symbols,
    slots: BTreeMap<Value, Slot>,
    pc: u32,
    saved_sp: Option<u32>,
    block: BlockId,
    end: BlockId,
}

pub(super) fn emit(
    f: &Function,
    symbols: &Symbols,
    frame: &Frame,
    continuation: Option<(&mut GlobalSection, &mut ExportSection)>,
) -> Result<Body, String> {
    let mut slots = BTreeMap::new();
    let mut count = 0u32;
    // Map surviving values densely. Gaps left by DCE and high next_value
    // watermarks therefore consume neither locals nor section bytes.
    for block in &f.blocks {
        for &id in &block.params {
            slots.insert(id, Slot::Local(count));
            count += 1;
        }
        for inst in &block.insts {
            let slot = match &inst.op {
                Op::Const(x) => Slot::Imm(*x),
                Op::FuncAddr(target) => Slot::Imm(i64::from(symbols.table[target])),
                Op::Data(data) => Slot::Imm(i64::from(symbols.constants[data])),
                Op::Stack { .. } => Slot::Stack(frame.slots[&inst.id]),
                Op::Retain(_) | Op::Release(_) | Op::Store(..) | Op::Runtime(_, _, Ret::Void) => {
                    Slot::Imm(0)
                }
                _ => {
                    count += 1;
                    Slot::Local(count - 1)
                }
            };
            slots.insert(inst.id, slot);
        }
    }
    let n = f.blocks.len();
    let pc = count;
    let pointers = u32::from(n > 1) + u32::from(frame.size > 0);
    let saved_sp = (frame.size > 0).then_some(pc + u32::from(n > 1));
    let locals = count - f.blocks[0].params.len() as u32;
    let body = Body::new(
        [(locals, ValType::I64), (pointers, ValType::I32)]
            .into_iter()
            .filter(|(n, _)| *n != 0)
            .collect::<Vec<_>>(),
    );
    let mut e = Emitter {
        body,
        f,
        symbols,
        slots,
        pc,
        saved_sp,
        block: 0,
        end: 0,
    };
    // Only the outermost game frame can suspend. Save the dense Wasm
    // locals, leaving the guest stack and owned objects live across RAF.
    let resume = continuation.map(|(globals, names)| {
        let flag = globals.len();
        names.export("velo_waiting", ExportKind::Global, flag);
        let mut add = |ty, expr| {
            globals.global(
                GlobalType {
                    val_type: ty,
                    mutable: true,
                    shared: false,
                },
                &expr,
            );
        };
        add(ValType::I32, ConstExpr::i32_const(0));
        for _ in 0..count {
            add(ValType::I64, ConstExpr::i64_const(0))
        }
        for _ in 0..pointers {
            add(ValType::I32, ConstExpr::i32_const(0))
        }
        e.put(I::GlobalGet(flag));
        e.put(I::If(Empty));
        for id in 0..count + pointers {
            e.put(I::GlobalGet(flag + 1 + id));
            e.put(I::LocalSet(id));
        }
        e.put(I::Else);
        flag
    });
    if let Some(old) = saved_sp {
        let limit = symbols
            .stack_base
            .checked_add(frame.size)
            .ok_or("Wasm stack frame overflow")?;
        e.put(I::GlobalGet(symbols.stack_pointer));
        e.put(I::LocalTee(old));
        e.put(I::I32Const(limit as i32));
        e.put(I::I32LtU);
        e.trap_if();
        e.put(I::LocalGet(old));
        e.put(I::I32Const(frame.size as i32));
        e.put(I::I32Sub);
        e.put(I::I32Const(-(frame.align as i32)));
        e.put(I::I32And);
        e.put(I::GlobalSet(symbols.stack_pointer));
    }
    if resume.is_some() {
        e.put(I::End);
    }
    if n > 1 {
        e.put(I::Loop(Empty));
    }
    for first in (0..n).step_by(GROUP) {
        let end = (first + GROUP).min(n);
        e.end = end;
        if n > 1 {
            let labels = (end - first) as u32;
            if end < n {
                e.put(I::Block(Empty));
            }
            for _ in first..end {
                e.put(I::Block(Empty));
            }
            e.put(I::LocalGet(pc));
            if first > 0 {
                e.put(I::I32Const(first as i32));
                e.put(I::I32Sub);
            }
            // The extra outer block skips the entire group for PCs belonging
            // to a later group. PC starts at 0 by Wasm local initialization.
            e.put(I::BrTable((0..labels).collect::<Vec<_>>().into(), labels));
        }
        for (i, block) in f.blocks[first..end].iter().enumerate() {
            e.block = first + i;
            if n > 1 {
                e.put(I::End);
            }
            let suspend =
                resume.filter(|_| block.insts.iter().any(|inst| frame_boundary(&inst.op)));
            if let Some(flag) = suspend {
                e.put(I::GlobalGet(flag));
                e.put(I::I32Eqz);
                e.put(I::If(Empty));
            }
            for inst in &block.insts {
                if let Some(flag) = suspend.filter(|_| frame_boundary(&inst.op)) {
                    if n > 1 {
                        e.put(I::I32Const(e.block as i32));
                        e.put(I::LocalSet(pc));
                    }
                    for id in 0..count + pointers {
                        e.put(I::LocalGet(id));
                        e.put(I::GlobalSet(flag + 1 + id));
                    }
                    e.put(I::I32Const(1));
                    e.put(I::GlobalSet(flag));
                    e.put(I::I64Const(0));
                    e.put(I::Return);
                    e.put(I::End);
                    e.put(I::I32Const(0));
                    e.put(I::GlobalSet(flag));
                }
                e.operation(inst.id, &inst.op)?;
            }
            e.terminate(&block.term);
        }
        if end < n {
            e.put(I::End);
        }
    }
    if n > 1 {
        e.put(I::End);
        e.put(I::Unreachable);
    }
    e.put(I::End);
    Ok(e.body)
}

impl Emitter<'_> {
    pub(super) fn put(&mut self, op: I<'_>) {
        self.body.instruction(&op);
    }
    pub(super) fn get(&mut self, id: Value) {
        match self.slots[&id] {
            Slot::Local(loc) => self.put(I::LocalGet(loc)),
            Slot::Imm(x) => self.put(I::I64Const(x)),
            Slot::Stack(offset) => {
                self.put(I::GlobalGet(self.symbols.stack_pointer));
                if offset != 0 {
                    self.put(I::I32Const(offset as i32));
                    self.put(I::I32Add);
                }
                self.put(I::I64ExtendI32U);
            }
        }
    }
    fn local(&self, id: Value) -> u32 {
        let Slot::Local(loc) = self.slots[&id] else {
            unreachable!("expected a materialized SSA value")
        };
        loc
    }
    pub(super) fn trap_if(&mut self) {
        self.put(I::If(Empty));
        self.put(I::Unreachable);
        self.put(I::End);
    }
    fn args(&mut self, values: &[Value]) {
        for &v in values {
            self.get(v);
        }
    }
    fn address(&mut self, ptr: Value, offset: i32, width: Width) -> MemArg {
        self.get(ptr);
        self.put(I::I32WrapI64);
        // Wasm static displacements are unsigned, while Velo field offsets
        // may be negative (for instance, stepping back to a record header).
        if offset < 0 {
            self.put(I::I32Const(offset));
            self.put(I::I32Add);
        }
        mem(
            offset.max(0) as u64,
            match width {
                Width::U8 => 0,
                Width::U32 => 2,
                Width::I64 => 3,
            },
        )
    }
    fn operation(&mut self, id: Value, op: &Op) -> Result<(), String> {
        match op {
            Op::Const(_) | Op::Data(_) | Op::FuncAddr(_) | Op::Stack { .. } => return Ok(()),
            Op::Count(..) => return Err("Wasm PGO counters unsupported".into()),
            Op::Foreign(..) => return Err("C ABI bindings require a native target".into()),
            Op::Binary(kind, x, y) => {
                self.binary(*kind, *x, *y, self.local(id));
                return Ok(());
            }
            Op::Call(name, args) => {
                self.args(args);
                self.put(I::Call(self.symbols.functions[name]));
            }
            Op::Runtime(name, args, ret) => {
                self.args(args);
                self.put(I::Call(self.symbols.runtime[name]));
                match ret {
                    Ret::Void => {
                        self.put(I::Drop);
                        return Ok(());
                    }
                    Ret::I32 => {
                        self.put(I::I32WrapI64);
                        self.put(I::I64ExtendI32S);
                    }
                    Ret::I64 => (),
                }
            }
            Op::Indirect(addr, args) => {
                self.args(args);
                self.get(*addr);
                self.put(I::I32WrapI64);
                self.put(I::CallIndirect {
                    type_index: self.symbols.indirect_types[&args.len()],
                    table_index: 0,
                });
            }
            Op::Load(ptr, offset, width) => {
                let arg = self.address(*ptr, *offset, *width);
                self.put(match width {
                    Width::U8 => I::I64Load8U(arg),
                    Width::U32 => I::I64Load32U(arg),
                    Width::I64 => I::I64Load(arg),
                });
            }
            Op::Store(ptr, offset, val, width) => {
                let arg = self.address(*ptr, *offset, *width);
                self.get(*val);
                self.put(match width {
                    Width::U8 => I::I64Store8(arg),
                    Width::U32 => I::I64Store32(arg),
                    Width::I64 => I::I64Store(arg),
                });
                return Ok(());
            }
            Op::Retain(v) | Op::Release(v) => {
                let sym = if matches!(op, Op::Retain(_)) {
                    "velo_arc_retain"
                } else {
                    "velo_arc_release"
                };
                self.get(*v);
                self.put(I::Call(self.symbols.runtime[sym]));
                self.put(I::Drop);
                return Ok(());
            }
            Op::Simd(kind, op, values) => self.simd(*kind, *op, values, self.local(id))?,
        }
        self.put(I::LocalSet(self.local(id)));
        Ok(())
    }

    fn direct(&self, to: BlockId) -> bool {
        self.block < to && to < self.end
    }
    fn edge(&mut self, to: BlockId, args: &[Value], nested: u32) {
        // Consume all sources before writing any destination. Loop-carried
        // swaps and longer phi cycles need no scratch slot.
        self.args(args);
        let target = &self.f.blocks[to];
        for &id in target.params.iter().rev() {
            self.put(I::LocalSet(self.local(id)));
        }
        if self.direct(to) {
            if to != self.block + 1 || nested != 0 {
                self.put(I::Br((to - self.block - 1) as u32 + nested));
            }
        } else {
            self.put(I::I32Const(to as i32));
            self.put(I::LocalSet(self.pc));
            let skip = u32::from(self.end < self.f.blocks.len());
            self.put(I::Br((self.end - self.block - 1) as u32 + skip + nested));
        }
    }

    fn terminate(&mut self, t: &Term) {
        match t {
            Term::Return(value) => {
                self.get(*value);
                if let Some(saved) = self.saved_sp {
                    self.put(I::LocalGet(saved));
                    self.put(I::GlobalSet(self.symbols.stack_pointer));
                }
                self.put(I::Return);
            }
            Term::Unreachable => self.put(I::Unreachable),
            Term::Jump(to, args) => self.edge(*to, args, 0),
            Term::Branch(cond, yes, left, no, right) => {
                self.get(*cond);
                self.put(I::I64Eqz);
                self.put(I::If(Empty));
                self.edge(*no, right, 1);
                self.put(I::End);
                self.edge(*yes, left, 0);
            }
            Term::Switch {
                index,
                targets,
                default,
            } => {
                if self.direct(*default) && targets.iter().all(|&t| self.direct(t)) {
                    // Guard the full slot before narrowing to a table index.
                    self.get(*index);
                    self.put(I::I32WrapI64);
                    self.put(I::I32Const(-1));
                    self.get(*index);
                    self.put(I::I64Const(targets.len() as i64));
                    self.put(I::I64LtU);
                    self.put(I::Select);
                    let depth = |t: usize| (t - self.block - 1) as u32;
                    let ds = targets.iter().copied().map(depth).collect::<Vec<_>>();
                    self.put(I::BrTable(ds.into(), depth(*default)));
                } else {
                    for (j, &to) in targets.iter().enumerate() {
                        self.get(*index);
                        self.put(I::I64Const(j as i64));
                        self.put(I::I64Eq);
                        self.put(I::If(Empty));
                        self.edge(to, &[], 1);
                        self.put(I::End);
                    }
                    self.edge(*default, &[], 0);
                }
            }
        }
    }
}
