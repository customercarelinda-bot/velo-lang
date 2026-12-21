use object::{Object, ObjectSection};
use std::{collections::BTreeMap, fs, path::PathBuf};
use velo_codegen::*;
use velo_ir::{OptLevel, Program, SourcePoint};

const SOURCE: &str = "struct Pair:
    x: Int
    y: Int

fn adjust(value: Int) -> Int:
    let pair = Pair(value, 3)
    if value > 1:
        let twice = pair.x * 2
        return twice + pair.y
    return 4

fn main():
    print(adjust(8))
";
fn debug() -> Program {
    let checked = velo_sema::analyze(&velo_parser::parse(SOURCE).unwrap());
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    velo_ir::lower_debug(&checked, "main", &|pos| {
        let before = &SOURCE[..pos];
        SourcePoint {
            line: before.matches('\n').count() as u32 + 1,
            column: before.rsplit('\n').next().unwrap().len() as u32 + 1,
            path: "symbols.vl".into(),
        }
    })
    .unwrap()
}

fn emit(t: NativeTarget) -> Vec<u8> {
    emit_target_object(
        &debug(),
        OptLevel::O0,
        t,
        &BTreeMap::new(),
        &SourceMap::new(),
        &mut Listings::default(),
        TargetCpu::Generic,
    )
    .unwrap()
}
#[test]
fn relocated_statements_types_and_scopes() {
    for t in NativeTarget::ALL {
        let bytes = emit(t);
        let obj = object::File::parse(&bytes[..]).unwrap();
        for name in [".debug_line", ".debug_info", ".debug_ranges", ".debug_loc"] {
            let section = obj
                .section_by_name(name)
                .unwrap_or_else(|| panic!("{t:?} missing {name}"));
            assert!(section.relocations().next().is_some(), "{t:?} {name}");
        }
        if t == NativeTarget::WindowsX86_64 {
            let s = obj.section_by_name(".debug$S").unwrap();
            assert!(s.relocations().count() >= 8);
            assert!(s.data().unwrap().windows(5).any(|x| x == b"twice"));
            assert!(
                obj.section_by_name(".debug$T")
                    .unwrap()
                    .data()
                    .unwrap()
                    .windows(4)
                    .any(|x| x == b"Pair")
            );
        }
        let dwarf = gimli::Dwarf::load(|id| -> Result<_, gimli::Error> {
            let data = obj
                .section_by_name(id.name())
                .map_or(&[][..], |s| s.data().unwrap());
            Ok(gimli::EndianSlice::new(data, gimli::LittleEndian))
        })
        .unwrap();
        let unit = dwarf.unit(dwarf.units().next().unwrap().unwrap()).unwrap();
        let mut entries = unit.entries();
        let mut tags = Vec::new();
        while let Some((_, e)) = entries.next_dfs().unwrap() {
            tags.push(e.tag());
            if matches!(
                e.tag(),
                gimli::DW_TAG_variable | gimli::DW_TAG_formal_parameter
            ) {
                assert!(e.attr(gimli::DW_AT_location).unwrap().is_some());
            }
        }
        for tag in [
            gimli::DW_TAG_formal_parameter,
            gimli::DW_TAG_lexical_block,
            gimli::DW_TAG_member,
            gimli::DW_TAG_variable,
        ] {
            assert!(tags.contains(&tag), "{t:?} {tag:?} {tags:?}");
        }
        assert_eq!(
            tags.iter()
                .filter(|&&t| t == gimli::DW_TAG_subprogram)
                .count(),
            2
        );
        let mut rows = unit.line_program.unwrap().rows();
        let mut lines = Vec::new();
        while let Some((_, row)) = rows.next_row().unwrap() {
            if !row.end_sequence() {
                if let Some(line) = row.line() {
                    lines.push(line.get());
                }
            }
        }
        for line in [6, 7, 8, 9, 10, 13] {
            assert!(lines.contains(&line), "{t:?} {lines:?}");
        }
    }
}

#[derive(Default)]
struct Cache {
    objects: BTreeMap<[u8; 32], Vec<u8>>,
    hits: usize,
}
impl ObjectCache for Cache {
    fn load(&mut self, _: &str, key: &[u8; 32]) -> Option<Vec<u8>> {
        let object = self.objects.get(key)?;
        self.hits += 1;
        Some(object.clone())
    }
    fn store(&mut self, _: &str, key: &[u8; 32], bytes: &[u8]) {
        self.objects.insert(*key, bytes.to_vec());
    }
}
#[test]
fn cache_keeps_function_relative_debug_data_and_separates_non_debug() {
    let mut cache = Cache::default();
    let compile = |p: &Program, c: &mut Cache| {
        emit_cached_object(
            p,
            OptLevel::O0,
            &SourceMap::new(),
            &mut Listings::default(),
            TargetCpu::Generic,
            None,
            c,
        )
        .unwrap()
    };
    let program = debug();
    let original = compile(&program, &mut cache);
    assert_eq!(cache.hits, 0);
    let hit = compile(&program, &mut cache);
    assert_eq!(cache.hits, program.functions.len());
    assert_eq!(original, hit);
    let clean =
        velo_ir::lower_program(&velo_sema::analyze(&velo_parser::parse(SOURCE).unwrap())).unwrap();
    let no_debug = compile(&clean, &mut cache);
    assert_eq!(cache.hits, program.functions.len());
    assert!(
        object::File::parse(&no_debug[..])
            .unwrap()
            .section_by_name(".debug_info")
            .is_none()
    );
}

#[test]
fn compact_elf_preserves_and_fixes_dwarf_addresses() {
    let target = NativeTarget::LinuxX86_64;
    let obj = emit(target);
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("debug-linux-{}", std::process::id()));
    link_target(target, &obj, None, &out).unwrap();
    let bytes = fs::read(&out).unwrap();
    fs::remove_file(out).unwrap();
    let image = object::File::parse(&bytes[..]).unwrap();
    let text = image.section_by_name(".text").unwrap();
    let code = text.address()..text.address() + text.size();
    let dwarf = gimli::Dwarf::load(|id| -> Result<_, gimli::Error> {
        let data = image
            .section_by_name(id.name())
            .map_or(&[][..], |s| s.data().unwrap());
        Ok(gimli::EndianSlice::new(data, gimli::LittleEndian))
    })
    .unwrap();
    let unit = dwarf.unit(dwarf.units().next().unwrap().unwrap()).unwrap();
    let mut entries = unit.entries();
    let mut ranges = Vec::new();
    while let Some((_, entry)) = entries.next_dfs().unwrap() {
        if entry.tag() == gimli::DW_TAG_subprogram {
            let r = dwarf
                .die_ranges(&unit, entry)
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            assert!(code.contains(&r.begin) && r.begin < r.end && r.end <= code.end);
            ranges.push(r.begin..r.end);
        }
        if let Some(location) = entry.attr_value(gimli::DW_AT_location).unwrap() {
            let live = dwarf
                .attr_locations(&unit, location)
                .unwrap()
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            assert!(code.contains(&live.range.begin));
            assert!(live.range.begin < live.range.end);
        }
    }
    assert_eq!(ranges.len(), 2);
    let mut rows = unit.line_program.unwrap().rows();
    while let Some((_, row)) = rows.next_row().unwrap() {
        if !row.end_sequence() {
            assert!(ranges.iter().any(|r| r.contains(&row.address())));
        }
    }
}

#[cfg(target_env = "msvc")]
#[test]
fn windows_linker_publishes_source_symbols() {
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pdb {}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("debug symbols.exe");
    let pdb = exe.with_extension("pdb");
    let obj = build_aot(&debug(), OptLevel::O0, &exe).unwrap();
    let data = fs::read(&pdb).unwrap();
    assert!(data.starts_with(b"Microsoft"));
    for name in ["symbols.vl", "twice", "adjust", "Pair"] {
        assert!(
            data.windows(name.len()).any(|s| s == name.as_bytes()),
            "missing {name}"
        );
    }
    let exe_data = fs::read(&exe).unwrap();
    let file = object::File::parse(&exe_data[..]).unwrap();
    assert!(
        file.pdb_info()
            .unwrap()
            .unwrap()
            .path()
            .ends_with(b"debug symbols.pdb")
    );
    let out = std::process::Command::new(&exe).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "19");
    for path in [exe, pdb, obj] {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
