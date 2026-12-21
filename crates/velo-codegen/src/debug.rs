//! Source maps are extracted from the final Cranelift machine buffer. Their
//! PCs are function-relative until the final object has its own symbol table.
mod codeview;
mod dwarf;

use crate::Listings;
use cranelift_codegen::ir::StackSlot;
use cranelift_module::FuncId;
use cranelift_object::ObjectModule;
use object::write::{Object, SymbolId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use velo_ir::{DebugLocal, DebugPoint, DebugType, Op, Value};
type Result<T> = std::result::Result<T, String>;

#[derive(Serialize, Deserialize)]
pub(crate) struct Function {
    size: u32,
    rows: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
struct Row {
    pc: u32,
    base: i32,
    point: DebugPoint,
}

pub(crate) fn enabled(f: &velo_ir::Function) -> bool {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.op,Op::Runtime(n,_,_) if n=="velo_debug_point"))
}

pub(crate) fn capture(
    listings: &mut Listings,
    id: FuncId,
    f: &velo_ir::Function,
    ctx: &cranelift_codegen::Context,
    slots: &BTreeMap<Value, StackSlot>,
) -> Result<()> {
    if !enabled(f) {
        return Ok(());
    }
    let code = ctx
        .compiled_code()
        .ok_or("missing machine code for debug symbols")?;
    let size = u32::try_from(code.code_buffer().len()).map_err(|e| e.to_string())?;
    let mut pcs = BTreeMap::new();
    for part in code.buffer.get_srclocs_sorted() {
        if !part.loc.is_default() && part.end > part.start {
            pcs.entry(part.loc.bits()).or_insert(part.start);
        }
    }
    let ops: BTreeMap<_, _> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .map(|i| (i.id, &i.op))
        .collect();
    let mut rows = vec![];
    for (&inst, &op) in &ops {
        let Op::Runtime(name, args, _) = op else {
            continue;
        };
        if name != "velo_debug_point" {
            continue;
        }
        let [meta, _, snapshot] = args.as_slice() else {
            return Err("invalid debug point ABI".into());
        };
        let Some(&Op::Data(ref bytes)) = ops.get(meta).copied() else {
            return Err("missing debug point metadata".into());
        };
        let point = DebugPoint::decode(bytes).ok_or("invalid debug point metadata")?;
        let pc = *pcs.get(&inst).ok_or("debug point has no machine PC")?;
        // Cranelift places explicit stack slots above the outgoing argument
        // area. The frame size, measured down from rbp/x29, excludes that area.
        let base = match slots.get(snapshot) {
            Some(slot) => i32::try_from(
                i64::from(code.sized_stackslot_offsets[*slot]) - i64::from(code.frame_size),
            )
            .map_err(|e| e.to_string())?,
            None if point.locals.is_empty() => 0,
            None => return Err("debug point has no physical snapshot slot".into()),
        };
        rows.push(Row { pc, base, point });
    }
    rows.sort_unstable_by_key(|row| row.pc);
    listings.symbols.push((id, Function { size, rows }));
    Ok(())
}

pub(crate) fn finish(module: ObjectModule, listings: &mut Listings) -> Result<Vec<u8>> {
    let mut product = module.finish();
    if !listings.symbols.is_empty() {
        let symbols = listings
            .symbols
            .iter()
            .map(|(id, _)| product.function_symbol(*id))
            .collect::<Vec<_>>();
        let functions = listings.symbols.iter().map(|(_, f)| f).collect::<Vec<_>>();
        let types = functions
            .iter()
            .flat_map(|f| f.rows.iter())
            .flat_map(|r| r.point.types.iter())
            .map(|(name, ty)| (name.as_str(), ty))
            .collect::<Types>();
        dwarf::emit(&mut product.object, &functions, &symbols, &types)?;
        if product.object.format() == object::BinaryFormat::Coff {
            codeview::emit(&mut product.object, &functions, &symbols, &types)?;
        }
    }
    product.emit().map_err(|e| e.to_string())
}

type Types<'a> = BTreeMap<&'a str, &'a DebugType>;
#[derive(Default)]
struct Scope<'a> {
    spans: Vec<(u32, u32)>,
    children: BTreeMap<usize, Scope<'a>>,
    variables: BTreeMap<(u32, u32, &'a str), Variable<'a>>,
}

struct Variable<'a> {
    local: &'a DebugLocal,
    /// Start, exclusive end, frame-pointer-relative offset of a live slot.
    ranges: Vec<(u32, u32, i32)>,
}

impl Function {
    fn entry(&self) -> &DebugPoint {
        &self.rows[0].point
    }

    fn scope(&self) -> Scope<'_> {
        let mut root = Scope::default();
        for (i, row) in self.rows.iter().enumerate() {
            let end = self.rows.get(i + 1).map_or(self.size, |r| r.pc);
            let mut current = &mut root;
            for id in std::iter::once(0).chain(row.point.scopes.iter().copied().filter(|s| *s != 0))
            {
                if id != 0 {
                    current = current.children.entry(id).or_default();
                }
                match current.spans.last_mut() {
                    Some((_, to)) if *to == row.pc => *to = end,
                    _ => current.spans.push((row.pc, end)),
                }
                for local in row.point.locals.iter().filter(|v| v.scope == id) {
                    let key = (
                        local.declaration.line,
                        local.declaration.column,
                        local.name.as_str(),
                    );
                    let var = current.variables.entry(key).or_insert_with(|| Variable {
                        local,
                        ranges: Vec::new(),
                    });
                    let offset = row.base + local.slot as i32 * 8;
                    match var.ranges.last_mut() {
                        Some((_, to, previous)) if *to == row.pc && *previous == offset => {
                            *to = end
                        }
                        _ => var.ranges.push((row.pc, end, offset)),
                    }
                }
            }
        }
        root
    }
}
