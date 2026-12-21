//! Static x86-64 linker for Cranelift ELF objects and the freestanding
//! runtime archive. All addresses are fixed up here. No interpreter, libc,
//! implicit linker search path or host architecture assumptions.
use super::*;
use object::{
    RelocationKind as R, RelocationTarget, SectionFlags,
    elf::*,
    read::archive::ArchiveFile,
    write::elf::{FileHeader, ProgramHeader, SectionHeader, Sym, Writer},
};
use std::collections::HashMap;

const BASE: u64 = 0x400000;
const PAGE: usize = 4096;
// At process entry RSP is 16-byte aligned as required before a SysV call.
// call velo_main / xor edi,edi / mov eax,SYS_exit / syscall / ud2
const START: &[u8] = &[
    0xe8, 0, 0, 0, 0, 0x31, 0xff, 0xb8, 60, 0, 0, 0, 0x0f, 0x05, 0x0f, 0x0b,
];
const LIMIT: usize = 512 * 1024 * 1024;

#[derive(Clone, Copy)]
struct Part {
    class: usize,
    offset: usize,
    size: usize,
}
#[derive(Clone, Copy)]
struct Global {
    class: usize,
    addr: u64,
    size: u64,
}

fn class<'a>(s: &impl ObjectSection<'a>) -> Result<Option<usize>, String> {
    let SectionFlags::Elf { sh_flags: flags } = s.flags() else {
        return Err("expected ELF section".into());
    };
    if flags & u64::from(SHF_ALLOC) == 0 {
        return Ok(None);
    }
    if flags & u64::from(SHF_TLS) != 0 {
        return Err("TLS requires a full platform linker".into());
    }
    Ok(Some(match s.kind() {
        SectionKind::Text => 0,
        SectionKind::ReadOnlyData
        | SectionKind::ReadOnlyString
        | SectionKind::ReadOnlyDataWithRel => 1,
        SectionKind::Data | SectionKind::UninitializedData => 2,
        _ if s.size() == 0 => return Ok(None),
        kind => return Err(format!("unsupported ELF section: {kind:?}")),
    }))
}

pub(crate) fn link(bytes: &[u8], runtime: &[u8]) -> Result<Vec<u8>, String> {
    let target = NativeTarget::LinuxX86_64;
    validate_target_archive(target, runtime)?;
    let archive = ArchiveFile::parse(runtime).map_err(|e| e.to_string())?;
    let mut files = vec![parse(target, bytes, false)?];
    for member in archive.members() {
        let data = member
            .and_then(|m| m.data(runtime))
            .map_err(|e| e.to_string())?;
        files.push(parse(target, data, false)?);
    }
    let mut parts = HashMap::new();
    let mut data = [START.to_owned(), Vec::new(), Vec::new()];
    for (f, file) in files.iter().enumerate() {
        for s in file.sections() {
            let Some(class) = class(&s)? else { continue };
            let align = s.align().max(1);
            if !align.is_power_of_two() || align > PAGE as u64 {
                return Err("unsupported ELF alignment".into());
            }
            let offset = data[class].len().next_multiple_of(align as usize);
            let size = usize::try_from(s.size()).map_err(|e| e.to_string())?;
            if size > LIMIT.saturating_sub(offset) {
                return Err("ELF section too large".into());
            }
            let section = s.data().map_err(|e| e.to_string())?;
            if section.len() > size {
                return Err("invalid ELF section size".into());
            }
            data[class].resize(offset + size, 0);
            data[class][offset..offset + section.len()].copy_from_slice(section);
            parts.insert(
                (f, s.index().0),
                Part {
                    class,
                    offset,
                    size,
                },
            );
        }
    }
    let mut bases = [0; 3];
    bases[0] = PAGE;
    bases[1] = (bases[0] + data[0].len()).next_multiple_of(PAGE);
    let mut globals = BTreeMap::new();
    globals.insert(
        "_start",
        Global {
            class: 0,
            addr: BASE + PAGE as u64,
            size: START.len() as u64,
        },
    );
    // First reserve one read-only GOT slot per distinct target.
    let mut got = BTreeMap::new();
    for (f, file) in files.iter().enumerate() {
        for s in file.sections() {
            if !parts.contains_key(&(f, s.index().0)) {
                continue;
            }
            for (_, r) in s.relocations().filter(|(_, r)| r.kind() == R::GotRelative) {
                let RelocationTarget::Symbol(id) = r.target() else {
                    return Err("invalid GOT reference".into());
                };
                got.entry((f, id.0)).or_insert_with(|| {
                    let at = data[1].len().next_multiple_of(8);
                    data[1].resize(at + 8, 0);
                    at
                });
            }
        }
    }
    bases[2] = (bases[1] + data[1].len()).next_multiple_of(PAGE);
    let locate = |f: usize, s: object::SectionIndex, v: u64| -> Result<Global, String> {
        let p = parts
            .get(&(f, s.0))
            .ok_or("ELF reference to discarded section")?;
        if v > p.size as u64 {
            return Err("symbol outside ELF section".into());
        }
        Ok(Global {
            class: p.class,
            addr: BASE + (bases[p.class] + p.offset) as u64 + v,
            size: 0,
        })
    };
    for (f, file) in files.iter().enumerate() {
        for sym in file
            .symbols()
            .filter(|s| s.is_definition() && s.is_global())
        {
            let name = sym.name().map_err(|e| e.to_string())?;
            let mut dest = locate(
                f,
                sym.section_index().ok_or("absolute global symbol")?,
                sym.address(),
            )?;
            dest.size = sym.size();
            if globals.insert(name, dest).is_some() {
                return Err(format!("duplicate ELF symbol {name}"));
            }
        }
    }
    let main = globals.get("velo_main").ok_or("missing velo_main")?.addr;
    let entry_disp =
        i32::try_from(main as i64 - (BASE + PAGE as u64 + 5) as i64).map_err(|e| e.to_string())?;
    data[0][1..5].copy_from_slice(&entry_disp.to_le_bytes());
    for (f, file) in files.iter().enumerate() {
        let resolve = |id: object::SymbolIndex| -> Result<u64, String> {
            let sym = file.symbol_by_index(id).map_err(|e| e.to_string())?;
            if let Some(section) = sym.section_index() {
                return Ok(locate(f, section, sym.address())?.addr);
            }
            let name = sym.name().map_err(|e| e.to_string())?;
            globals.get(name).map(|g|g.addr).ok_or_else(||format!("Linux compact runtime has no symbol {name}. Use a full Linux sysroot and VELO_LINKER_LINUX_X86_64, or emit an object only"))
        };
        for s in file.sections() {
            let Some(p) = parts.get(&(f, s.index().0)) else {
                continue;
            };
            for (offset, rel) in s.relocations() {
                let symbol = match rel.target() {
                    RelocationTarget::Symbol(id) if rel.kind() == R::GotRelative => {
                        let slot = got[&(f, id.0)];
                        data[1][slot..slot + 8].copy_from_slice(&resolve(id)?.to_le_bytes());
                        BASE + (bases[1] + slot) as u64
                    }
                    RelocationTarget::Symbol(id) => resolve(id)?,
                    RelocationTarget::Section(id) => locate(f, id, 0)?.addr,
                    _ => return Err("unsupported ELF relocation target".into()),
                };
                if rel.has_implicit_addend()
                    || offset > p.size as u64
                    || u64::from(rel.size() / 8) > p.size as u64 - offset
                {
                    return Err("invalid ELF relocation site or addend".into());
                }
                let at = p.offset + offset as usize;
                let place = BASE + (bases[p.class] + at) as u64;
                let adjusted = i128::from(symbol) + i128::from(rel.addend());
                let dest = &mut data[p.class][at..];
                match (rel.kind(), rel.size()) {
                    (R::Relative | R::PltRelative | R::GotRelative, 32) => {
                        let d = i32::try_from(adjusted - i128::from(place))
                            .map_err(|e| e.to_string())?;
                        dest[..4].copy_from_slice(&d.to_le_bytes());
                    }
                    (R::Absolute, 64) => {
                        let address = u64::try_from(adjusted).map_err(|e| e.to_string())?;
                        dest[..8].copy_from_slice(&address.to_le_bytes());
                    }
                    _ => return Err(format!("unsupported ELF relocation {:?}", rel.flags())),
                }
            }
        }
    }
    // DWARF is not loaded into memory. Resolve references into code at its
    // virtual address, and references between debug sections at offset zero.
    // All Velo debug sections originate in the single merged program object.
    let mut debug = Vec::new();
    let file = &files[0];
    for section in file.sections() {
        let Ok(name) = section.name() else { continue };
        if !name.starts_with(".debug_") {
            continue;
        }
        let mut content = section.data().map_err(|e| e.to_string())?.to_vec();
        for (offset, reloc) in section.relocations() {
            if reloc.kind() != R::Absolute
                || reloc.has_implicit_addend()
                || !matches!(reloc.size(), 32 | 64)
            {
                return Err("invalid DWARF relocation".into());
            }
            let (id, relative) = match reloc.target() {
                RelocationTarget::Symbol(id) => {
                    let s = file.symbol_by_index(id).map_err(|e| e.to_string())?;
                    (
                        s.section_index().ok_or("missing DWARF symbol section")?,
                        s.address(),
                    )
                }
                RelocationTarget::Section(id) => (id, 0),
                _ => return Err("invalid DWARF target".into()),
            };
            let dest = file.section_by_index(id).map_err(|e| e.to_string())?;
            let addr = if dest.name().is_ok_and(|n| n.starts_with(".debug_")) {
                relative
            } else {
                locate(0, id, relative)?.addr
            };
            let value = addr
                .checked_add_signed(reloc.addend())
                .ok_or("DWARF address overflow")?;
            let size = usize::from(reloc.size() / 8);
            if size == 4 && value > u64::from(u32::MAX) {
                return Err("DWARF offset overflow".into());
            }
            let target = content
                .get_mut(offset as usize..)
                .and_then(|tail| tail.get_mut(..size))
                .ok_or("invalid DWARF relocation site")?;
            target.copy_from_slice(&value.to_le_bytes()[..size]);
        }
        debug.push((name, content));
    }
    executable(&data, bases, &globals, &debug)
}

fn executable(
    data: &[Vec<u8>; 3],
    bases: [usize; 3],
    globals: &BTreeMap<&str, Global>,
    debug: &[(&str, Vec<u8>)],
) -> Result<Vec<u8>, String> {
    let mut image = Vec::new();
    let mut writer = Writer::new(object::Endianness::Little, true, &mut image);
    writer.reserve_file_header();
    writer.reserve_program_headers(
        2 + u32::from(!data[1].is_empty()) + u32::from(!data[2].is_empty()),
    );
    writer.reserve_null_section_index();
    let sections = [b".text".as_slice(), b".rodata", b".data"].map(|name| {
        (
            writer.reserve_section_index(),
            writer.add_section_name(name),
        )
    });
    let names: Vec<_> = debug
        .iter()
        .map(|(name, _)| {
            writer.reserve_section_index();
            writer.add_section_name(name.as_bytes())
        })
        .collect();
    writer.reserve_symtab_section_index();
    writer.reserve_strtab_section_index();
    writer.reserve_shstrtab_section_index();
    writer.reserve_null_symbol_index();
    let mut symbols = Vec::new();
    for (&name, g) in globals {
        let section = Some(sections[g.class].0);
        writer.reserve_symbol_index(section);
        symbols.push(Sym {
            name: Some(writer.add_string(name.as_bytes())),
            section,
            st_info: (STB_GLOBAL << 4) | if g.class == 0 { STT_FUNC } else { STT_OBJECT },
            st_other: 0,
            st_shndx: 0,
            st_value: g.addr,
            st_size: g.size,
        });
    }
    for part in data {
        writer.reserve(part.len(), PAGE);
    }
    let offsets = debug
        .iter()
        .map(|(_, d)| writer.reserve(d.len(), 1))
        .collect::<Vec<_>>();
    writer.reserve_symtab();
    writer.reserve_strtab();
    writer.reserve_shstrtab();
    writer.reserve_section_headers();
    writer
        .write_file_header(&FileHeader {
            os_abi: ELFOSABI_SYSV,
            abi_version: 0,
            e_type: ET_EXEC,
            e_machine: EM_X86_64,
            e_entry: BASE + PAGE as u64,
            e_flags: 0,
        })
        .map_err(|e| e.to_string())?;
    writer.write_align_program_headers();
    for (i, part) in data.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        let offset = if i == 0 { 0 } else { bases[i] as u64 };
        let size = (bases[i] + part.len()) as u64 - offset;
        writer.write_program_header(&ProgramHeader {
            p_type: PT_LOAD,
            p_flags: [PF_R | PF_X, PF_R, PF_R | PF_W][i],
            p_offset: offset,
            p_vaddr: BASE + offset,
            p_paddr: BASE + offset,
            p_filesz: size,
            p_memsz: size,
            p_align: PAGE as u64,
        });
    }
    writer.write_program_header(&ProgramHeader {
        p_type: PT_GNU_STACK,
        p_flags: PF_R | PF_W,
        p_offset: 0,
        p_vaddr: 0,
        p_paddr: 0,
        p_filesz: 0,
        p_memsz: 0,
        p_align: 16,
    });
    for (i, part) in data.iter().enumerate() {
        writer.pad_until(bases[i]);
        writer.write(part);
    }
    for (_, payload) in debug {
        writer.write(payload);
    }
    writer.write_null_symbol();
    for symbol in symbols {
        writer.write_symbol(&symbol);
    }
    writer.write_strtab();
    writer.write_shstrtab();
    writer.write_null_section_header();
    for (i, part) in data.iter().enumerate() {
        writer.write_section_header(&SectionHeader {
            name: Some(sections[i].1),
            sh_type: SHT_PROGBITS,
            sh_flags: u64::from([SHF_ALLOC | SHF_EXECINSTR, SHF_ALLOC, SHF_ALLOC | SHF_WRITE][i]),
            sh_addr: BASE + bases[i] as u64,
            sh_offset: bases[i] as u64,
            sh_size: part.len() as u64,
            sh_link: 0,
            sh_info: 0,
            sh_addralign: PAGE as u64,
            sh_entsize: 0,
        });
    }
    for ((name, offset), (_, payload)) in names.into_iter().zip(offsets).zip(debug) {
        writer.write_section_header(&SectionHeader {
            name: Some(name),
            sh_type: SHT_PROGBITS,
            sh_flags: 0,
            sh_addr: 0,
            sh_offset: offset as u64,
            sh_size: payload.len() as u64,
            sh_link: 0,
            sh_info: 0,
            sh_addralign: 1,
            sh_entsize: 0,
        });
    }
    writer.write_symtab_section_header(1);
    writer.write_strtab_section_header();
    writer.write_shstrtab_section_header();
    Ok(image)
}
