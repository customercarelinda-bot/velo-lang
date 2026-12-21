//! VPAK v1. Little endian: magic, entry count, index length, index CRC32,
//! index and concatenated payloads. The index starts with the asset root name.
//! Each record stores three u32s (raw length, stored length, raw CRC32) and
//! then the relative path. All names are u16 byte counts followed by UTF-8.
//! A shorter stored length denotes one independent zlib stream.
//! No timestamps, host paths, directory order or random identifiers.
mod storage;
#[cfg(test)]
mod tests;

use flate2::{Compression, Crc, bufread::ZlibDecoder, write::ZlibEncoder};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub use storage::{
    canonicalize, directory, exists, is_dir, is_file, mount, open, read, read_limited,
};

const MAGIC: &[u8; 8] = b"VPAK\x01\r\n\x1a";
/// An executable may end with a vpak followed by its u64 size and this tag.
pub const FOOTER: &[u8; 8] = b"VPAKEND1";
// An optional application version precedes the pack so ordinary VPAK readers
// and the web build still see exactly the same assets and footer.
#[cfg(not(target_arch = "wasm32"))]
const VERSION_TAG: &[u8; 8] = b"VPLAYVER";

#[cfg(not(target_arch = "wasm32"))]
pub fn append_game(mut dst: impl Write, version: &str, pack: &[u8]) -> io::Result<()> {
    if version.is_empty() || version.chars().any(char::is_control) {
        return Err(invalid("invalid game version"));
    }
    let len = u16::try_from(version.len()).map_err(|_| invalid("game version too long"))?;
    dst.write_all(version.as_bytes())?;
    dst.write_all(&len.to_le_bytes())?;
    dst.write_all(VERSION_TAG)?;
    dst.write_all(pack)?;
    dst.write_all(&(pack.len() as u64).to_le_bytes())?;
    dst.write_all(FOOTER)
}

#[cfg(not(target_arch = "wasm32"))]
pub use storage::game_version;
/// Private resource shared by the Windows executable and the window title bar.
pub const ICON_ID: u16 = 0x564c;
const MAX_ENTRIES: usize = 100_000;
const MAX_INDEX: usize = 16 << 20;
const MAX_FILE: usize = 512 << 20;
const MAX_PACK: usize = 2 << 30;
const SCHEME: &str = "vpak:/";

fn crc(data: &[u8]) -> u32 {
    let mut sum = Crc::new();
    sum.update(data);
    sum.sum()
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn component(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0'])
}

fn put_name(out: &mut Vec<u8>, name: &str) -> Result<(), String> {
    let length = u16::try_from(name.len()).map_err(|_| "VPAK name too long")?;
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    Ok(())
}

fn collect(
    dir: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, PathBuf>,
    depth: u32,
) -> Result<(), String> {
    if depth > 128 {
        return Err("VPAK directory nesting exceeds 128 levels".into());
    }
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let label = entry.file_name();
        let label = label
            .to_str()
            .filter(|s| component(s))
            .ok_or_else(|| format!("invalid portable asset name: {}", path.display()))?;
        let name = format!("{prefix}{label}");
        let meta = checked_metadata(&path)?;
        if meta.is_dir() {
            collect(&path, &format!("{name}/"), files, depth + 1)?;
        } else if meta.is_file() {
            if meta.len() > MAX_FILE as u64 {
                return Err(format!("asset exceeds 512 MiB: {name}"));
            }
            if files.len() == MAX_ENTRIES {
                return Err("VPAK exceeds 100000 files".into());
            }
            files.insert(name, path);
        } else {
            return Err(format!("not a regular asset file: {name}"));
        }
    }
    Ok(())
}

fn checked_metadata(path: &Path) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(windows)]
    let link = std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0;
    #[cfg(not(windows))]
    let link = meta.is_symlink();
    if link {
        return Err(format!(
            "VPAK cannot include links or junctions: {}",
            path.display()
        ));
    }
    Ok(meta)
}

fn assemble(count: usize, index: Vec<u8>, mut data: Vec<u8>) -> Vec<u8> {
    // Reuse the payload allocation instead of making a second game-sized copy.
    let prefix = 20 + index.len();
    data.reserve_exact(prefix);
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&(count as u32).to_le_bytes());
    data.extend_from_slice(&(index.len() as u32).to_le_bytes());
    data.extend_from_slice(&crc(&index).to_le_bytes());
    data.extend_from_slice(&index);
    data.rotate_right(prefix);
    data
}

/// Create a valid asset archive for projects without an assets directory.
pub fn empty() -> Vec<u8> {
    assemble(0, b"\x06\x00assets".to_vec(), Vec::new())
}

/// Collect all regular files under one root, rejecting links, junctions and
/// non-portable path names. Keep large music tracks seekable inside the exe.
pub fn pack(root: &Path) -> Result<Vec<u8>, String> {
    if !checked_metadata(root)?.is_dir() {
        return Err(format!("expected an asset directory: {}", root.display()));
    }
    let mut files = BTreeMap::new();
    collect(root, "", &mut files, 0)?;
    let label = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("assets");
    if !component(label) {
        return Err(format!("invalid asset directory name: {label}"));
    }
    let mut index = Vec::new();
    put_name(&mut index, label)?;
    let count = files.len();
    let mut data = Vec::new();
    for (name, file) in files {
        let mut bytes = Vec::new();
        fs::File::open(&file)
            .and_then(|f| f.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        if bytes.len() > MAX_FILE {
            return Err(format!("asset exceeds 512 MiB: {name}"));
        }
        let ext = file.extension().unwrap_or_default().to_ascii_lowercase();
        let stream = bytes.len() >= 1024 * 1024
            && matches!(ext.to_str(), Some("mp3" | "ogg" | "flac" | "wav"));
        let compressed = if stream || bytes.len() < 16 {
            None
        } else {
            let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
            z.write_all(&bytes).map_err(|e| e.to_string())?;
            Some(z.finish().map_err(|e| e.to_string())?)
        };
        let payload = compressed
            .as_deref()
            .filter(|c| c.len() < bytes.len())
            .unwrap_or(&bytes);
        index.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        index.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        index.extend_from_slice(&crc(&bytes).to_le_bytes());
        put_name(&mut index, &name)?;
        if index.len() > MAX_INDEX || 20 + index.len() + data.len() + payload.len() > MAX_PACK {
            return Err("VPAK exceeds the 16 MiB index or 2 GiB archive limit".into());
        }
        data.extend_from_slice(payload);
    }
    Ok(assemble(count, index, data))
}

#[derive(Clone, Copy)]
struct Entry {
    offset: usize,
    stored: usize,
    length: usize,
    crc: u32,
}

impl Entry {
    fn decode(self, bytes: &[u8]) -> io::Result<Vec<u8>> {
        let data = if self.length == self.stored {
            bytes.to_owned()
        } else {
            let mut data = Vec::new();
            let mut z = ZlibDecoder::new(bytes);
            z.by_ref()
                .take(self.length as u64 + 1)
                .read_to_end(&mut data)?;
            if z.total_in() != self.stored as u64 {
                return Err(invalid("invalid VPAK zlib stream"));
            }
            data
        };
        if data.len() != self.length || crc(&data) != self.crc {
            return Err(invalid("corrupt VPAK asset"));
        }
        Ok(data)
    }
}

struct Index {
    root: String,
    entries: BTreeMap<String, Entry>,
}

fn number(reader: &mut impl Read) -> io::Result<u32> {
    let mut n = [0; 4];
    reader.read_exact(&mut n)?;
    Ok(u32::from_le_bytes(n))
}

fn name(index: &mut &[u8]) -> io::Result<String> {
    let mut n = [0; 2];
    index.read_exact(&mut n)?;
    let (bytes, rest) = index
        .split_at_checked(u16::from_le_bytes(n) as usize)
        .ok_or_else(|| invalid("truncated VPAK name"))?;
    *index = rest;
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("expected UTF-8 VPAK name"))?;
    if !text.split('/').all(component) {
        return Err(invalid("unsafe VPAK asset path"));
    }
    Ok(text.to_owned())
}

impl Index {
    fn parse(mut reader: impl Read, size: usize) -> io::Result<Self> {
        let mut magic = [0; 8];
        reader.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(invalid("invalid VPAK header or unsupported format"));
        }
        let count = number(&mut reader)? as usize;
        let length = number(&mut reader)? as usize;
        let sum = number(&mut reader)?;
        if count > MAX_ENTRIES || length > MAX_INDEX || size > MAX_PACK || 20 + length > size {
            return Err(invalid("invalid VPAK sizes"));
        }
        let mut table = vec![0; length];
        reader.read_exact(&mut table)?;
        if crc(&table) != sum {
            return Err(invalid("corrupt VPAK index"));
        }
        let mut bytes = table.as_slice();
        let root = name(&mut bytes)?;
        if !component(&root) {
            return Err(invalid("invalid VPAK root"));
        }
        let mut offset = 20 + length;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let entry = Entry {
                offset,
                length: number(&mut bytes)? as usize,
                stored: number(&mut bytes)? as usize,
                crc: number(&mut bytes)?,
            };
            let path = name(&mut bytes)?;
            if entry.length > MAX_FILE
                || entry.stored > entry.length
                || entry.stored > size - offset
                || (entry.stored == 0 && entry.length != 0)
            {
                return Err(invalid("invalid VPAK entry length"));
            }
            if entries.insert(path, entry).is_some() {
                return Err(invalid("duplicate VPAK entry"));
            }
            offset += entry.stored;
        }
        if !bytes.is_empty() || offset != size {
            return Err(invalid("unexpected VPAK trailing data"));
        }
        Ok(Self { root, entries })
    }

    /// Return a virtual path, or None for ordinary filesystem paths. A
    /// mounted prefix never falls through to ambient working-directory files.
    fn resolve(&self, path: &Path) -> io::Result<Option<String>> {
        let Some(text) = path.to_str() else {
            return Ok(None);
        };
        let text = text.replace('\\', "/");
        let scheme = text.starts_with(SCHEME);
        if !scheme && (text.starts_with('/') || text.contains(':')) {
            return Ok(None);
        }
        let mut parts = text
            .strip_prefix(SCHEME)
            .unwrap_or(&text)
            .split('/')
            .filter(|s| !matches!(*s, "" | "."))
            .peekable();
        let alias = !scheme
            && parts
                .peek()
                .is_some_and(|p| *p == "assets" || *p == self.root);
        if alias {
            parts.next();
        }
        let mut normalized = Vec::new();
        for part in parts {
            if part == ".." {
                if normalized.pop().is_none() {
                    if !scheme && !alias {
                        return Ok(None);
                    }
                    return Err(invalid("asset path escapes VPAK"));
                }
            } else if component(part) {
                normalized.push(part);
            } else {
                return Err(invalid("unsafe asset path"));
            }
        }
        let name = normalized.join("/");
        if scheme
            || alias
            || (!name.is_empty() && (self.entries.contains_key(&name) || self.is_dir(&name)))
        {
            Ok(Some(name))
        } else {
            Ok(None)
        }
    }

    fn is_dir(&self, key: &str) -> bool {
        if key.is_empty() {
            return true;
        }
        let prefix = format!("{key}/");
        self.entries
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(k, _)| k.starts_with(&prefix))
    }
}

/// Borrowed .vpak bytes. Only the index is parsed until an entry is requested.
pub struct Archive<'a> {
    bytes: &'a [u8],
    index: Index,
}

impl<'a> Archive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, String> {
        let index = Index::parse(bytes, bytes.len()).map_err(|e| e.to_string())?;
        Ok(Self { bytes, index })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.index.entries.keys().map(String::as_str)
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let key = self
            .index
            .resolve(Path::new(path))
            .map_err(|e| e.to_string())?;
        let entry = key
            .and_then(|s| self.index.entries.get(&s))
            .ok_or_else(|| format!("VPAK asset missing: {path}"))?;
        entry
            .decode(&self.bytes[entry.offset..entry.offset + entry.stored])
            .map_err(|e| format!("{path}: {e}"))
    }
}
