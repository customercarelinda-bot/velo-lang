//! DWARF 4 with relocatable addresses, discontiguous lexical ranges and
//! location lists. Use one CU for the linked set of Velo sources.
use super::Result;
use super::*;
use gimli::{
    Encoding, Format, LineEncoding, LittleEndian, Register,
    constants::*,
    write::{AttributeValue as Attr, *},
};
use object::{
    Architecture, BinaryFormat, RelocationEncoding, RelocationFlags, RelocationKind, SectionKind,
    write::StandardSegment,
};

const ENCODING: Encoding = Encoding {
    format: Format::Dwarf32,
    version: 4,
    address_size: 8,
};

fn address(symbol: usize, offset: u32) -> Address {
    Address::Symbol {
        symbol,
        addend: i64::from(offset),
    }
}
fn string(value: &str) -> Attr {
    Attr::String(value.as_bytes().to_owned())
}
fn file(unit: &mut Unit, path: &str) -> FileId {
    let dir = unit.line_program.default_directory();
    unit.line_program
        .add_file(LineString::String(path.as_bytes().to_vec()), dir, None)
}

fn declaration(unit: &mut Unit, id: UnitEntryId, point: &velo_ir::SourcePoint) {
    let source = file(unit, &point.path);
    let die = unit.get_mut(id);
    die.set(DW_AT_decl_file, Attr::FileIndex(Some(source)));
    die.set(DW_AT_decl_line, Attr::Udata(point.line.into()));
    die.set(DW_AT_decl_column, Attr::Udata(point.column.into()));
}

#[derive(Default)]
struct TypeTable {
    direct: BTreeMap<String, UnitEntryId>,
    pointers: BTreeMap<String, UnitEntryId>,
}
impl TypeTable {
    fn new(unit: &mut Unit, types: &Types<'_>) -> Self {
        let mut table = Self::default();
        for (name, size, format) in [
            ("i8", 1, DW_ATE_signed),
            ("u8", 1, DW_ATE_unsigned),
            ("i16", 2, DW_ATE_signed),
            ("u16", 2, DW_ATE_unsigned),
            ("i32", 4, DW_ATE_signed),
            ("u32", 4, DW_ATE_unsigned),
            ("f32", 4, DW_ATE_float),
            ("i64", 8, DW_ATE_signed),
            ("u64", 8, DW_ATE_unsigned),
            ("f64", 8, DW_ATE_float),
            ("bool", 1, DW_ATE_boolean),
            ("char", 4, DW_ATE_UTF),
        ] {
            let id = unit.add(unit.root(), DW_TAG_base_type);
            let e = unit.get_mut(id);
            e.set(DW_AT_name, string(name));
            e.set(DW_AT_byte_size, Attr::Udata(size));
            e.set(DW_AT_encoding, Attr::Encoding(format));
            table.direct.insert(name.into(), id);
        }
        // Forward type references allow recursive structures via pointers.
        for (&name, ty) in types {
            let id = unit.add(unit.root(), DW_TAG_structure_type);
            let e = unit.get_mut(id);
            e.set(DW_AT_name, string(name));
            e.set(DW_AT_byte_size, Attr::Udata(ty.size.into()));
            table.direct.insert(name.into(), id);
        }
        for (&name, ty) in types {
            let id = table.direct[name];
            for field in &ty.fields {
                let field_type = table.resolve(
                    unit,
                    &field.ty,
                    !field.inline && types.contains_key(field.ty.as_str()),
                );
                let member = unit.add(id, DW_TAG_member);
                let entry = unit.get_mut(member);
                entry.set(DW_AT_name, string(&field.name));
                entry.set(DW_AT_type, Attr::UnitRef(field_type));
                entry.set(DW_AT_data_member_location, Attr::Udata(field.offset.into()));
            }
        }
        table
    }

    fn resolve(&mut self, unit: &mut Unit, name: &str, indirect: bool) -> UnitEntryId {
        let ty = if let Some(&ty) = self.direct.get(name) {
            ty
        } else {
            // Opaque runtime handles point at hidden Rust records.
            let obj = unit.add(unit.root(), DW_TAG_structure_type);
            unit.get_mut(obj).set(DW_AT_name, string(name));
            unit.get_mut(obj).set(DW_AT_declaration, Attr::Flag(true));
            let ptr = pointer(unit, obj);
            self.direct.insert(name.to_owned(), ptr);
            ptr
        };
        if indirect {
            *self
                .pointers
                .entry(name.to_owned())
                .or_insert_with(|| pointer(unit, ty))
        } else {
            ty
        }
    }
}
fn pointer(unit: &mut Unit, ty: UnitEntryId) -> UnitEntryId {
    let id = unit.add(unit.root(), DW_TAG_pointer_type);
    unit.get_mut(id).set(DW_AT_byte_size, Attr::Udata(8));
    unit.get_mut(id).set(DW_AT_type, Attr::UnitRef(ty));
    id
}

fn scopes(
    unit: &mut Unit,
    parent: UnitEntryId,
    scope: &Scope<'_>,
    symbol: usize,
    types: &Types<'_>,
    table: &mut TypeTable,
) {
    for var in scope.variables.values() {
        let v = var.local;
        let ty = table.resolve(unit, &v.ty, false);
        let tag = if v.parameter {
            DW_TAG_formal_parameter
        } else {
            DW_TAG_variable
        };
        let id = unit.add(parent, tag);
        declaration(unit, id, &v.declaration);
        let mut locations = Vec::new();
        for &(start, end, offset) in &var.ranges {
            let mut data = Expression::new();
            data.op_fbreg(offset.into());
            if types.contains_key(v.ty.as_str()) {
                data.op_deref();
            }
            locations.push(Location::StartEnd {
                begin: address(symbol, start),
                end: address(symbol, end),
                data,
            });
        }
        let loc = unit.locations.add(LocationList(locations));
        let e = unit.get_mut(id);
        e.set(DW_AT_name, string(&v.name));
        e.set(DW_AT_type, Attr::UnitRef(ty));
        e.set(DW_AT_location, Attr::LocationListRef(loc));
    }
    for block in scope.children.values() {
        let id = unit.add(parent, DW_TAG_lexical_block);
        let ranges = RangeList(
            block
                .spans
                .iter()
                .map(|&(start, end)| Range::StartEnd {
                    begin: address(symbol, start),
                    end: address(symbol, end),
                })
                .collect(),
        );
        let list = unit.ranges.add(ranges);
        unit.get_mut(id).set(DW_AT_ranges, Attr::RangeListRef(list));
        scopes(unit, id, block, symbol, types, table);
    }
}

pub(super) fn emit(
    obj: &mut Object<'_>,
    functions: &[&Function],
    symbols: &[SymbolId],
    types: &Types<'_>,
) -> Result<()> {
    let mut dwarf = DwarfUnit::new(ENCODING);
    let unit = &mut dwarf.unit;
    let main = functions
        .iter()
        .find(|f| f.entry().function == "main")
        .unwrap_or(&functions[0]);
    let source = &main.entry().declaration.path;
    let dir = std::path::Path::new(source)
        .parent()
        .and_then(|p| p.to_str())
        .filter(|d| !d.is_empty())
        .unwrap_or(".");
    unit.line_program = LineProgram::new(
        ENCODING,
        LineEncoding::default(),
        LineString::String(dir.as_bytes().to_owned()),
        None,
        LineString::String(source.as_bytes().to_owned()),
        None,
    );
    let root = unit.root();
    let cu = unit.get_mut(root);
    cu.set(DW_AT_name, string(source));
    cu.set(DW_AT_comp_dir, string(dir));
    cu.set(
        DW_AT_producer,
        string(concat!("Velo ", env!("CARGO_PKG_VERSION"), " (Cranelift)")),
    );
    cu.set(DW_AT_stmt_list, Attr::LineProgramRef);
    let mut table = TypeTable::new(unit, types);
    let mut all = Vec::new();
    for (index, f) in functions.iter().enumerate() {
        let entry = f.entry();
        let sig = &entry.declaration;
        if sig.path.is_empty() || sig.path.contains('\0') {
            return Err("invalid Velo source filename".into());
        }
        let start = address(index, 0);
        all.push(Range::StartEnd {
            begin: start,
            end: address(index, f.size),
        });
        let id = unit.add(root, DW_TAG_subprogram);
        declaration(unit, id, sig);
        let mut fp = Expression::new();
        fp.op_reg(Register(if obj.architecture() == Architecture::Aarch64 {
            29
        } else {
            6
        }));
        let die = unit.get_mut(id);
        die.set(DW_AT_name, string(&entry.function));
        die.set(
            DW_AT_linkage_name,
            Attr::String(obj.symbol(symbols[index]).name.clone()),
        );
        die.set(DW_AT_low_pc, Attr::Address(start));
        die.set(DW_AT_high_pc, Attr::Udata(f.size.into()));
        die.set(DW_AT_frame_base, Attr::Exprloc(fp));
        scopes(unit, id, &f.scope(), index, types, &mut table);
        unit.line_program.begin_sequence(Some(start));
        let prologue = (f.rows[0].pc != 0).then_some((0, sig));
        let statements = f.rows.iter().map(|r| (r.pc, &r.point.location));
        for (offset, src) in prologue.into_iter().chain(statements) {
            let file = file(unit, &src.path);
            let row = unit.line_program.row();
            row.address_offset = offset.into();
            row.file = file;
            row.line = src.line.max(1).into();
            row.column = src.column.into();
            row.is_statement = offset >= f.rows[0].pc;
            row.prologue_end = offset == f.rows[0].pc;
            unit.line_program.generate_row();
        }
        unit.line_program.end_sequence(f.size.into());
    }
    let ranges = unit.ranges.add(RangeList(all));
    unit.get_mut(root)
        .set(DW_AT_ranges, Attr::RangeListRef(ranges));
    let mut sections = Sections::new(Buffer {
        bytes: EndianVec::new(LittleEndian),
        relocs: Vec::new(),
    });
    dwarf.write(&mut sections).map_err(|e| e.to_string())?;
    publish(obj, symbols, &sections)
}

#[derive(Clone)]
struct Buffer {
    bytes: EndianVec<LittleEndian>,
    relocs: Vec<Relocation>,
}
impl RelocateWriter for Buffer {
    type Writer = EndianVec<LittleEndian>;
    fn writer(&self) -> &Self::Writer {
        &self.bytes
    }
    fn writer_mut(&mut self) -> &mut Self::Writer {
        &mut self.bytes
    }
    fn relocate(&mut self, r: Relocation) {
        self.relocs.push(r)
    }
}

fn publish(obj: &mut Object<'_>, symbols: &[SymbolId], sections: &Sections<Buffer>) -> Result<()> {
    let mut ids = BTreeMap::new();
    let macho = obj.format() == BinaryFormat::MachO;
    sections.for_each(|kind, data| {
        if !data.bytes.slice().is_empty() {
            let name = if macho {
                kind.name().replacen('.', "__", 1)
            } else {
                kind.name().to_owned()
            };
            let segment = obj.segment_name(StandardSegment::Debug).to_vec();
            let id = obj.add_section(segment, name.into_bytes(), SectionKind::Debug);
            ids.insert(kind.name(), id);
        }
        Ok::<_, String>(())
    })?;
    sections.for_each(|kind, data| {
        let Some(&id) = ids.get(kind.name()) else {
            return Ok(());
        };
        let mut bytes = data.bytes.slice().to_vec();
        let mut relocs = vec![];
        for r in &data.relocs {
            let (symbol, kind) = match r.target {
                RelocationTarget::Symbol(i) => (symbols[i], RelocationKind::Absolute),
                RelocationTarget::Section(target) => {
                    if macho {
                        // Mach-O DWARF offsets are CU-local section offsets. dyld
                        // never relocates them and dsymutil consumes them in place.
                        bytes[r.offset..r.offset + r.size as usize]
                            .copy_from_slice(&r.addend.to_le_bytes()[..r.size as usize]);
                        continue;
                    }
                    let target = *ids
                        .get(target.name())
                        .ok_or("missing DWARF relocation section")?;
                    (
                        obj.section_symbol(target),
                        if obj.format() == BinaryFormat::Coff {
                            RelocationKind::SectionOffset
                        } else {
                            RelocationKind::Absolute
                        },
                    )
                }
            };
            relocs.push(object::write::Relocation {
                offset: r.offset as u64,
                symbol,
                addend: r.addend,
                flags: RelocationFlags::Generic {
                    kind,
                    encoding: RelocationEncoding::Generic,
                    size: r.size * 8,
                },
            });
        }
        obj.append_section_data(id, &bytes, 1);
        for r in relocs {
            obj.add_relocation(id, r).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}
