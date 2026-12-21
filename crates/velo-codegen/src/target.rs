//! Explicit target descriptions. Never infer a file's ABI from its suffix.
mod archive;
pub(crate) mod elf;
mod runtime;
pub use archive::{compact_runtime_archive, linux_runtime_archive, validate_target_archive};
use object::{
    Architecture, BinaryFormat, Object, ObjectKind, ObjectSection, ObjectSegment, ObjectSymbol,
    SectionKind, SymbolKind,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    str::FromStr,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeTarget {
    WindowsX86_64,
    LinuxX86_64,
    MacosArm64,
}

impl NativeTarget {
    pub const ALL: [Self; 3] = [Self::WindowsX86_64, Self::LinuxX86_64, Self::MacosArm64];
    pub const fn name(self) -> &'static str {
        match self {
            Self::WindowsX86_64 => "windows-x86_64",
            Self::LinuxX86_64 => "linux-x86_64",
            Self::MacosArm64 => "macos-arm64",
        }
    }
    pub const fn triple(self) -> &'static str {
        match self {
            Self::WindowsX86_64 => "x86_64-pc-windows-msvc",
            Self::LinuxX86_64 => "x86_64-unknown-linux-gnu",
            Self::MacosArm64 => "aarch64-apple-darwin",
        }
    }
    pub const fn is_host(self) -> bool {
        match self {
            Self::WindowsX86_64 => cfg!(all(
                target_os = "windows",
                target_arch = "x86_64",
                target_env = "msvc"
            )),
            Self::LinuxX86_64 => cfg!(all(target_os = "linux", target_arch = "x86_64")),
            Self::MacosArm64 => cfg!(all(target_os = "macos", target_arch = "aarch64")),
        }
    }
    pub const fn object_extension(self) -> &'static str {
        match self {
            Self::WindowsX86_64 => "obj",
            _ => "o",
        }
    }
    pub const fn archive_name(self) -> &'static str {
        match self {
            Self::WindowsX86_64 => "velo_rt.lib",
            _ => "libvelo_rt.a",
        }
    }
    pub const fn linker_env(self) -> &'static str {
        match self {
            Self::WindowsX86_64 => "VELO_LINKER_WINDOWS_X86_64",
            Self::LinuxX86_64 => "VELO_LINKER_LINUX_X86_64",
            Self::MacosArm64 => "VELO_LINKER_MACOS_ARM64",
        }
    }
    fn format(self, executable: bool) -> (Architecture, BinaryFormat) {
        match self {
            Self::WindowsX86_64 => (
                Architecture::X86_64,
                if executable {
                    BinaryFormat::Pe
                } else {
                    BinaryFormat::Coff
                },
            ),
            Self::LinuxX86_64 => (Architecture::X86_64, BinaryFormat::Elf),
            Self::MacosArm64 => (Architecture::Aarch64, BinaryFormat::MachO),
        }
    }
    fn symbol<'a>(self, s: &'a str) -> &'a str {
        if self == Self::MacosArm64 {
            s.strip_prefix('_').unwrap_or(s)
        } else {
            s
        }
    }
}

impl FromStr for NativeTarget {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|t| t.name() == s || t.triple() == s)
            .ok_or_else(|| format!("unsupported native target: {s}"))
    }
}

pub(super) fn parse(
    target: NativeTarget,
    bytes: &[u8],
    binary: bool,
) -> Result<object::File<'_>, String> {
    let file = object::File::parse(bytes)
        .map_err(|e| format!("{}: invalid file header: {e}", target.name()))?;
    let (arch, format) = target.format(binary);
    // COFF headers themselves have 32-bit offsets even on AMD64.
    if file.format() != format
        || file.architecture() != arch
        || !file.is_little_endian()
        || (format != BinaryFormat::Coff && !file.is_64())
    {
        return Err(format!(
            "{}: expected {format:?} {arch:?}, got {:?} {:?}",
            target.name(),
            file.format(),
            file.architecture()
        ));
    }
    if !binary && file.kind() != ObjectKind::Relocatable {
        return Err(format!("{}: expected relocatable object", target.name()));
    }
    Ok(file)
}

/// Require all requested public symbols to be definitions in executable code.
pub fn validate_target_object(
    target: NativeTarget,
    bytes: &[u8],
    exports: &BTreeMap<String, String>,
) -> Result<(), String> {
    let file = parse(target, bytes, false)?;
    let mut names = BTreeSet::new();
    for symbol in file
        .symbols()
        .filter(|s| s.is_definition() && s.is_global() && s.kind() == SymbolKind::Text)
    {
        let name = target.symbol(symbol.name().map_err(|e| e.to_string())?);
        let index = symbol
            .section_index()
            .ok_or_else(|| format!("{name}: missing code section"))?;
        let section = file.section_by_index(index).map_err(|e| e.to_string())?;
        let data = section.data().map_err(|e| e.to_string())?;
        if name.is_empty()
            || section.kind() != SectionKind::Text
            || !symbol
                .address()
                .checked_sub(section.address())
                .is_some_and(|a| a < data.len() as u64 && symbol.size() <= data.len() as u64 - a)
            || !names.insert(name)
        {
            return Err(format!("invalid or duplicate exported function: {name}"));
        }
    }
    if exports.is_empty() && !names.contains("velo_main") {
        return Err("object has no velo_main entry point".into());
    }
    for symbol in exports.values() {
        if !names.contains(symbol.as_str()) {
            return Err(format!("missing exported function: {symbol}"));
        }
    }
    Ok(())
}

pub fn validate_target_binary(target: NativeTarget, bytes: &[u8]) -> Result<(), String> {
    let file = parse(target, bytes, true)?;
    let kind = file.kind();
    if kind != ObjectKind::Executable
        && !(target == NativeTarget::LinuxX86_64 && kind == ObjectKind::Dynamic)
    {
        return Err(format!(
            "{}: expected executable, got {kind:?}",
            target.name()
        ));
    }
    let mut executable = false;
    for seg in file.segments() {
        let data = seg.data().map_err(|e| e.to_string())?;
        let has_code = match seg.flags() {
            object::SegmentFlags::Elf { p_flags } => p_flags & object::elf::PF_X != 0,
            object::SegmentFlags::Coff { characteristics } => {
                characteristics & object::pe::IMAGE_SCN_MEM_EXECUTE != 0
            }
            object::SegmentFlags::MachO { initprot, .. } => {
                initprot & object::macho::VM_PROT_EXECUTE != 0
            }
            _ => false,
        };
        // Mach-O LC_MAIN entryoff is file-relative. LC_UNIXTHREAD images
        // may instead carry the entry in thread state.
        let start = if target == NativeTarget::MacosArm64 {
            seg.file_range().0
        } else {
            seg.address()
        };
        executable |= has_code
            && !data.is_empty()
            && file
                .entry()
                .checked_sub(start)
                .is_some_and(|offset| offset < data.len() as u64);
    }
    if !executable {
        return Err(format!(
            "{}: entry is not in an executable segment",
            target.name()
        ));
    }
    Ok(())
}
