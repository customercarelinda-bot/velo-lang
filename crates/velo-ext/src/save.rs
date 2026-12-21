//! A slot has two independently verified generations. Replace the backup
//! before the primary, always via a synced file in the destination directory.
use sha2::{Digest, Sha256};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
#[cfg(not(target_arch = "wasm32"))]
use tempfile::NamedTempFile;

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
use browser::{directory, read, replace};

type Result<T> = std::result::Result<T, String>;
// The shared typed codec accepts at most 1 MiB of encoded input.
const MAX_PAYLOAD: usize = 1024 * 1024;
const MAGIC: &[u8; 4] = b"VLS1";
const HEADER: usize = 4 + 1 + 32;
static ACCESS: Mutex<()> = Mutex::new(());

#[cfg(not(target_arch = "wasm32"))]
fn default_dir() -> Result<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    if let Some(path) = absolute("VELO_SAVE_DIR") {
        return Ok(path);
    }
    let root = absolute("LOCALAPPDATA")
        .or_else(|| absolute("APPDATA"))
        .or_else(|| absolute("XDG_DATA_HOME"))
        .or_else(|| {
            absolute("USERPROFILE")
                .or_else(|| absolute("HOME"))
                .map(|p| p.join("Documents"))
        })
        .ok_or("no user data directory, set VELO_SAVE_DIR to an absolute path")?;
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let app = exe.file_stem().ok_or("missing application name")?;
    Ok(root.join("Velo").join(app).join("saves"))
}

pub struct SaveFile {
    path: PathBuf,
    backup: PathBuf,
}

impl SaveFile {
    pub fn new(slot: &str, directory: &str) -> Result<Self> {
        if slot.is_empty()
            || slot.len() > 128
            || !slot
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
        {
            return Err("slot must be 1..128 UTF-8 bytes of letters, digits, '-' or '_'".into());
        }
        #[cfg(not(target_arch = "wasm32"))]
        let dir = if directory.is_empty() {
            default_dir()?
        } else {
            PathBuf::from(directory)
        };
        #[cfg(target_arch = "wasm32")]
        let dir = self::directory(directory)?;
        // Prefixing the filename also keeps Windows device names out of reach.
        let path = dir.join(format!("slot-{slot}.sav"));
        Ok(Self {
            backup: path.with_extension("sav.bak"),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn save(&self, payload: &str, key: &str) -> Result<()> {
        if payload.is_empty() || payload.len() > MAX_PAYLOAD {
            return Err("save payload empty or exceeds 1 MiB".into());
        }
        let _lock = ACCESS.lock().map_err(|_| "save lock poisoned")?;
        #[cfg(not(target_arch = "wasm32"))]
        fs::create_dir_all(self.path.parent().ok_or("missing save directory")?)
            .map_err(|e| e.to_string())?;
        let bytes = pack(payload, key);
        if let Some(previous) = read(&self.path, key)? {
            replace(&self.backup, &previous.bytes)?;
        } else {
            // Keep a good backup intact when saving over a torn primary.
            // Also reject using a different key for an existing slot.
            read(&self.backup, key)?;
        }
        replace(&self.path, &bytes)
    }

    pub fn load(&self, key: &str) -> Result<String> {
        let _lock = ACCESS.lock().map_err(|_| "save lock poisoned")?;
        if let Some(current) = read(&self.path, key)? {
            return Ok(current.payload);
        }
        let backup = read(&self.backup, key)?.ok_or("missing save or invalid SHA-256 checksum")?;
        // Even a read-only game profile can still load the backup.
        let _ = replace(&self.path, &backup.bytes);
        Ok(backup.payload)
    }

    pub fn rollback(&self, key: &str) -> Result<()> {
        let _lock = ACCESS.lock().map_err(|_| "save lock poisoned")?;
        let backup = read(&self.backup, key)?.ok_or("missing or invalid save backup")?;
        replace(&self.path, &backup.bytes)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or("missing save directory")?;
    let write = || -> io::Result<()> {
        let mut temp = NamedTempFile::new_in(dir)?;
        temp.write_all(bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Ok(())
    };
    write().map_err(|e| format!("{}: {e}", path.display()))
}

// Casual obfuscation only. The outer SHA-256 detects damaged bytes without a
// key. The inner checksum distinguishes wrong keys from damage, preventing an
// accidental rollback or overwrite when a caller supplies the wrong key.
fn mask(data: &mut [u8], key: &str) {
    let seed = Sha256::digest(key.as_bytes());
    for (i, chunk) in data.chunks_mut(32).enumerate() {
        let stream = Sha256::new()
            .chain_update(seed)
            .chain_update((i as u64).to_le_bytes())
            .finalize();
        for (out, byte) in chunk.iter_mut().zip(stream) {
            *out ^= byte;
        }
    }
}

fn checksum(mode: u8, body: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(MAGIC)
        .chain_update([mode])
        .chain_update(body)
        .finalize()
        .into()
}

fn pack(payload: &str, key: &str) -> Vec<u8> {
    let mode = u8::from(!key.is_empty());
    let mut bytes = vec![0; HEADER];
    bytes[..4].copy_from_slice(MAGIC);
    bytes[4] = mode;
    if mode == 1 {
        bytes.extend_from_slice(&Sha256::digest(payload.as_bytes()));
    }
    bytes.extend_from_slice(payload.as_bytes());
    if mode == 1 {
        mask(&mut bytes[HEADER..], key);
    }
    let digest = checksum(mode, &bytes[HEADER..]);
    bytes[5..HEADER].copy_from_slice(&digest);
    bytes
}

struct Snapshot {
    bytes: Vec<u8>,
    payload: String,
}

/// None means absent or damaged. I/O errors and key mismatches must never
/// cause a valid generation to be replaced during an attempted recovery.
#[cfg(not(target_arch = "wasm32"))]
fn read(path: &Path, key: &str) -> Result<Option<Snapshot>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut bytes = Vec::new();
    file.take((MAX_PAYLOAD + HEADER + 33) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    unpack(bytes, key)
}

fn unpack(bytes: Vec<u8>, key: &str) -> Result<Option<Snapshot>> {
    if bytes.len() < HEADER || !bytes.starts_with(MAGIC) || bytes[4] > 1 {
        return Ok(None);
    }
    let mode = bytes[4];
    let body = &bytes[HEADER..];
    let prefix = usize::from(mode) * 32;
    if body.len() <= prefix
        || body.len() > MAX_PAYLOAD + prefix
        || checksum(mode, body) != bytes[5..HEADER]
    {
        return Ok(None);
    }
    if mode != u8::from(!key.is_empty()) {
        return Err("save key mismatch".into());
    }
    let mut data = body.to_vec();
    if mode == 1 {
        mask(&mut data, key);
        if Sha256::digest(&data[32..])[..] != data[..32] {
            return Err("save key mismatch".into());
        }
        data.drain(..32);
    }
    let Ok(payload) = String::from_utf8(data) else {
        return Ok(None);
    };
    Ok(Some(Snapshot { bytes, payload }))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn slot(dir: &tempfile::TempDir) -> SaveFile {
        SaveFile::new("slot1", dir.path().to_str().unwrap()).unwrap()
    }

    #[test]
    fn bit_flip_falls_back_and_repairs_the_primary_without_rotating_damage() {
        let dir = tempfile::tempdir().unwrap();
        let save = slot(&dir);
        save.save("first", "").unwrap();
        let previous = fs::read(&save.path).unwrap();
        save.save("second", "").unwrap();
        let mut torn = fs::read(&save.path).unwrap();
        torn[HEADER] ^= 1;
        fs::write(&save.path, &torn).unwrap();
        assert_eq!(save.load("").unwrap(), "first");
        assert_eq!(fs::read(&save.path).unwrap(), previous);
        fs::write(&save.path, &torn).unwrap();
        save.save("third", "").unwrap();
        assert_eq!(fs::read(&save.backup).unwrap(), previous);
        fs::remove_file(&save.path).unwrap();
        assert_eq!(save.load("").unwrap(), "first");
        fs::write(&save.backup, b"truncated").unwrap();
        assert!(save.rollback("").is_err());
        assert_eq!(save.load("").unwrap(), "first");
    }

    #[test]
    fn wrong_key_cannot_read_replace_or_roll_back_either_generation() {
        let dir = tempfile::tempdir().unwrap();
        let save = slot(&dir);
        save.save("previous", "key").unwrap();
        save.save("ab星港cd", "key").unwrap();
        let bytes = fs::read(&save.path).unwrap();
        assert!(!bytes.windows(6).any(|v| v == "星港".as_bytes()));
        for key in ["", "other"] {
            assert!(save.load(key).is_err());
            assert!(save.save("wrong", key).is_err());
            assert!(save.rollback(key).is_err());
        }
        assert_eq!(save.load("key").unwrap(), "ab星港cd");
        fs::write(&save.path, b"torn").unwrap();
        assert!(save.save("wrong", "other").is_err());
        assert_eq!(save.load("key").unwrap(), "previous");
    }

    #[test]
    fn slots_are_names_and_payload_length_is_bounded_in_both_directions() {
        for slot in ["", "../x", r"a\b", "a:b", "a.b", "x\0y", &"x".repeat(129)] {
            assert!(SaveFile::new(slot, ".").is_err());
        }
        let dir = tempfile::tempdir().unwrap();
        let save = slot(&dir);
        let oversize = "x".repeat(MAX_PAYLOAD + 1);
        assert!(save.save(&oversize, "").is_err());
        assert!(save.save("", "").is_err());
        assert!(!save.path().exists());
        fs::write(save.path(), pack(&oversize, "")).unwrap();
        assert!(save.load("").is_err());
        save.save(&oversize[1..], "").unwrap();
        assert_eq!(save.load("").unwrap().len(), MAX_PAYLOAD);
    }
}
