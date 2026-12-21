//! Checksummed immutable objects and replaceable per-entry semantic snapshots.
//! An unwritable, stale, partial or corrupt cache must behave like a cold one.
use crate::Fingerprint;
use bincode::Options;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const LIMIT: u64 = 128 * 1024 * 1024;
const SCHEMA: &str = env!("VELO_DB_SCHEMA");
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_limit(LIMIT)
        .reject_trailing_bytes()
}

pub(crate) fn fingerprint<T: Serialize + ?Sized>(value: &T) -> Fingerprint {
    let mut hash = Sha256::new();
    bincode::serialize_into(&mut hash, value).expect("infallible query key");
    hash.finalize().into()
}

fn checksum(key: &Fingerprint, payload: &[u8]) -> Fingerprint {
    Sha256::new()
        .chain_update(SCHEMA)
        .chain_update(key)
        .chain_update(payload)
        .finalize()
        .into()
}

fn read(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() as u64 <= limit).then_some(data)
}

fn publish(path: &Path, chunks: &[&[u8]]) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::other("unsafe cache entry"));
    }
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), seq));
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        for bytes in chunks {
            f.write_all(bytes)?;
        }
        f.flush()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[derive(Clone)]
pub(crate) struct Disk {
    root: PathBuf,
    writable: bool,
}

impl Disk {
    pub(crate) fn new(root: &Path, writable: bool) -> Self {
        Self {
            root: root.join("target/velo-cache"),
            writable,
        }
    }

    fn path(&self, stage: &str, key: &Fingerprint, ext: &str, create: bool) -> Option<PathBuf> {
        let folder = self.root.join(&SCHEMA[..16]).join(stage);
        if create && !self.writable {
            return None;
        }
        // Refuse links below the project root, including target itself.
        for part in folder
            .ancestors()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if create && !part.exists() {
                let _ = fs::create_dir(part);
            }
            if !fs::symlink_metadata(part).ok()?.is_dir() {
                return None;
            }
        }
        let name = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
        Some(folder.join(format!("{name}.{ext}")))
    }

    pub(crate) fn load<T: DeserializeOwned>(
        &self,
        stage: &str,
        key: &Fingerprint,
        ext: &str,
    ) -> Option<T> {
        let data = read(&self.path(stage, key, ext, false)?, LIMIT + 32)?;
        let (sum, bytes) = data.split_at_checked(32)?;
        if sum != checksum(key, bytes) {
            return None;
        }
        codec().deserialize(bytes).ok()
    }

    pub(crate) fn store<T: Serialize>(
        &self,
        stage: &str,
        key: &Fingerprint,
        ext: &str,
        value: &T,
    ) -> Option<()> {
        let path = self.path(stage, key, ext, true)?;
        let bytes = codec().serialize(value).ok()?;
        publish(&path, &[&checksum(key, &bytes), &bytes]).ok()
    }

    #[cfg(feature = "native")]
    pub(crate) fn object(&self, key: &Fingerprint) -> Option<Vec<u8>> {
        let path = self.path("objects", key, velo_codegen::OBJECT, false)?;
        let sum = read(&path.with_extension("sha256"), 32)?;
        let data = read(&path, LIMIT)?;
        (sum == checksum(key, &data)).then_some(data)
    }

    #[cfg(feature = "native")]
    pub(crate) fn save_object(&self, key: &Fingerprint, data: &[u8]) -> Option<()> {
        if data.len() as u64 > LIMIT {
            return None;
        }
        let path = self.path("objects", key, velo_codegen::OBJECT, true)?;
        publish(&path, &[data]).ok()?;
        publish(&path.with_extension("sha256"), &[&checksum(key, data)]).ok()
    }
}
