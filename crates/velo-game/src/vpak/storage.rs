//! The web host mounts a downloaded archive. Native games read just the
//! index from the running executable, then seek to individual payloads.
//! Neither path extracts files into a temporary directory.
use super::*;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Cursor, Seek, SeekFrom},
    sync::OnceLock,
};

struct Mounted {
    index: Index,
    source: Source,
}

enum Source {
    Memory(Vec<u8>),
    #[cfg(not(target_arch = "wasm32"))]
    Executable {
        file: Mutex<File>,
        base: u64,
    },
}

static MOUNT: OnceLock<Mounted> = OnceLock::new();

/// Register an immutable archive before creating game resources.
pub fn mount(bytes: Vec<u8>) -> Result<(), String> {
    let index = Index::parse(bytes.as_slice(), bytes.len()).map_err(|e| e.to_string())?;
    MOUNT
        .set(Mounted {
            index,
            source: Source::Memory(bytes),
        })
        .map_err(|_| "a VPAK is already mounted".to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn bounds(file: &mut (impl Read + Seek)) -> io::Result<Option<(u64, u64)>> {
    let length = file.seek(SeekFrom::End(0))?;
    if length < 16 {
        return Ok(None);
    }
    file.seek(SeekFrom::End(-16))?;
    let mut footer = [0; 16];
    file.read_exact(&mut footer)?;
    if &footer[8..] != FOOTER {
        return Ok(None);
    }
    let size = u64::from_le_bytes(footer[..8].try_into().unwrap());
    if size > length - 16 || size > MAX_PACK as u64 {
        return Err(invalid("invalid embedded VPAK length"));
    }
    Ok(Some((length - 16 - size, size)))
}

/// Only read the bounded version field. No archive, graphics or audio setup
/// is needed to report a failure in any of those subsystems.
#[cfg(not(target_arch = "wasm32"))]
pub fn game_version(mut file: impl Read + Seek) -> io::Result<Option<String>> {
    let Some((base, _)) = bounds(&mut file)? else {
        return Ok(None);
    };
    let Some(offset) = base.checked_sub(10) else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(offset))?;
    let mut header = [0; 10];
    file.read_exact(&mut header)?;
    if &header[2..] != VERSION_TAG {
        return Ok(None);
    }
    let len = u16::from_le_bytes([header[0], header[1]]);
    file.seek(SeekFrom::Start(
        offset
            .checked_sub(u64::from(len))
            .ok_or_else(|| invalid("invalid game version length"))?,
    ))?;
    let mut version = vec![0; usize::from(len)];
    file.read_exact(&mut version)?;
    let value = String::from_utf8(version).map_err(|_| invalid("invalid game version"))?;
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err(invalid("invalid game version"));
    }
    Ok(Some(value))
}

#[cfg(not(target_arch = "wasm32"))]
fn embedded(mut file: File) -> io::Result<Option<Mounted>> {
    let Some((base, size)) = bounds(&mut file)? else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(base))?;
    let index = Index::parse((&mut file).take(size), size as usize)?;
    Ok(Some(Mounted {
        index,
        source: Source::Executable {
            file: Mutex::new(file),
            base,
        },
    }))
}

fn mounted() -> io::Result<Option<&'static Mounted>> {
    if let Some(mount) = MOUNT.get() {
        return Ok(Some(mount));
    }
    #[cfg(target_arch = "wasm32")]
    return Ok(None);
    #[cfg(not(target_arch = "wasm32"))]
    {
        static EXE: OnceLock<io::Result<Option<Mounted>>> = OnceLock::new();
        EXE.get_or_init(|| {
            // A normal non-game program may run after unlink or without read
            // permission on itself. Keep its existing filesystem behavior.
            let Ok(file) = std::env::current_exe().and_then(File::open) else {
                return Ok(None);
            };
            embedded(file)
        })
        .as_ref()
        .map(Option::as_ref)
        .map_err(|e| invalid(e.to_string()))
    }
}

fn lookup(path: &Path) -> io::Result<Option<(&'static Mounted, String)>> {
    let Some(mount) = mounted()? else {
        return Ok(None);
    };
    Ok(mount.index.resolve(path)?.map(|k| (mount, k)))
}

fn missing(key: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("VPAK asset missing: {key}"),
    )
}

pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let path = path.as_ref();
    match lookup(path)? {
        Some((m, key)) if m.index.entries.contains_key(&key) || m.index.is_dir(&key) => {
            Ok(PathBuf::from(format!("{SCHEME}{key}")))
        }
        Some((_, key)) => Err(missing(&key)),
        None => fs::canonicalize(path),
    }
}

pub fn is_file(path: &str) -> bool {
    match lookup(Path::new(path)) {
        Ok(Some((m, key))) => m.index.entries.contains_key(&key),
        Ok(None) => Path::new(path).is_file(),
        Err(_) => false,
    }
}

pub fn is_dir(path: &str) -> bool {
    match lookup(Path::new(path)) {
        Ok(Some((m, key))) => m.index.is_dir(&key),
        Ok(None) => Path::new(path).is_dir(),
        Err(_) => false,
    }
}

pub fn exists(path: &str) -> bool {
    match lookup(Path::new(path)) {
        Ok(Some((m, key))) => m.index.entries.contains_key(&key) || m.index.is_dir(&key),
        Ok(None) => Path::new(path).exists(),
        Err(_) => false,
    }
}

/// Virtual directory entries in the caller's namespace. None delegates to disk.
pub fn directory(path: &str, recursive: bool) -> io::Result<Option<Vec<String>>> {
    let Some((m, key)) = lookup(Path::new(path))? else {
        return Ok(None);
    };
    if !m.index.is_dir(&key) {
        return Err(missing(&key));
    }
    let prefix = if key.is_empty() {
        key
    } else {
        format!("{key}/")
    };
    let mut entries = BTreeSet::new();
    for (name, _) in m.index.entries.range(prefix.clone()..) {
        let Some(tail) = name.strip_prefix(&prefix) else {
            break;
        };
        let mut entry = PathBuf::from(path);
        for part in tail.split('/') {
            entry.push(part);
            entries.insert(entry.to_string_lossy().into_owned());
            if !recursive {
                break;
            }
        }
    }
    Ok(Some(entries.into_iter().collect()))
}

/// A file-like handle shared by decoders and buffered standard-library I/O.
pub struct AssetFile(SourceFile);

enum SourceFile {
    File(File),
    Decoded(Cursor<Vec<u8>>),
    Borrowed(Cursor<&'static [u8]>),
    #[cfg(not(target_arch = "wasm32"))]
    Range {
        file: &'static Mutex<File>,
        start: u64,
        len: u64,
        pos: u64,
    },
}

impl Read for AssetFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.0 {
            SourceFile::File(f) => f.read(buf),
            SourceFile::Decoded(c) => c.read(buf),
            SourceFile::Borrowed(c) => c.read(buf),
            #[cfg(not(target_arch = "wasm32"))]
            SourceFile::Range {
                file,
                start,
                len,
                pos,
            } => {
                let n = buf.len().min(len.saturating_sub(*pos) as usize);
                if n == 0 {
                    return Ok(0);
                }
                let mut file = file
                    .lock()
                    .map_err(|_| io::Error::other("VPAK lock poisoned"))?;
                file.seek(SeekFrom::Start(*start + *pos))?;
                let count = file.read(&mut buf[..n])?;
                *pos += count as u64;
                Ok(count)
            }
        }
    }
}

impl Seek for AssetFile {
    fn seek(&mut self, how: SeekFrom) -> io::Result<u64> {
        match &mut self.0 {
            SourceFile::File(f) => f.seek(how),
            SourceFile::Decoded(c) => c.seek(how),
            SourceFile::Borrowed(c) => c.seek(how),
            #[cfg(not(target_arch = "wasm32"))]
            SourceFile::Range { len, pos, .. } => {
                *pos = match how {
                    SeekFrom::Start(offset) => Some(offset),
                    SeekFrom::Current(delta) => pos.checked_add_signed(delta),
                    SeekFrom::End(delta) => len.checked_add_signed(delta),
                }
                .ok_or_else(|| invalid("seek before start of VPAK entry"))?;
                Ok(*pos)
            }
        }
    }
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
impl symphonia::core::io::MediaSource for AssetFile {
    fn is_seekable(&self) -> bool {
        match &self.0 {
            SourceFile::File(f) => f.is_seekable(),
            _ => true,
        }
    }
    fn byte_len(&self) -> Option<u64> {
        match &self.0 {
            SourceFile::File(f) => f.byte_len(),
            SourceFile::Decoded(c) => c.byte_len(),
            SourceFile::Borrowed(c) => c.byte_len(),
            #[cfg(not(target_arch = "wasm32"))]
            SourceFile::Range { len, .. } => Some(*len),
        }
    }
}

fn open_inner(path: &Path, limit: Option<usize>) -> io::Result<AssetFile> {
    let Some((m, key)) = lookup(path)? else {
        let file = File::open(path)?;
        if let Some(n) = limit {
            let meta = file.metadata()?;
            if !meta.is_file() || meta.len() > n as u64 {
                return Err(invalid("invalid or oversized asset file"));
            }
        }
        return Ok(AssetFile(SourceFile::File(file)));
    };
    let e = *m.index.entries.get(&key).ok_or_else(|| missing(&key))?;
    if limit.is_some_and(|n| e.length > n) {
        return Err(invalid("oversized VPAK asset"));
    }
    let bytes = match &m.source {
        Source::Memory(bytes) => {
            let payload = &bytes[e.offset..e.offset + e.stored];
            if e.stored == e.length {
                // Web decoders seek directly in the mounted Wasm memory.
                if crc(payload) != e.crc {
                    return Err(invalid("corrupt VPAK asset"));
                }
                return Ok(AssetFile(SourceFile::Borrowed(Cursor::new(payload))));
            }
            e.decode(payload)?
        }
        #[cfg(not(target_arch = "wasm32"))]
        Source::Executable { file, base } => {
            let mut range = AssetFile(SourceFile::Range {
                file,
                start: base + e.offset as u64,
                len: e.stored as u64,
                pos: 0,
            });
            if e.stored == e.length {
                // Verify without copying a long background track into memory.
                let mut sum = flate2::CrcReader::new(&mut range);
                io::copy(&mut sum, &mut io::sink())?;
                if sum.crc().amount() as usize != e.length || sum.crc().sum() != e.crc {
                    return Err(invalid("corrupt VPAK asset"));
                }
                range.rewind()?;
                return Ok(range);
            }
            let mut data = vec![0; e.stored];
            range.read_exact(&mut data)?;
            e.decode(&data)?
        }
    };
    Ok(AssetFile(SourceFile::Decoded(Cursor::new(bytes))))
}

pub fn open(path: impl AsRef<Path>) -> io::Result<AssetFile> {
    open_inner(path.as_ref(), None)
}

fn collect_bytes(mut file: AssetFile, limit: usize) -> io::Result<Vec<u8>> {
    if let SourceFile::Decoded(c) = file.0 {
        return Ok(c.into_inner());
    }
    let mut data = Vec::new();
    (&mut file)
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(invalid("oversized asset"));
    }
    Ok(data)
}

pub fn read_limited(path: impl AsRef<Path>, limit: usize) -> io::Result<Vec<u8>> {
    collect_bytes(open_inner(path.as_ref(), Some(limit))?, limit)
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    collect_bytes(open(path)?, usize::MAX)
}
