use super::{
    Result, abi,
    arithmetic::{self, PanicBlocks},
    describe, signature, simd,
};
use cranelift_codegen::ir::{
    Block, BlockArg, FuncRef, GlobalValue, InstBuilder, JumpTableData, MemFlags, Signature,
    StackSlotData, StackSlotKind, TrapCode, Type, Value,
    condcodes::IntCC,
    types::{F64, I8, I32, I64},
};
use cranelift_frontend::FunctionBuilder;
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use std::collections::{BTreeMap, BTreeSet};
use velo_ir::{BlockId, Function, Op, Ret, Term, Value as Id, Width};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Host,
    CompactLinux,
    // A supplied sysroot can use either representation. Ask its runtime.
    External,
}

pub(super) struct Unit<'a, M> {
    pub module: &'a mut M,
    pub track_values: bool,
    pub layout: Layout,
    pub counters: Option<super::profile::Table>,
    pub location: Option<DataId>,
    pub functions: &'a BTreeMap<&'a str, FuncId>,
    pub imports: &'a mut BTreeMap<String, (FuncId, Signature)>,
    pub names: &'a BTreeSet<&'static str>,
    pub data: &'a mut BTreeMap<Vec<u8>, DataId>,
    // CLIF 的导入和签名每个函数只建一次，高频 ARC 操作共享同一个 FuncRef。
    pub refs: BTreeMap<u32, FuncRef>,
    pub globals: BTreeMap<u32, GlobalValue>,
}

#[derive(Default)]
struct State {
    integers: velo_opt::loops::IntegerFacts,
    values: BTreeMap<Id, Value>,
    // Preserve ordered f64 dot-product carries in the FP register file.
    // Other users, including the Velo ABI, still see the original bits.
    float: BTreeMap<Id, Value>,
    fp_params: BTreeSet<Id>,
    panics: PanicBlocks,
    stack_bytes: u64,
    vectors: simd::Registers,
}

fn width_type(width: Width) -> Type {
    match width {
        Width::U8 => I8,
        Width::U32 => I32,
        Width::I64 => I64,
    }
}

impl<M: Module> Unit<'_, M> {
    pub(super) fn translate(
        &mut self,
        mut b: FunctionBuilder<'_>,
        f: &Function,
        frame: Option<&velo_rt::Frame>,
    ) -> Result<BTreeMap<Id, cranelift_codegen::ir::StackSlot>> {
        let mut slots = BTreeMap::new();
        // Use a fixed base. Optimizations can reorder SSA IDs, so the first
        // instruction may have a larger ID than a later one.
        if self.track_values {
            b.func
                .params
                .ensure_base_srcloc(cranelift_codegen::ir::SourceLoc::new(0));
        }
        let mut state = State {
            integers: velo_opt::loops::integer_facts(f),
            vectors: simd::declare(&mut b, f),
            fp_params: f
                .blocks
                .iter()
                .flat_map(|bb| &bb.insts)
                .filter_map(|i| match &i.op {
                    Op::Simd(_, velo_ir::SimdOp::Dot, args) => args.first().copied(),
                    _ => None,
                })
                .filter(|x| !f.blocks[0].params.contains(x))
                .collect(),
            ..Default::default()
        };
        let cfg = velo_opt::analysis::Cfg::new(f);
        let dom = velo_opt::analysis::Dominators::new(&cfg);
        let loops = velo_opt::analysis::LoopInfo::new(&cfg, &dom);
        let fixed = if self.layout == Layout::Host {
            velo_opt::loops::fixed_word_buffers(f, &cfg, &dom)
        } else {
            BTreeMap::new()
        };
        let mut views = BTreeMap::new();
        let direct = if self.layout == Layout::External {
            Default::default()
        } else {
            velo_opt::loops::proven_word_accesses(f)
        };
        let blocks: Vec<Block> = f
            .blocks
            .iter()
            .map(|bb| {
                let block = b.create_block();
                if bb.cold || matches!(bb.term, Term::Unreachable) {
                    b.set_cold_block(block);
                }
                for id in &bb.params {
                    if state.fp_params.contains(id) {
                        state.float.insert(*id, b.append_block_param(block, F64));
                    } else {
                        state.values.insert(*id, b.append_block_param(block, I64));
                    }
                }
                block
            })
            .collect();

        // SSA 定义支配所有使用点。用显式栈按深度优先序处理可达块，
        // 支配者必先于使用块被发现，不依赖前端分配的块编号。
        let mut pending = vec![0];
        let mut seen = vec![false; blocks.len()];
        while let Some(index) = pending.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            let bb = &f.blocks[index];
            b.switch_to_block(blocks[index]);
            if let Some(&owner) = fixed.get(&index) {
                // Only borrow after the allocation succeeded. No reachable
                // mutation can change this header while its slots are live.
                let obj = state.values[&owner];
                let data = b.ins().load(I64, MemFlags::new(), obj, velo_rt::WORDS_BASE);
                let count = b.ins().load(I64, MemFlags::new(), obj, velo_rt::WORDS_LEN);
                views.insert(owner, (data, count));
            }
            for id in &bb.params {
                if let Some(&fp) = state.float.get(id) {
                    state
                        .values
                        .insert(*id, b.ins().bitcast(I64, MemFlags::new(), fp));
                }
            }
            if let (0, Some(frame)) = (index, frame) {
                let function = self.data_address(&mut b, frame.function.as_bytes())?;
                let fn_len = b.ins().iconst(I64, frame.function.len() as i64);
                let file = self.data_address(&mut b, frame.file.as_bytes())?;
                let file_len = b.ins().iconst(I64, frame.file.len() as i64);
                // 增量编译时把行列号放入可重定位的常量区。上方的编辑
                // 只需更新这八个字节，不用重新生成当前函数的机器码。
                let (line, column) = if let Some(id) = self.location {
                    let data = self.module.declare_data_in_func(id, b.func);
                    let ptr = b.ins().global_value(I64, data);
                    let line = b.ins().load(I32, MemFlags::new(), ptr, 0);
                    let col = b.ins().load(I32, MemFlags::new(), ptr, 4);
                    (b.ins().uextend(I64, line), b.ins().uextend(I64, col))
                } else {
                    (
                        b.ins().iconst(I64, i64::from(frame.line)),
                        b.ins().iconst(I64, i64::from(frame.column)),
                    )
                };
                self.runtime(
                    &mut b,
                    "velo_frame_push",
                    vec![function, fn_len, file, file_len, line, column],
                    Ret::I32,
                )?;
            }
            for inst in &bb.insts {
                if state.vectors.contains_key(&inst.id) {
                    continue;
                }
                if self.track_values {
                    b.set_srcloc(cranelift_codegen::ir::SourceLoc::new(inst.id));
                    if matches!(inst.op, Op::Stack { .. }) {
                        slots.insert(inst.id, b.func.sized_stack_slots.next_key());
                    }
                }
                if let Op::Runtime(name, args, ret) = &inst.op {
                    // A live vector has the same data/length prefix on the
                    // heap and in a region. Compact ELF has a separate ABI.
                    let (ptr, len) = if self.layout == Layout::CompactLinux {
                        (0, 8)
                    } else {
                        (velo_rt::WORDS_BASE, velo_rt::WORDS_LEN)
                    };
                    if self.layout != Layout::External
                        && matches!(name.as_str(), "velo_words_len" | "velo_words_data")
                    {
                        abi::validate(name, args.len(), *ret)?;
                        let data = name == "velo_words_data";
                        let n = views
                            .get(&args[0])
                            .map(|v| if data { v.0 } else { v.1 })
                            .unwrap_or_else(|| {
                                b.ins().load(
                                    I64,
                                    MemFlags::new(),
                                    state.values[&args[0]],
                                    if data { ptr } else { len },
                                )
                            });
                        state.values.insert(inst.id, n);
                        continue;
                    }
                    let view = args.first().and_then(|id| views.get(id)).copied();
                    let proven = direct.contains(&inst.id);
                    if proven
                        || view.is_some()
                            && matches!(
                                name.as_str(),
                                "velo_words_get" | "velo_words_set" | "velo_unique_words_set"
                            )
                    {
                        abi::validate(name, args.len(), *ret)?;
                        let data = view.map(|v| v.0).unwrap_or_else(|| {
                            b.ins()
                                .load(I64, MemFlags::new(), state.values[&args[0]], ptr)
                        });
                        // Even --unchecked-bounds only drops the language's
                        // explicit guard. Preserve the runtime's error result
                        // for an invalid dynamic subscript on the cold path.
                        let slow = if let (false, Some((_, count))) = (proven, view) {
                            let hit = b.create_block();
                            let miss = b.create_block();
                            let join = b.create_block();
                            b.set_cold_block(miss);
                            b.append_block_param(join, I64);
                            let ok = b.ins().icmp(
                                IntCC::UnsignedLessThan,
                                state.values[&args[1]],
                                count,
                            );
                            b.ins().brif(ok, hit, &[], miss, &[]);
                            b.switch_to_block(hit);
                            Some((miss, join))
                        } else {
                            None
                        };
                        let offset = b.ins().ishl_imm(state.values[&args[1]], 3);
                        let addr = b.ins().iadd(data, offset);
                        let value = if name == "velo_words_get" {
                            b.ins().load(I64, MemFlags::new(), addr, 0)
                        } else {
                            b.ins()
                                .store(MemFlags::new(), state.values[&args[2]], addr, 0);
                            b.ins().iconst(I64, 0)
                        };
                        let value = if let Some((miss, join)) = slow {
                            b.ins().jump(join, &[value.into()]);
                            b.switch_to_block(miss);
                            let args = args.iter().map(|id| state.values[id]).collect();
                            let result = self.runtime(&mut b, name, args, *ret)?;
                            b.ins().jump(join, &[result.into()]);
                            b.switch_to_block(join);
                            b.block_params(join)[0]
                        } else {
                            value
                        };
                        state.values.insert(inst.id, value);
                        continue;
                    }
                }
                if let Some(value) = self.op(&mut b, &mut state, &inst.op)? {
                    let value = if matches!(inst.op, Op::Simd(_, velo_ir::SimdOp::Dot, _)) {
                        state.float.insert(inst.id, value);
                        b.ins().bitcast(I64, MemFlags::new(), value)
                    } else {
                        value
                    };
                    state.values.insert(inst.id, value);
                }
            }
            if self.track_values {
                b.set_srcloc(Default::default());
            }
            if frame.is_some() && matches!(bb.term, Term::Return(_)) {
                self.runtime(&mut b, "velo_frame_pop", vec![], Ret::I32)?;
            }
            state.terminate(&mut b, &bb.term, &blocks, &mut pending, &loops.depth, f);
        }
        for (message, site) in state.panics {
            b.switch_to_block(site);
            let addr = self.data_address(&mut b, message.as_bytes())?;
            let len = b.ins().iconst(I64, message.len() as i64);
            self.runtime(&mut b, "velo_panic", vec![addr, len], Ret::Void)?;
            // velo_panic 不返回，保留显式终结指令满足 CLIF 的块约束。
            b.ins().trap(TrapCode::unwrap_user(1));
        }
        b.seal_all_blocks();
        b.finalize();
        Ok(slots)
    }

    fn data_address(&mut self, b: &mut FunctionBuilder<'_>, bytes: &[u8]) -> Result<Value> {
        let id = if let Some(id) = self.data.get(bytes) {
            *id
        } else {
            let mut desc = DataDescription::new();
            // 字符串与定长常量表共用去重池，表项用 64 位原生载入。
            desc.set_align(8);
            // 空正文也有一个稳定且非空的地址，逻辑长度仍然为零。
            desc.define(if bytes.is_empty() {
                Box::new([0u8])
            } else {
                bytes.into()
            });
            let id = self
                .module
                .declare_anonymous_data(false, false)
                .map_err(describe)?;
            self.module.define_data(id, &desc).map_err(describe)?;
            self.data.insert(bytes.to_owned(), id);
            id
        };
        let symbol = *self
            .globals
            .entry(id.as_u32())
            .or_insert_with(|| self.module.declare_data_in_func(id, b.func));
        Ok(b.ins().global_value(I64, symbol))
    }

    fn callee(&mut self, b: &mut FunctionBuilder<'_>, id: FuncId) -> FuncRef {
        *self
            .refs
            .entry(id.as_u32())
            .or_insert_with(|| self.module.declare_func_in_func(id, b.func))
    }

    pub(super) fn runtime(
        &mut self,
        b: &mut FunctionBuilder<'_>,
        name: &str,
        mut args: Vec<Value>,
        ret: Ret,
    ) -> Result<Value> {
        abi::validate(name, args.len(), ret)?;
        if !self.imports.contains_key(name) {
            if !self.names.contains(name) {
                return Err(format!("unregistered velo-rt symbol {name}"));
            }
            let requested = abi::signature(self.module, name, args.len(), ret);
            let id = self
                .module
                .declare_function(name, Linkage::Import, &requested)
                .map_err(describe)?;
            self.imports.insert(name.into(), (id, requested));
        }
        let (id, sig) = &self.imports[name];
        for (value, param) in args.iter_mut().zip(&sig.params) {
            let ty = param.value_type;
            if ty == F64 {
                *value = b.ins().bitcast(F64, MemFlags::new(), *value);
            } else if ty != I64 {
                *value = b.ins().ireduce(ty, *value);
            }
        }
        let callee = self.callee(b, *id);
        let call = b.ins().call(callee, &args);
        Ok(match ret {
            Ret::Void => b.ins().iconst(I64, 0),
            Ret::I64 => b.inst_results(call)[0],
            Ret::I32 => {
                let status = b.inst_results(call)[0];
                b.ins().sextend(I64, status)
            }
        })
    }

    fn op(
        &mut self,
        b: &mut FunctionBuilder<'_>,
        state: &mut State,
        op: &Op,
    ) -> Result<Option<Value>> {
        let values = &state.values;
        let operands = |args: &[Id]| args.iter().map(|id| values[id]).collect::<Vec<_>>();
        Ok(Some(match op {
            Op::Foreign(action, args) => {
                super::foreign::emit(self.module, b, action, &operands(args))?
            }
            Op::Count(start, counter) => {
                let table = self.counters.ok_or("missing PGO counter table")?;
                let data = *self
                    .globals
                    .entry(table.id.as_u32())
                    .or_insert_with(|| self.module.declare_data_in_func(table.id, b.func));
                let base = b.ins().global_value(I64, data);
                table.increment(b, base, *start, *counter, |id| values[&id])?
            }
            Op::Simd(kind, op, ids) => {
                let args = simd::Args {
                    ids,
                    values,
                    regs: &state.vectors,
                    fp: &state.float,
                };
                return self.simd(b, &mut state.panics, *kind, *op, args);
            }
            Op::Const(n) => b.ins().iconst(I64, *n),
            Op::Data(data) => self.data_address(b, data)?,
            Op::Binary(kind, x, y) => {
                use velo_ir::Bin::{Div, Rem, UDiv, URem};
                // A positive literal cannot be zero or -1. If the dividend
                // also cannot be negative, powers of two need no sign fixup.
                if state.integers.positive_divisors.contains(y) {
                    let nonnegative = state.integers.nonnegative.contains(x);
                    let (a, d) = (values[x], values[y]);
                    match kind {
                        UDiv => return Ok(Some(b.ins().udiv(a, d))),
                        URem => return Ok(Some(b.ins().urem(a, d))),
                        Div if nonnegative => return Ok(Some(b.ins().udiv(a, d))),
                        Rem if nonnegative => return Ok(Some(b.ins().urem(a, d))),
                        Div => return Ok(Some(b.ins().sdiv(a, d))),
                        Rem => return Ok(Some(b.ins().srem(a, d))),
                        _ => {}
                    }
                }
                arithmetic::binary(b, &mut state.panics, *kind, values[x], values[y])
            }
            Op::Call(name, args) => {
                let callee = self.callee(b, self.functions[name.as_str()]);
                let call = b.ins().call(callee, &operands(args));
                b.inst_results(call)[0]
            }
            // The self-contained Linux sysroot has no host debugger service.
            // Keep a real instruction and the snapshot stores for native debuggers.
            Op::Runtime(name, _, _)
                if self.layout == Layout::CompactLinux && name.starts_with("velo_debug_") =>
            {
                if name == "velo_debug_point" {
                    b.ins().fence();
                }
                b.ins().iconst(I64, 0)
            }
            Op::Runtime(name, args, ret) => {
                let valid_shift = args
                    .get(1)
                    .is_some_and(|n| state.integers.valid_shifts.contains(n));
                let args = operands(args);
                if let Some(bit) = super::bitwise::BitOp::from_symbol(name) {
                    abi::validate(name, args.len(), *ret)?;
                    bit.emit(b, &mut state.panics, &args, valid_shift)
                } else {
                    self.runtime(b, name, args, *ret)?
                }
            }
            Op::FuncAddr(name) => {
                let callee = self.callee(b, self.functions[name.as_str()]);
                b.ins().func_addr(I64, callee)
            }
            Op::Indirect(addr, args) => {
                let sig = b.import_signature(signature(self.module, args.len()));
                let call = b.ins().call_indirect(sig, values[addr], &operands(args));
                b.inst_results(call)[0]
            }
            Op::Stack { size, align } => state.stack(b, *size, *align)?,
            Op::Load(ptr, offset, width) => {
                let ty = width_type(*width);
                let x = b.ins().load(ty, MemFlags::new(), values[ptr], *offset);
                if ty == I64 {
                    x
                } else {
                    b.ins().uextend(I64, x)
                }
            }
            Op::Store(ptr, offset, id, width) => {
                let ty = width_type(*width);
                let x = if ty == I64 {
                    values[id]
                } else {
                    b.ins().ireduce(ty, values[id])
                };
                b.ins().store(MemFlags::new(), x, values[ptr], *offset);
                b.ins().iconst(I64, 0)
            }
            Op::Retain(id) | Op::Release(id) => {
                let name = if matches!(op, Op::Retain(_)) {
                    "velo_arc_retain"
                } else {
                    "velo_arc_release"
                };
                self.runtime(b, name, vec![values[id]], Ret::I32)?;
                b.ins().iconst(I64, 0)
            }
        }))
    }
}

impl State {
    fn stack(&mut self, b: &mut FunctionBuilder<'_>, size: u32, align: u32) -> Result<Value> {
        // 宿主栈帧的对齐不一定满足超对齐类型；留出填充后按实际地址向上对齐。
        let extra = if align > 8 { align - 1 } else { 0 };
        let n = size.checked_add(extra).ok_or("stack slot size overflow")?;
        self.stack_bytes += (u64::from(n) + 7) & !7;
        if self.stack_bytes > i32::MAX as u64 {
            return Err("stack frame too large".into());
        }
        let slot = b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            n,
            align.min(8).trailing_zeros() as u8,
        ));
        let ptr = b.ins().stack_addr(I64, slot, 0);
        Ok(if extra == 0 {
            ptr
        } else {
            let high = b.ins().iadd_imm(ptr, i64::from(extra));
            b.ins().band_imm(high, -i64::from(align))
        })
    }

    fn terminate(
        &self,
        b: &mut FunctionBuilder<'_>,
        term: &Term,
        blocks: &[Block],
        pending: &mut Vec<BlockId>,
        depth: &[usize],
        function: &Function,
    ) {
        let values = &self.values;
        let args = |b: &mut FunctionBuilder<'_>, dest: BlockId, ids: &[Id]| {
            ids.iter()
                .zip(&function.blocks[dest].params)
                .map(|(id, p)| {
                    BlockArg::Value(if self.fp_params.contains(p) {
                        self.float
                            .get(id)
                            .copied()
                            .unwrap_or_else(|| b.ins().bitcast(F64, MemFlags::new(), values[id]))
                    } else {
                        values[id]
                    })
                })
                .collect::<Vec<_>>()
        };
        match term {
            Term::Return(id) => {
                b.ins().return_(&[values[id]]);
            }
            Term::Jump(dst, params) => {
                let outgoing = args(b, *dst, params);
                b.ins().jump(blocks[*dst], &outgoing);
                pending.push(*dst);
            }
            Term::Branch(cond, yes, a, no, c) => {
                let taken = args(b, *yes, a);
                let other = args(b, *no, c);
                b.ins()
                    .brif(values[cond], blocks[*yes], &taken, blocks[*no], &other);
                // 显式提示和 PGO 的冷标记都参与 CLIF 插入顺序。栈顶后继先翻译。
                let cold = |id: BlockId| b.func.layout.is_cold(blocks[id]);
                // Honor explicit and profile hints first. Otherwise prefer
                // the inner loop body over a side exit on either branch.
                if (cold(*yes) && !cold(*no))
                    || (cold(*yes) == cold(*no) && depth[*no] > depth[*yes])
                {
                    pending.extend([*yes, *no]);
                } else {
                    pending.extend([*no, *yes]);
                }
            }
            Term::Switch {
                index,
                targets,
                default,
            } => {
                pending.push(*default);
                pending.extend(targets.iter().rev());
                let fallback = blocks[*default];
                if targets.is_empty() {
                    b.ins().jump(fallback, &[]);
                    return;
                }
                // CLIF br_table 只接受 i32。截断之前检查全部 64 位，防止 2^32+k
                // 或负数错误进入第 k 个 case。
                let key = values[index];
                let out = b
                    .ins()
                    .icmp_imm(IntCC::UnsignedGreaterThan, key, i64::from(u32::MAX));
                let dispatch = b.create_block();
                b.ins().brif(out, fallback, &[], dispatch, &[]);
                b.switch_to_block(dispatch);
                let entries: Vec<_> = targets
                    .iter()
                    .map(|&id| b.func.dfg.block_call(blocks[id], &[]))
                    .collect();
                let fallback = b.func.dfg.block_call(fallback, &[]);
                let table = b.create_jump_table(JumpTableData::new(fallback, &entries));
                let key = b.ins().ireduce(I32, key);
                b.ins().br_table(key, table);
            }
            Term::Unreachable => {
                b.ins().trap(TrapCode::unwrap_user(2));
            }
        }
    }
}
