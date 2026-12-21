//! Portable, debounced file watching. Metadata is sampled off the game thread.
//! Snapshotting also detects editors which save by rename, and new assets.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use velo_rt::game_hot::Changes;
pub(super) const POLL: Duration = Duration::from_millis(80);
type Snapshot = BTreeMap<PathBuf, (SystemTime, u64)>;

pub(super) struct Watch {
    pub root: PathBuf,
    outside: Vec<PathBuf>,
    active: Snapshot,
    pending: Option<Snapshot>,
}

fn kind(p: &Path) -> Option<bool> {
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "vl" | "vlh" => Some(true),
        "json" | "csv" | "tmj" | "tmx" | "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp"
        | "ogg" | "wav" | "mp3" | "flac" => Some(false),
        _ => None,
    }
}

fn sample(file: &Path, map: &mut Snapshot) {
    if kind(file).is_some()
        && let Ok(metadata) = file.metadata()
        && let Ok(time) = metadata.modified()
    {
        map.insert(file.to_owned(), (time, metadata.len()));
    }
}

fn visit(path: &Path, map: &mut Snapshot) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(ty) = e.file_type() else {
            continue;
        };
        if ty.is_file() {
            sample(&e.path(), map);
        }
        if ty.is_dir() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with('.') && !matches!(&*name, "target" | "dist" | "node_modules") {
                visit(&e.path(), map);
            }
        }
    }
}

impl Watch {
    pub fn new(entry: &Path, files: &[PathBuf]) -> Result<Self, String> {
        let full = entry.canonicalize().map_err(|e| e.to_string())?;
        let root = crate::project::project_root(&full)
            .unwrap_or_else(|| full.parent().unwrap_or(Path::new(".")).to_owned());
        let outside = files
            .iter()
            .filter_map(|f| f.canonicalize().ok())
            .filter(|f| !f.starts_with(&root))
            .collect();
        let mut watch = Self {
            root,
            outside,
            active: Snapshot::new(),
            pending: None,
        };
        watch.active = watch.snapshot();
        Ok(watch)
    }

    fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::new();
        visit(&self.root, &mut snapshot);
        for path in &self.outside {
            sample(path, &mut snapshot);
        }
        snapshot
    }

    pub fn poll(&mut self) -> Option<Changes> {
        let now = self.snapshot();
        if now == self.active {
            self.pending = None;
            return None;
        }
        // Wait for two identical readings before opening a potentially
        // partially-written PNG, audio stream or source file.
        if self.pending.as_ref() != Some(&now) {
            self.pending = Some(now);
            return None;
        }
        self.pending = None;
        let old = std::mem::replace(&mut self.active, now);
        let paths = old
            .keys()
            .chain(self.active.keys())
            .collect::<BTreeSet<_>>();
        let mut changes = Changes::default();
        for path in paths {
            if old.get(path) == self.active.get(path) {
                continue;
            }
            if kind(path) == Some(true) {
                changes.code = true;
            } else if self.active.contains_key(path) {
                changes.assets.push(path.clone());
            } else {
                eprintln!(
                    "[hot] missing asset {}, retaining cached data",
                    path.display()
                );
            }
        }
        Some(changes)
    }
}
