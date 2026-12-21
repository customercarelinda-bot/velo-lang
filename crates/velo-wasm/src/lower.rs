//! Assemble self-contained core Wasm from optimized block-argument SSA.
//!
//! Velo's internal ABI is one 64-bit slot per argument and result, including
//! floating-point bit patterns and zero-extended wasm32 addresses. Only host
//! export wrappers translate slots to WebAssembly numeric types.
use crate::{Mode, runtime};
use std::collections::{BTreeMap, BTreeSet};
use velo_ir::{Function, Op, Program, Value};
use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ElementSection, Elements, ExportKind, ExportSection,
    Function as Body, FunctionSection, GlobalSection, GlobalType, ImportSection, Instruction as I,
    MemorySection, MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
};

mod function;
mod numeric;
mod simd;

type Signature = (Vec<ValType>, Option<ValType>);
const PAGE: u32 = 65536;
const STACK_RESERVE: u32 = 16 * PAGE;

/// Compile with the raw slot ABI. Keys are SSA symbols, values host export names.
pub fn lower(
    program: &Program,
    mode: Mode,
    exports: &BTreeMap<String, String>,
) -> Result<Vec<u8>, String> {
    lower_typed(program, mode, exports, &BTreeMap::new())
}

struct Symbols {
    functions: BTreeMap<String, u32>,
    runtime: BTreeMap<String, u32>,
    indirect_types: BTreeMap<usize, u32>,
    table: BTreeMap<String, u32>,
    constants: BTreeMap<Vec<u8>, u32>,
    stack_pointer: u32,
    stack_base: u32,
}

fn align_up(n: u32, alignment: u32) -> Result<u32, String> {
    n.checked_add(alignment - 1)
        .map(|n| n & !(alignment - 1))
        .ok_or_else(|| "wasm32 address space exhausted".into())
}

/// Each Op::Stack site has a stable address within a call, including loops.
/// Save the caller's exact SP on entry, since different frames can request
/// different alignments. Recursion therefore cannot alias an active frame.
#[derive(Default)]
struct Frame {
    slots: BTreeMap<Value, u32>,
    size: u32,
    align: u32,
}

impl Frame {
    fn add(&mut self, id: Value, size: u32, align: u32) -> Result<(), String> {
        self.align = self.align.max(align);
        let at = align_up(self.size, align)?;
        self.slots.insert(id, at);
        self.size = at.checked_add(size).ok_or("wasm32 stack frame too large")?;
        Ok(())
    }
}

fn live_functions<'p>(
    program: &'p Program,
    exports: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, &'p Function>, String> {
    let mut pending = exports.keys().cloned().collect::<Vec<_>>();
    if let Some(main) = program.functions.get("main") {
        if !main.blocks[0].params.is_empty() {
            return Err("Wasm main cannot take arguments".into());
        }
        pending.push("main".to_owned());
    }
    if pending.is_empty() {
        return Err("Wasm needs a main function or an @export function".into());
    }
    let mut result = BTreeMap::new();
    while let Some(name) = pending.pop() {
        if result.contains_key(&name) {
            continue;
        }
        let f = program
            .functions
            .get(&name)
            .ok_or_else(|| format!("unknown Wasm export {name}"))?;
        result.insert(name, f);
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            if let Op::Call(target, _) | Op::FuncAddr(target) = &inst.op {
                pending.push(target.clone());
            }
        }
    }
    Ok(result)
}

// Depending on inlining the frame boundary is either the ABI call or
// one of its two standard-library wrappers. No other call can suspend.
fn frame_boundary(op: &Op) -> bool {
    match op {
        Op::Runtime(s, ..) => s == "velo_game_next_frame",
        Op::Call(s, _) => matches!(
            s.as_str(),
            "std.game.next_frame" | "std.game.Window.next_frame"
        ),
        _ => false,
    }
}

/// Compile a command (main) or library (only @export) core module. Only
/// reachable routines and their corresponding runtime dependencies are emitted.
pub fn lower_typed(
    program: &Program,
    mode: Mode,
    exports: &BTreeMap<String, String>,
    types: &BTreeMap<String, Signature>,
) -> Result<Vec<u8>, String> {
    velo_opt::verify_library(program)?;
    let live = live_functions(program, exports)?;
    // A misspelled symbol must not silently publish an untyped i64 ABI.
    for symbol in types.keys() {
        if !exports.contains_key(symbol) {
            return Err(format!(
                "Wasm type annotation for non-exported symbol {symbol:?}"
            ));
        }
    }
    let mut labels = BTreeSet::new();
    for (symbol, label) in exports {
        if label.is_empty() || label.contains('\0') {
            return Err(format!("invalid Wasm export name {label:?}"));
        }
        if !labels.insert(label) || matches!(label.as_str(), "memory" | "_start") {
            return Err(format!("duplicate or reserved Wasm export name {label:?}"));
        }
        if let Some((params, _)) = types.get(symbol) {
            if live[symbol].blocks[0].params.len() != params.len() {
                return Err(format!(
                    "export {label} has a different ABI arity from {symbol}"
                ));
            }
        }
    }
    if mode == Mode::Game {
        let mut boundaries = live
            .iter()
            .filter(|(name, _)| {
                !matches!(
                    name.as_str(),
                    "std.game.next_frame" | "std.game.Window.next_frame"
                )
            })
            .flat_map(|(name, f)| {
                f.blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .filter(|i| frame_boundary(&i.op))
                    .map(move |_| name.as_str())
            });
        if boundaries.next() != Some("main") || boundaries.next().is_some() {
            return Err("网页版需要 @game 或 main 内单个 Window.next_frame() 循环 / expected one frame loop in main".into());
        }
    }
    let mut required = BTreeMap::new();
    let mut addressed = BTreeSet::new();
    let mut arities = BTreeSet::new();
    let mut indirect = false;
    let mut constants = BTreeMap::new();
    let mut bytes = Vec::new();
    let mut frames = BTreeMap::new();
    let mut stack_reserve = 0;
    for (name, f) in &live {
        arities.insert(f.blocks[0].params.len());
        let mut frame = Frame::default();
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            match &inst.op {
                Op::Runtime(symbol, args, _) => {
                    required.insert(symbol.clone(), args.len());
                }
                Op::Retain(_) => {
                    required.insert("velo_arc_retain".into(), 1);
                }
                Op::Release(_) => {
                    required.insert("velo_arc_release".into(), 1);
                }
                Op::Data(data) if !constants.contains_key(data) => {
                    // The first page belongs to the runtime and its I/O buffers.
                    let pos =
                        u32::try_from(bytes.len()).map_err(|_| "wasm32 data section too large")?;
                    let start = align_up(pos, 16)?
                        .checked_add(PAGE)
                        .ok_or("wasm32 data address overflow")?;
                    constants.insert(data.clone(), start);
                    bytes.resize((start - PAGE) as usize, 0);
                    bytes.extend_from_slice(data);
                    if data.is_empty() {
                        bytes.push(0);
                    }
                }
                Op::Stack { size, align } => frame.add(inst.id, *size, *align)?,
                Op::FuncAddr(target) => {
                    addressed.insert(target.clone());
                }
                Op::Indirect(_, args) => {
                    indirect = true;
                    arities.insert(args.len());
                }
                Op::Count(..) => {
                    return Err(format!("{name}: Wasm does not support native PGO counters"));
                }
                _ => {}
            }
        }
        if frame.size > 0 {
            stack_reserve = stack_reserve
                .max(STACK_RESERVE)
                .max(align_up(frame.size, PAGE)?);
        }
        frames.insert(name, frame);
    }
    let data_len = u32::try_from(bytes.len()).map_err(|_| "wasm32 data section too large")?;
    let stack_base = align_up(
        PAGE.checked_add(data_len).ok_or("wasm32 data overflow")?,
        if stack_reserve == 0 { 16 } else { 4096 },
    )?;
    let heap = stack_base
        .checked_add(stack_reserve)
        .ok_or("wasm32 stack too large")?;
    let minimum = 1 + u64::from(heap).div_ceil(u64::from(PAGE));
    if minimum > 65536 {
        return Err("wasm32 memory exceeds 4 GiB".into());
    }

    let mut signatures = TypeSection::new();
    let mut imports = ImportSection::new();
    let mut functions = FunctionSection::new();
    let mut tables = TableSection::new();
    let mut memory = MemorySection::new();
    let mut globals = GlobalSection::new();
    let mut names = ExportSection::new();
    let mut elements = ElementSection::new();
    let mut code = CodeSection::new();
    let mut data = DataSection::new();
    memory.memory(MemoryType {
        minimum,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    names.export("memory", ExportKind::Memory, 0);
    let rt = runtime::emit(
        mode,
        &required,
        heap,
        &mut signatures,
        &mut imports,
        &mut functions,
        &mut globals,
        &mut names,
        &mut code,
        &mut data,
    )?;
    for name in required.keys() {
        if !rt.contains_key(name) {
            return Err(format!("missing Wasm runtime function {name}"));
        }
    }
    if !bytes.is_empty() {
        data.active(0, &ConstExpr::i32_const(PAGE as i32), bytes);
    }
    let stack_pointer = globals.len();
    if stack_reserve != 0 {
        globals.global(
            GlobalType {
                val_type: ValType::I32,
                mutable: true,
                shared: false,
            },
            &ConstExpr::i32_const(heap as i32),
        );
    }
    let mut indirect_types = BTreeMap::new();
    for arity in arities {
        indirect_types.insert(arity, signatures.len());
        signatures
            .ty()
            .function(vec![ValType::I64; arity], [ValType::I64]);
    }
    // Runtime imports are functions. Register every SSA function before
    // lowering bodies, so mutual recursion needs no fixups.
    let mut ids = BTreeMap::new();
    for (name, f) in &live {
        ids.insert(name.clone(), imports.len() + functions.len());
        functions.function(indirect_types[&f.blocks[0].params.len()]);
    }
    let mut table = BTreeMap::new();
    if indirect || !addressed.is_empty() || required.contains_key("velo_record_new_with_drop") {
        // Null is reserved for the absence of a destructor.
        let count = addressed.len() as u64 + 1;
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            table64: false,
            minimum: count,
            maximum: Some(count),
            shared: false,
        });
        let mut entries = Vec::new();
        for target in addressed {
            entries.push(ids[&target]);
            table.insert(target, entries.len() as u32);
        }
        elements.active(
            None,
            &ConstExpr::i32_const(1),
            Elements::Functions(entries.into()),
        );
    }
    let symbols = Symbols {
        functions: ids,
        runtime: rt,
        indirect_types,
        table,
        constants,
        stack_pointer,
        stack_base,
    };
    for (name, f) in &live {
        let continuation =
            (mode == Mode::Game && name == "main").then_some((&mut globals, &mut names));
        let body = function::emit(f, &symbols, &frames[name], continuation)
            .map_err(|e| format!("{name}: {e}"))?;
        code.function(&body);
    }
    if let Some(&main) = symbols.functions.get("main") {
        names.export("_start", ExportKind::Func, imports.len() + functions.len());
        functions.function(signatures.len());
        signatures.ty().function([], []);
        let mut start = Body::new([]);
        start
            .instruction(&I::Call(main))
            .instruction(&I::Drop)
            .instruction(&I::End);
        code.function(&start);
    }
    for (symbol, label) in exports {
        let mut target = symbols.functions[symbol];
        if let Some((params, result)) = types.get(symbol) {
            if *result != Some(ValType::I64) || params.iter().any(|p| *p != ValType::I64) {
                let wrapper = typed_wrapper(target, params, *result)
                    .map_err(|e| format!("export {label}: {e}"))?;
                target = imports.len() + functions.len();
                functions.function(signatures.len());
                signatures.ty().function(params.iter().copied(), *result);
                code.function(&wrapper);
            }
        }
        names.export(label, ExportKind::Func, target);
    }
    let mut module = Module::new();
    module.section(&signatures);
    if !imports.is_empty() {
        module.section(&imports);
    }
    module.section(&functions);
    if !tables.is_empty() {
        module.section(&tables);
    }
    module.section(&memory);
    if !globals.is_empty() {
        module.section(&globals);
    }
    module.section(&names);
    if !elements.is_empty() {
        module.section(&elements);
    }
    module.section(&code);
    if !data.is_empty() {
        module.section(&data);
    }
    let bytes = module.finish();
    wasmparser::Validator::new()
        .validate_all(&bytes)
        .map_err(|e| format!("invalid WebAssembly: {e}"))?;
    Ok(bytes)
}

fn typed_wrapper(target: u32, params: &[ValType], result: Option<ValType>) -> Result<Body, String> {
    let mut body = Body::new([]);
    for (i, ty) in params.iter().enumerate() {
        body.instruction(&I::LocalGet(i as u32));
        match ty {
            ValType::I64 => (),
            ValType::I32 => {
                body.instruction(&I::I64ExtendI32U);
            }
            ValType::F64 => {
                body.instruction(&I::I64ReinterpretF64);
            }
            ValType::F32 => {
                body.instruction(&I::F64PromoteF32)
                    .instruction(&I::I64ReinterpretF64);
            }
            _ => return Err(format!("unsupported argument type {ty:?}")),
        }
    }
    body.instruction(&I::Call(target));
    match result {
        None => {
            body.instruction(&I::Drop);
        }
        Some(ValType::I64) => (),
        Some(ValType::I32) => {
            body.instruction(&I::I32WrapI64);
        }
        Some(ValType::F64) => {
            body.instruction(&I::F64ReinterpretI64);
        }
        Some(ValType::F32) => {
            body.instruction(&I::F64ReinterpretI64)
                .instruction(&I::F32DemoteF64);
        }
        _ => return Err(format!("unsupported result type {result:?}")),
    }
    body.instruction(&I::End);
    Ok(body)
}
