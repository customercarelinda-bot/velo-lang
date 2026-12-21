//! Studio's offline x64 Windows linker. Its input is the normal Cranelift
//! COFF file, not IR or Velo source. Only the matching, prelinked Rust runtime
//! template from the compiler directory supplies external symbols.
//!
//! Keep the runtime's import, TLS and exception tables at their existing RVAs.
//! Append independently protected Velo sections and extend base relocations so
//! the Windows loader can randomize the entire image. Debug records remain in
//! the original .obj; Velo's DAP uses the executable's native debug probes.
use object::{
    Architecture, Object, ObjectSection, ObjectSymbol, RelocationKind, RelocationTarget,
    SectionIndex, SectionKind,
    read::{coff::CoffFile, pe::PeFile64},
};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};

type Result<T> = std::result::Result<T, String>;

/// A regular CLI or an explicit non-bundled runtime keeps the existing driver.
pub(super) fn try_link(archive: &Path, input: &[u8], output: &Path) -> Result<bool> {
    let exe = std::env::current_exe().map_err(describe)?;
    let template = exe.with_file_name("velo-host.pe");
    if !template.is_file()
        || fs::canonicalize(archive).map_err(describe)?
            != fs::canonicalize(exe.with_file_name("velo_rt.lib")).map_err(describe)?
    {
        return Ok(false);
    }
    let bytes = fs::read(template).map_err(describe)?;
    let linked = link(&bytes, input).map_err(|e| format!("Velo Studio PE linker: {e}"))?;
    fs::write(output, linked).map_err(describe)?;
    Ok(true)
}

fn describe(error: impl std::fmt::Display) -> String {
    error.to_string()
}
const INVALID: &str = "invalid Velo runtime template";
const TOO_BIG: &str = "PE image or displacement exceeds 2 GiB";
const BLOCK: usize = 4096;

fn align(n: usize, alignment: usize) -> Result<usize> {
    let size = n.next_multiple_of(alignment);
    if size > i32::MAX as usize {
        return Err(TOO_BIG.into());
    }
    Ok(size)
}

fn word(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).ok_or(INVALID)?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
}

fn set(data: &mut [u8], at: usize, n: u32) {
    data[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

struct Image {
    bytes: Vec<u8>,
    opt: usize,
    rva: usize,
    length: usize,
    headers: usize,
}

// PE32+ optional header, DataDirectory[IMAGE_DIRECTORY_ENTRY_BASERELOC].
const BASE_RELOC: usize = 112 + 5 * 8;
impl Image {
    fn append(
        &mut self,
        section: &[u8],
        size: usize,
        name: &[u8],
        flags: u32,
    ) -> Result<(usize, usize)> {
        let header = self.opt + 240 + self.length * 40;
        if header + 40 > self.headers {
            return Err("not enough PE section headers".into());
        }
        let size = size.max(section.len());
        let padded = align(size, 512)?;
        let start = self.bytes.len();
        let rva = self.rva;
        self.rva = align(rva + size, BLOCK)?;
        let end = align(start + padded, 512)?;
        let a = &mut self.bytes;
        a[header..header + 40].fill(0);
        a[header..header + name.len()].copy_from_slice(name);
        set(a, header + 8, size as u32);
        set(a, header + 12, rva as u32);
        set(a, header + 16, padded as u32);
        set(a, header + 20, start as u32);
        set(a, header + 36, flags);
        a.extend_from_slice(section);
        a.resize(end, 0);

        self.length += 1;
        a[self.opt - 18..self.opt - 16].copy_from_slice(&(self.length as u16).to_le_bytes());
        set(a, self.opt + 56, self.rva as u32);
        let total = self.opt + if flags & 0x20 != 0 { 4 } else { 8 };
        let n = word(a, total)?.checked_add(padded as u32).ok_or(TOO_BIG)?;
        set(a, total, n);
        Ok((rva, start))
    }
}

fn base_relocs(original: &[u8], pages: BTreeMap<u32, Vec<u16>>) -> Vec<u8> {
    let mut data = original.to_vec();
    for (page, mut offsets) in pages {
        if offsets.len() % 2 != 0 {
            offsets.push(0); // IMAGE_REL_BASED_ABSOLUTE padding.
        }
        data.extend(page.to_le_bytes());
        data.extend((8 + offsets.len() as u32 * 2).to_le_bytes());
        for offset in offsets {
            data.extend(offset.to_le_bytes());
        }
    }
    data
}

fn link(template: &[u8], input: &[u8]) -> Result<Vec<u8>> {
    let i = template
        .windows(2)
        .take(128 * 1024)
        .position(|v| v == b"\n\n")
        .ok_or(INVALID)?;
    let mut catalog = std::str::from_utf8(&template[..i])
        .map_err(describe)?
        .lines();
    if catalog.next() != Some("Velo Studio PE x64, words ABI 4") {
        return Err(INVALID.into());
    }
    let raw = &template[i + 2..];
    let host = PeFile64::parse(raw).map_err(describe)?;
    let obj: CoffFile<'_> = CoffFile::parse(input).map_err(describe)?;
    if host.architecture() != Architecture::X86_64 || obj.architecture() != Architecture::X86_64 {
        return Err("expected x64 COFF and x64 PE".into());
    }
    let base = host.relative_address_base();
    let code = host.section_by_name(".text").ok_or(INVALID)?;
    let mut symbols = HashMap::new();
    for line in catalog {
        let (rva, name) = line.split_once(' ').ok_or(INVALID)?;
        let rva: u32 = rva.parse().map_err(describe)?;
        if !(code.address()..code.address() + code.size()).contains(&(base + rva as u64))
            || symbols.insert(name, rva as usize).is_some()
        {
            return Err(INVALID.into());
        }
    }
    if velo_rt::runtime_symbols().any(|(name, _)| !symbols.contains_key(name)) {
        return Err("outdated runtime template, reinstall the matching Studio tools".into());
    }
    let opt = host.dos_header().nt_headers_offset() as usize + 24;
    let headers = word(raw, opt + 60)? as usize;
    let rva = word(raw, opt + 56)? as usize;
    if word(raw, opt + 32)? != BLOCK as u32
        || word(raw, opt + 36)? != 512
        || word(raw, opt - 4)? & 65535 != 240
        || headers > raw.len()
        || rva % BLOCK != 0
        || raw.len() % 512 != 0
        || word(raw, opt + 108)? < 6
    {
        return Err(INVALID.into());
    }
    // Windows inserts a new .rsrc immediately before .reloc. Any code after
    // that section would move when installing an icon, invalidating .vstart
    // and the addresses encoded in Velo's COFF relocations. Reuse the last
    // section slot, then write exactly one merged .reloc at the very end.
    let reloc = host.section_by_name(".reloc").ok_or(INVALID)?;
    let dir = opt + BASE_RELOC;
    let length = reloc.index().0 - 1;
    let slot = opt + 240 + length * 40;
    let offset = word(raw, slot + 20)? as usize;
    let padded = word(raw, slot + 16)?;
    let reloc_rva = word(raw, dir)? as usize;
    if length + 1 != host.sections().count()
        || reloc.address() != base + reloc_rva as u64
        || reloc_rva % BLOCK != 0
        || align(reloc_rva + reloc.size() as usize, BLOCK)? != rva
        || offset < headers
        || offset % 512 != 0
        || offset + padded as usize != raw.len()
    {
        return Err(INVALID.into());
    }
    let original = reloc
        .data()
        .map_err(describe)?
        .get(..word(raw, dir + 4)? as usize)
        .ok_or(INVALID)?;
    let mut image = Image {
        bytes: raw[..offset].to_vec(),
        opt,
        rva: reloc_rva,
        length,
        headers,
    };
    let initialized = word(raw, opt + 8)?.checked_sub(padded).ok_or(INVALID)?;
    set(&mut image.bytes, opt + 8, initialized);
    let marker = host.section_by_name(".vstart").ok_or(INVALID)?;
    let (location, _) = marker.file_range().ok_or(INVALID)?;
    if word(&image.bytes, location as usize)? != u32::from_le_bytes(*b"VST4") {
        return Err(INVALID.into());
    }
    // Entry offset becomes immutable in the final image.
    let header = opt + 240 + (marker.index().0 - 1) * 40;
    if raw.get(header..header + 7) != Some(b".vstart") {
        return Err(INVALID.into());
    }
    set(&mut image.bytes, header + 36, 0x40000040);
    let mut sections = HashMap::<SectionIndex, (usize, usize)>::new();
    for s in obj.sections() {
        if s.size() == 0 || s.name().map_err(describe)?.starts_with(".debug") {
            continue;
        }
        let (name, flags): (&[u8], u32) = match s.kind() {
            SectionKind::Text => (b".vtext", 0x60000020),
            SectionKind::ReadOnlyData => (b".vconst", 0x40000040),
            SectionKind::Data | SectionKind::UninitializedData => (b".vdata", 0xc0000040),
            SectionKind::Linker | SectionKind::Other => continue,
            _ => {
                return Err(format!(
                    "unsupported COFF section {}",
                    s.name().map_err(describe)?
                ));
            }
        };
        if s.align() > BLOCK as u64 {
            return Err("unsupported over-aligned object".into());
        }
        let data = s.data().map_err(describe)?;
        let layout = image.append(data, s.size() as usize, name, flags)?;
        sections.insert(s.index(), layout);
    }
    let entry = obj
        .symbol_by_name("velo_main")
        .ok_or("COFF input has no velo_main")?;
    let index = entry.section_index().ok_or("missing entry definition")?;
    let text = obj.section_by_index(index).map_err(describe)?;
    if text.kind() != SectionKind::Text || entry.address() >= text.size() {
        return Err("invalid entry point".into());
    }
    let start = sections.get(&index).ok_or("missing code section")?.0 + entry.address() as usize;
    set(&mut image.bytes, location as usize, start as u32);

    let mut pages = BTreeMap::<u32, Vec<u16>>::new();
    for s in obj.sections() {
        let Some(&(rva, file)) = sections.get(&s.index()) else {
            continue;
        };
        for (offset, rel) in s.relocations() {
            let RelocationTarget::Symbol(id) = rel.target() else {
                return Err("invalid COFF symbol reference".into());
            };
            let symbol = obj.symbol_by_index(id).map_err(describe)?;
            let target = if let Some(index) = symbol.section_index() {
                let &(section, _) = sections.get(&index).ok_or("reference to missing section")?;
                if symbol.address() > obj.section_by_index(index).map_err(describe)?.size() {
                    return Err("invalid COFF symbol offset".into());
                }
                section + symbol.address() as usize
            } else {
                let name = symbol.name().map_err(describe)?;
                *symbols
                    .get(name)
                    .ok_or_else(|| format!("unresolved runtime import {name}"))?
            };
            let at = file + offset as usize;
            let site = rva + offset as usize;
            if offset + u64::from(rel.size()) / 8 > s.size() {
                return Err("relocation past end of section".into());
            }
            let a = &mut image.bytes;
            match (rel.kind(), rel.size()) {
                (RelocationKind::Relative, 32) | (RelocationKind::ImageOffset, 32) => {
                    let addend = word(a, at)? as i32 as i64 + rel.addend();
                    let value = target as i64 + addend
                        - if rel.kind() == RelocationKind::Relative {
                            site as i64
                        } else {
                            0
                        };
                    set(a, at, i32::try_from(value).map_err(|_| TOO_BIG)? as u32);
                }
                (RelocationKind::Absolute, 64) => {
                    let old = u64::from_le_bytes(a[at..at + 8].try_into().unwrap());
                    let value = (base + target as u64)
                        .wrapping_add(old)
                        .wrapping_add_signed(rel.addend());
                    a[at..at + 8].copy_from_slice(&value.to_le_bytes());
                    // IMAGE_REL_BASED_DIR64 in a 4 KiB relocation page.
                    pages
                        .entry(site as u32 & !0xfff)
                        .or_default()
                        .push(0xa000 | (site as u16 & 0xfff));
                }
                _ => return Err(format!("unsupported COFF relocation {rel:?}")),
            }
        }
    }
    let data = base_relocs(original, pages);
    let (rva, _) = image.append(&data, data.len(), b".reloc", 0x42000040)?;
    set(&mut image.bytes, dir, rva as u32);
    set(&mut image.bytes, dir + 4, data.len() as u32);
    set(&mut image.bytes, opt + 64, 0); // optional PE checksum
    PeFile64::parse(&*image.bytes).map_err(describe)?;
    Ok(image.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_images_fail_closed() {
        for bytes in [
            b"".as_slice(),
            b"Velo Studio PE x64, words ABI 4\n\nMZ",
            b"old runtime\n\n",
        ] {
            assert!(link(bytes, &[]).is_err());
        }
    }
    #[test]
    fn dir64_blocks_are_aligned_and_ordered() {
        let data = base_relocs(
            &[1, 2, 3, 4],
            BTreeMap::from([(8192, vec![0xa031]), (4096, vec![0xa023, 0xa056])]),
        );
        assert_eq!(word(&data, 4).unwrap(), 4096);
        assert_eq!(word(&data, 8).unwrap(), 12);
        assert_eq!(word(&data, 16).unwrap(), 8192);
        assert_eq!(word(&data, 20).unwrap(), 12);
        assert_eq!(word(&data, 24).unwrap(), 0xa031);
        assert_eq!(data.len(), 28);
    }
}
