//! Deterministic single-member sysroot archives. No ar/lib.exe dependency.
use super::*;
use object::read::archive::ArchiveFile;
use std::io::Write;

pub fn validate_target_archive(target: NativeTarget, bytes: &[u8]) -> Result<(), String> {
    let archive =
        ArchiveFile::parse(bytes).map_err(|e| format!("invalid {} archive: {e}", target.name()))?;
    let mut has_runtime = false;
    for member in archive.members() {
        let member = member.map_err(|e| e.to_string())?;
        let data = member.data(bytes).map_err(|e| e.to_string())?;
        if member.name().ends_with(b".rmeta") {
            continue;
        }
        // COFF archive import records are shorter than ordinary .obj files.
        if target == NativeTarget::WindowsX86_64
            && data.starts_with(&[0, 0, 255, 255, 0, 0, 0x64, 0x86])
        {
            continue;
        }
        let file = parse(target, data, false)
            .map_err(|e| format!("{}: {e}", String::from_utf8_lossy(member.name())))?;
        if !has_runtime {
            has_runtime = file.symbols().any(|s| {
                s.is_global()
                    && s.is_definition()
                    && s.name()
                        .is_ok_and(|n| target.symbol(n) == "velo_print_word")
            });
        }
    }
    if !has_runtime {
        return Err(format!(
            "{} archive does not define velo_print_word",
            target.name()
        ));
    }
    Ok(())
}

pub fn linux_runtime_archive() -> Result<Vec<u8>, String> {
    compact_runtime_archive(NativeTarget::LinuxX86_64)
}

fn member(out: &mut Vec<u8>, name: &str, data: &[u8]) {
    writeln!(
        out,
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}\x60",
        0,
        0,
        0,
        "100644",
        data.len()
    )
    .unwrap();
    out.extend_from_slice(data);
    if out.len() % 2 != 0 {
        out.push(b'\n');
    }
}

/// The compact runtime uses the target calling convention and does not
/// require a Rust standard library installation for that target.
pub fn compact_runtime_archive(target: NativeTarget) -> Result<Vec<u8>, String> {
    let obj = runtime::object(target)?;
    let file = parse(target, &obj, false)?;
    let mut table = Vec::new();
    let mut offsets = Vec::new();
    let names = file
        .symbols()
        .filter(|s| s.is_global() && s.is_definition())
        .map(|s| s.name_bytes().map_err(|e| e.to_string()))
        .collect::<Result<BTreeSet<_>, _>>()?;
    for name in names {
        offsets.push(table.len() as u32);
        table.extend_from_slice(name);
        table.push(0);
    }
    let mut out = b"!<arch>\n".to_vec();
    let count = offsets.len() as u32;
    if target == NativeTarget::MacosArm64 {
        // BSD ranlib, little-endian string offsets and archive offsets.
        let mut index = Vec::new();
        table.resize(table.len().next_multiple_of(8), 0);
        let start = 68 + 8 + 8 * count + table.len() as u32;
        index.extend((8 * count).to_le_bytes());
        for offset in offsets {
            index.extend(offset.to_le_bytes());
            index.extend(start.to_le_bytes());
        }
        index.extend((table.len() as u32).to_le_bytes());
        index.extend(table);
        member(&mut out, "__.SYMDEF", &index);
        member(&mut out, "velo_rt.o", &obj);
    } else {
        // System V symbol index, also the first COFF linker member.
        let mut index = Vec::new();
        let coff = target == NativeTarget::WindowsX86_64;
        let mut start = (68 + 4 + 4 * count + table.len() as u32).next_multiple_of(2);
        if coff {
            start += (60 + 12 + 2 * count + table.len() as u32).next_multiple_of(2);
        }
        index.extend(count.to_be_bytes());
        for _ in offsets {
            index.extend(start.to_be_bytes());
        }
        index.extend_from_slice(&table);
        member(&mut out, "/", &index);
        if coff {
            index.clear();
            index.extend(1u32.to_le_bytes());
            index.extend(start.to_le_bytes());
            index.extend(count.to_le_bytes());
            for _ in 0..count {
                index.extend(1u16.to_le_bytes());
            }
            index.extend(table);
            member(&mut out, "/", &index);
        }
        member(
            &mut out,
            if coff { "velo_rt.obj/" } else { "velo_rt.o/" },
            &obj,
        );
    }
    validate_target_archive(target, &out)?;
    Ok(out)
}
