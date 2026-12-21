//! .vmeta 仅保存索引和重定位记录。机器码与常量始终从目标文件的
//! 原生代码段和只读数据段读取，不在元数据中保存第二份副本。
use super::*;
use bincode::Options;
use cranelift_codegen::{Context, binemit::Reloc};
use cranelift_module::{ModuleReloc, ModuleRelocTarget as Target};
use cranelift_object::ObjectProduct;
use object::{Object as _, ObjectSection as _, SectionKind, write::SymbolId};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct UnitObject {
    key: [u8; 32],
    functions: Vec<String>,
    code: Vec<Code>,
    constants: Vec<Region>,
    clif: Option<String>,
    assembly: Option<String>,
    debug: Vec<(FuncId, crate::debug::Function)>,
}

#[derive(Serialize, Deserialize)]
struct Code {
    id: FuncId,
    region: Region,
    alignment: u64,
    // COFF 与 Mach-O 可能把重定位加数写入指令。合并前必须还原，
    // 否则第二次生成目标文件时会重复加上同一偏移。
    fixups: Vec<(usize, u8)>,
    relocs: Vec<(u32, Reloc, Target, i64)>,
}

#[derive(Serialize, Deserialize)]
struct Region {
    section: String,
    offset: usize,
    len: usize,
    #[serde(skip)]
    bytes: Vec<u8>,
}

impl Region {
    fn locate(product: &ObjectProduct, id: SymbolId) -> Result<(Self, &[u8])> {
        let symbol = product.object.symbol(id);
        let section = product
            .object
            .section(symbol.section.id().ok_or("missing section")?);
        let offset = symbol.value as usize;
        let len = symbol.size as usize;
        let bytes = &section.data()[offset..offset + len];
        Ok((
            Self {
                section: section.name().ok_or("invalid section name")?.into(),
                offset,
                len,
                bytes: Vec::new(),
            },
            bytes,
        ))
    }

    fn read(&mut self, file: &object::File<'_>) -> Option<()> {
        let data = file.section_by_name(&self.section)?.data().ok()?;
        self.bytes = data
            .get(self.offset..self.offset.checked_add(self.len)?)?
            .to_vec();
        Some(())
    }
}

impl UnitObject {
    pub(super) fn write(
        key: [u8; 32],
        module: ObjectModule,
        contexts: Vec<(FuncId, Context)>,
        data: Vec<DataId>,
        listings: Listings,
    ) -> Result<Vec<u8>> {
        let functions = module
            .declarations()
            .get_functions()
            .map(|(id, decl)| decl.linkage_name(id).into_owned())
            .collect();
        let mut product = module.finish();
        let mut code = Vec::with_capacity(contexts.len());
        for (id, ctx) in contexts {
            let compiled = ctx.compiled_code().ok_or("missing compiled code")?;
            let (region, stored) = Region::locate(&product, product.function_symbol(id))?;
            let original = compiled.code_buffer();
            if stored.len() != original.len() {
                return Err("incorrect machine code size".into());
            }
            let fixups = original
                .iter()
                .zip(stored)
                .enumerate()
                .filter_map(|(i, (&a, &b))| (a != b).then_some((i, a)))
                .collect();
            let relocs = compiled
                .buffer
                .relocs()
                .iter()
                .map(|reloc| {
                    let r = ModuleReloc::from_mach_reloc(reloc, &ctx.func, id);
                    (r.offset, r.kind, r.name, r.addend)
                })
                .collect();
            code.push(Code {
                id,
                region,
                alignment: compiled.buffer.alignment as u64,
                fixups,
                relocs,
            });
        }
        let constants = data
            .into_iter()
            .map(|id| Region::locate(&product, product.data_symbol(id)).map(|(region, _)| region))
            .collect::<Result<_>>()?;
        let metadata = bincode::serialize(&Self {
            key,
            functions,
            code,
            constants,
            clif: listings.clif,
            assembly: listings.assembly,
            debug: listings.symbols,
        })
        .map_err(describe)?;
        let section = product.object.add_section(
            b"__DATA".to_vec(),
            b".vmeta".to_vec(),
            SectionKind::ReadOnlyData,
        );
        product.object.append_section_data(section, &metadata, 1);
        product.emit().map_err(describe)
    }

    pub(super) fn read(bytes: &[u8], key: &[u8; 32]) -> Option<Self> {
        let file = object::File::parse(bytes).ok()?;
        let data = file.section_by_name(".vmeta")?.data().ok()?;
        let mut unit: Self = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .allow_trailing_bytes()
            .with_limit(data.len() as u64)
            .deserialize(data)
            .ok()?;
        if &unit.key != key || !(1..=2).contains(&unit.code.len()) {
            return None;
        }
        for code in &mut unit.code {
            code.region.read(&file)?;
            for &(index, byte) in &code.fixups {
                *code.region.bytes.get_mut(index)? = byte;
            }
        }
        for constant in &mut unit.constants {
            constant.read(&file)?;
        }
        Some(unit)
    }

    pub(super) fn merge(
        self,
        module: &mut ObjectModule,
        pool: &mut BTreeMap<Vec<u8>, DataId>,
        counters: Option<profile::Table>,
        frame: Option<&velo_rt::Frame>,
        listings: &mut Listings,
    ) -> Result<()> {
        if let (Some(dst), Some(src)) = (&mut listings.clif, self.clif) {
            dst.push_str(&src);
        }
        if let (Some(dst), Some(src)) = (&mut listings.assembly, self.assembly) {
            dst.push_str(&src);
        }
        let functions = self
            .functions
            .iter()
            .map(|name| resolve(module, name))
            .collect::<Result<Vec<_>>>()?;
        let mut data = Vec::new();
        if let Some(table) = counters {
            data.push(table.id);
        }
        if let Some(frame) = frame {
            let position = [frame.line.to_ne_bytes(), frame.column.to_ne_bytes()].concat();
            data.push(intern(module, pool, position)?);
        }
        for constant in self.constants {
            data.push(intern(module, pool, constant.bytes)?);
        }
        let function = |i: u32| {
            functions
                .get(i as usize)
                .copied()
                .ok_or("invalid function ID")
        };
        for (id, records) in self.debug {
            listings.symbols.push((function(id.as_u32())?, records));
        }
        for code in self.code {
            let mut relocs = Vec::with_capacity(code.relocs.len());
            for (offset, kind, target, addend) in code.relocs {
                let name = match target {
                    Target::User {
                        namespace: 0,
                        index,
                    } => function(index)?.into(),
                    Target::User {
                        namespace: 1,
                        index,
                    } => (*data.get(index as usize).ok_or("invalid data ID")?).into(),
                    Target::User { .. } => return Err("invalid relocation namespace".into()),
                    Target::FunctionOffset(id, offset) => {
                        Target::FunctionOffset(function(id.as_u32())?, offset)
                    }
                    other => other,
                };
                relocs.push(ModuleReloc {
                    offset,
                    kind,
                    name,
                    addend,
                });
            }
            module
                .define_function_bytes(
                    function(code.id.as_u32())?,
                    code.alignment,
                    &code.region.bytes,
                    &relocs,
                )
                .map_err(describe)?;
        }
        Ok(())
    }
}
