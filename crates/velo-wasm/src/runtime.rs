//! Reachability-driven generation of a single-memory runtime.
//!
//! SSA calls pass i64 words (including raw f64 bits and zero-extended pointers).
//! Only memory instructions, the browser ABI and WASI use i32 addresses. The
//! first memory page belongs to this runtime. No host-side object table or
//! allocator is needed, even for standalone modules.
use crate::Mode;
use std::cell::RefCell;
use std::collections::BTreeMap;
use wasm_encoder::BlockType::{Empty, Result as Produces};
use wasm_encoder::Instruction::*;
use wasm_encoder::Instruction::{
    I32Const as k, I32WrapI64 as wrap, I64Const as i, I64ExtendI32U as wide, LocalGet as get,
    LocalSet as set, LocalTee as tee,
};
use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, EntityType, ExportKind, ExportSection, Function,
    FunctionSection, GlobalSection, GlobalType, ImportSection, Instruction, MemArg, TypeSection,
    ValType::{I32, I64},
};

mod containers;
mod dictionary;
mod io;
mod memory;
mod text;

// A function body excludes its final End. Helpers use exactly the same word ABI.
type Op = Instruction<'static>;
type Body = (u32, Vec<Op>);
type Link<'a> = dyn Fn(&'static str) -> Op + 'a;

const COPY: Op = MemoryCopy {
    src_mem: 0,
    dst_mem: 0,
};
const IF: Op = If(Empty);
const CHOOSE: Op = If(Produces(I64));
const LOOP: Op = Loop(Empty);
const BLOCK: Op = Block(Empty);

fn addr(offset: u64) -> MemArg {
    MemArg {
        offset,
        align: 0,
        memory_index: 0,
    }
}
fn load(offset: u64) -> Op {
    I64Load(addr(offset))
}
fn store(offset: u64) -> Op {
    I64Store(addr(offset))
}
fn byte(offset: u64) -> Op {
    I64Load8U(addr(offset))
}
fn put_byte(offset: u64) -> Op {
    I64Store8(addr(offset))
}
fn real(value: f64) -> Op {
    F64Const(value.into())
}

#[derive(Default)]
struct Symbols(BTreeMap<String, u32>, Vec<String>);
impl Symbols {
    fn reserve(&mut self, name: &str) -> u32 {
        *self.0.entry(name.into()).or_insert_with(|| {
            let index = self.1.len() as u32;
            self.1.push(name.into());
            index
        })
    }
}

fn host_objects(name: &str) -> bool {
    matches!(name, "velo_std_csv_read" | "velo_std_csv_try_read")
        || name.starts_with("velo_std_table_")
        || name.starts_with("velo_std_ai_fsm_")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit(
    mode: Mode,
    required: &BTreeMap<String, usize>,
    heap_start: u32,
    types: &mut TypeSection,
    imports: &mut ImportSection,
    functions: &mut FunctionSection,
    globals: &mut GlobalSection,
    exports: &mut ExportSection,
    code: &mut CodeSection,
    data: &mut DataSection,
) -> Result<BTreeMap<String, u32>, String> {
    // 0: heap cursor. 1: current region frame. 2: reusable outer frame.
    for initial in [heap_start as i32, 0, 0] {
        globals.global(
            GlobalType {
                val_type: I32,
                mutable: true,
                shared: false,
            },
            &ConstExpr::i32_const(initial),
        );
    }
    let symbols = RefCell::new(Symbols::default());
    for name in required.keys() {
        symbols.borrow_mut().reserve(name);
    }
    if mode != Mode::Wasi {
        symbols.borrow_mut().reserve("$alloc");
    }
    let objects = mode == Mode::Game && required.keys().any(|n| host_objects(n));
    let mut bridges = vec![("velo_buffer", "$game_buffer")];
    if objects {
        bridges.extend([
            ("velo_handle", "$game_handle"),
            ("velo_retain", "velo_arc_retain"),
            ("velo_owned_words", "$game_owned_words"),
        ]);
    }
    if objects || required.keys().any(|n| n.starts_with("velo_std_save_")) {
        bridges.push(("velo_result", "$tag"));
    }
    if mode == Mode::Game {
        for &(_, helper) in &bridges {
            symbols.borrow_mut().reserve(helper);
        }
    }
    let mut bodies = Vec::new();
    let mut wasi = BTreeMap::new();
    let mut game = BTreeMap::new();
    let link = |name: &'static str| Call(symbols.borrow_mut().reserve(name));
    let drop_fn = required.contains_key("velo_record_new_with_drop");
    let mut uses_literals = false;
    // Build a closure of actually called helpers. Keep forward and recursive
    // calls symbolic until we know the exact number of WASI imports.
    loop {
        let Some(name) = symbols.borrow().1.get(bodies.len()).cloned() else {
            break;
        };
        if mode == Mode::Game
            && (name.starts_with("velo_game_")
                || name.starts_with("velo_std_math_")
                || name.starts_with("velo_std_save_")
                || host_objects(&name))
        {
            game.insert(name, bodies.len());
            bodies.push(None);
            continue;
        }
        if name == "fd_read" || name == "fd_write" {
            wasi.insert(name, bodies.len() as u32);
            bodies.push(None);
            continue;
        }
        uses_literals |= matches!(
            name.as_str(),
            "$format" | "velo_print_word" | "velo_std_fast_writer_int"
        );
        let (arity, body) = memory::routine(&name, &link, drop_fn, objects)
            .or_else(|| io::routine(&name, &link, mode))
            .or_else(|| text::routine(&name, &link))
            .or_else(|| containers::routine(&name, &link))
            .or_else(|| dictionary::routine(&name, &link))
            .ok_or_else(|| format!("unsupported Wasm runtime function: {name}"))?;
        if let Some(actual) = required.get(&name) {
            if *actual != arity as usize {
                return Err(format!(
                    "Wasm ABI mismatch for {name}: expected {arity} arguments, got {actual}"
                ));
            }
        }
        bodies.push(Some((arity, body)));
    }
    if uses_literals {
        data.active(0, &ConstExpr::i32_const(64), *b"\ntruefalseNaN-inf");
    }
    if symbols.borrow().0.contains_key("$invalid_input") {
        data.active(0, &ConstExpr::i32_const(88), *b"invalid integer");
    }
    // Type 0 is also the type used for indirect destructor calls.
    types.ty().function([I64], [I64]);
    let mut sigs = BTreeMap::from([(1u32, 0u32)]);
    let mut positions = vec![0u32; bodies.len()];
    if !wasi.is_empty() {
        let id = types.len();
        types.ty().function([I32; 4], [I32]);
        for (name, index) in wasi {
            positions[index as usize] = imports.len();
            imports.import("wasi_snapshot_preview1", &name, EntityType::Function(id));
        }
    }
    for (name, index) in game {
        let arity = if name == "velo_game_release_host" {
            1 // Called by the generated ARC walker, not by the user's IR.
        } else {
            required[&name] as u32
        };
        let signature = *sigs.entry(arity).or_insert_with(|| {
            let id = types.len();
            types
                .ty()
                .function(std::iter::repeat_n(I64, arity as usize), [I64]);
            id
        });
        positions[index] = imports.len();
        imports.import("game", &name, EntityType::Function(signature));
    }
    for (pos, item) in positions.iter_mut().zip(&bodies) {
        if let Some((arity, _)) = item {
            *pos = imports.len() + functions.len();
            functions.function(*sigs.entry(*arity).or_insert_with(|| {
                let sig = types.len();
                types
                    .ty()
                    .function(std::iter::repeat_n(I64, *arity as usize), [I64]);
                sig
            }));
        }
    }
    for (arity, mut body) in bodies.into_iter().flatten() {
        let mut n = arity;
        for op in &mut body {
            match op {
                Call(id) => *id = positions[*id as usize],
                LocalGet(id) | LocalSet(id) | LocalTee(id) => n = n.max(*id + 1),
                _ => {}
            }
        }
        let mut f = Function::new_with_locals_types(std::iter::repeat_n(I64, (n - arity) as usize));
        for op in body {
            f.instruction(&op);
        }
        f.instruction(&End);
        code.function(&f);
    }
    let mut indices = symbols.into_inner().0;
    for id in indices.values_mut() {
        *id = positions[*id as usize];
    }
    if mode != Mode::Wasi {
        io::browser_api(
            indices["$alloc"],
            imports.len(),
            types,
            functions,
            exports,
            code,
        );
    }
    if mode == Mode::Game {
        for (export, helper) in bridges {
            exports.export(export, ExportKind::Func, indices[helper]);
        }
    }
    Ok(indices)
}
