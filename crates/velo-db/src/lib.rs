//! Shared incremental compiler queries for CLI and editor snapshots.
mod storage;
mod timings;
pub use timings::{Counts, DependencyGraph, Timings};
pub type Fingerprint = [u8; 32];

mod backend;
mod source;
use serde::Serialize;
pub use source::{FileId, FileSymbols};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};
use storage::{Disk, fingerprint};
use timings::Recorder;
use velo_ast::{Diagnostic, Module};
use velo_ir::{OptLevel, Program};
use velo_sema::{Analysis, FunctionCache};

type Memo = Arc<Mutex<Option<FunctionCache>>>;
type IrKeys = HashMap<(&'static str, Fingerprint), Program>;

#[derive(Default)]
struct Inner {
    files: Mutex<HashMap<PathBuf, FileId>>,
    checks: Mutex<HashMap<Fingerprint, Memo>>,
    ir: Mutex<IrKeys>,
    #[cfg(feature = "native")]
    objects: Mutex<HashMap<Fingerprint, Vec<u8>>>,
    timings: Recorder,
    disk: Option<Disk>,
    editor: bool,
}

/// A project or editor session. Clones share the input revisions and memo tables.
#[derive(Default, Clone)]
pub struct VeloDb {
    inner: Arc<Inner>,
}

/// The dependency graph belongs to this immutable analysis, not to the most
/// recently completed request in the language server.
pub struct Checked {
    pub analysis: Analysis,
    pub graph: DependencyGraph,
}

impl std::ops::Deref for Checked {
    type Target = Analysis;
    fn deref(&self) -> &Analysis {
        &self.analysis
    }
}

impl VeloDb {
    /// Decode only imported, precompiled modules and record any parser fallback.
    pub fn load_stdlib(
        &self,
        module: &mut Module,
        modules: &mut Vec<(usize, String)>,
        pending: std::collections::BTreeSet<String>,
    ) -> Vec<Diagnostic> {
        velo_sema::stdlib::extend_with(module, modules, pending, |name| {
            let start = Instant::now();
            let decoded = velo_sema::stdlib::precompiled(name);
            self.record("stdlib.vlib", name, decoded.is_some(), start);
            decoded
        })
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn persistent(project_root: impl AsRef<Path>) -> Self {
        Self {
            inner: Arc::new(Inner {
                disk: Some(Disk::new(project_root.as_ref(), true)),
                ..Inner::default()
            }),
        }
    }

    /// Editor buffers may consume previously checked files but never publish
    /// their unsaved contents to a project's build directory.
    pub fn editor() -> Self {
        Self {
            inner: Arc::new(Inner {
                editor: true,
                ..Inner::default()
            }),
        }
    }

    fn disk_for(&self, path: &Path) -> Option<Disk> {
        if self.inner.editor && path.is_absolute() {
            let parent = path.parent()?;
            let project = parent
                .ancestors()
                .find(|p| p.join("velo.toml").is_file())
                .unwrap_or(parent);
            return Some(Disk::new(project, false));
        }
        self.inner.disk.clone()
    }

    fn save<T: Serialize>(
        &self,
        disk: Option<&Disk>,
        stage: &str,
        key: &Fingerprint,
        ext: &str,
        value: &T,
    ) {
        if self.inner.editor {
            return;
        }
        if let Some(disk) = disk {
            if disk.store(stage, key, ext, value).is_none() {
                self.inner.timings.failed_write();
            }
        }
    }

    fn record(&self, stage: &'static str, name: &str, hit: bool, start: Instant) {
        self.inner.timings.count(stage, name, hit);
        self.inner.timings.elapsed(stage, start);
    }
    pub fn timings(&self) -> Timings {
        self.inner.timings.snapshot()
    }

    pub fn forget(&self, path: &Path) {
        self.inner.files.lock().unwrap().remove(path);
        self.inner.checks.lock().unwrap().remove(&unit_id(path));
    }

    /// Name collection and generic worklist scheduling are shared by a translation
    /// unit. Each scheduled typecheck_fn checks its *own* recorded dependencies
    /// before entering the body checker, including CTFE and receiver effects.
    pub fn check_package(
        &self,
        entry: &Path,
        module: &Module,
        modules: &[(usize, String)],
    ) -> Checked {
        self.check(entry, module, modules, None)
    }

    /// Check one fully-qualified, non-generic root and the instances it requests.
    /// This shares memo entries with whole-package diagnostics but cannot replace
    /// the complete on-disk dependency graph with a partial graph.
    pub fn typecheck_fn(
        &self,
        entry: &Path,
        module: &Module,
        modules: &[(usize, String)],
        symbol: &str,
    ) -> Checked {
        self.check(entry, module, modules, Some(symbol))
    }

    fn check(
        &self,
        entry: &Path,
        module: &Module,
        modules: &[(usize, String)],
        root: Option<&str>,
    ) -> Checked {
        let start = Instant::now();
        let key = unit_id(entry);
        let disk = self.disk_for(entry);
        let memo = {
            let mut entries = self.inner.checks.lock().unwrap();
            if entries.len() >= 64 && !entries.contains_key(&key) {
                entries.retain(|_, v| Arc::strong_count(v) > 1);
            }
            entries.entry(key).or_default().clone()
        };
        let mut guard = memo.lock().unwrap_or_else(|e| e.into_inner());
        let cache = guard.get_or_insert_with(|| {
            disk.as_ref()
                .and_then(|d| d.load("typecheck", &key, "bin"))
                .unwrap_or_default()
        });
        let (analysis, stats) = match root {
            Some(name) => velo_sema::analyze_from(module, modules, cache, name),
            None => velo_sema::analyze_incremental(module, modules, cache),
        };
        let graph = DependencyGraph {
            edges: stats.dependencies,
            fingerprints: stats.fingerprints,
            interfaces: stats.interfaces,
        };
        let timings = &self.inner.timings;
        for (set, hit) in [(&stats.hits, true), (&stats.misses, false)] {
            for name in set {
                timings.count("typecheck_fn", name, hit);
            }
        }
        if root.is_none() && analysis.diagnostics.is_empty() && !self.inner.editor {
            // Unchanged compilations do not rewrite the same memo file. In
            // particular, a check can warm up a later build and vice versa.
            if let Some(disk) = &disk {
                let previous = disk.load::<DependencyGraph>("graph", &key, "symbols");
                if !stats.misses.is_empty()
                    || previous.as_ref().is_none_or(|p| {
                        p.fingerprints != graph.fingerprints
                            || p.interfaces != graph.interfaces
                            || p.edges != graph.edges
                    })
                {
                    self.save(Some(disk), "typecheck", &key, "bin", cache);
                    self.save(Some(disk), "graph", &key, "symbols", &graph);
                }
            }
        }
        timings.elapsed("typecheck_fn", start);
        Checked { analysis, graph }
    }

    /// Demand the reachable SSA subgraph, leaving uncalled functions untouched.
    pub fn lower_ir(&self, checked: &Checked, entry: &str) -> Result<Program, Diagnostic> {
        let start = Instant::now();
        let result = velo_ir::lower_incremental(
            checked,
            entry,
            &mut backend::Units::new(self, &checked.graph),
        );
        self.inner.timings.elapsed("lower_ir", start);
        result
    }

    /// Position-sensitive lowering must see the current merged file offsets.
    /// Object and optimization caches still key on the resulting complete IR.
    pub fn lower_debug(
        &self,
        checked: &Checked,
        entry: &str,
        locate: &dyn Fn(usize) -> velo_ir::SourcePoint,
    ) -> Result<Program, Diagnostic> {
        let start = Instant::now();
        let result = velo_ir::lower_debug(checked, entry, locate);
        self.inner.timings.elapsed("lower_ir", start);
        result
    }

    pub fn optimize_ir(
        &self,
        checked: &Checked,
        program: &mut Program,
        level: OptLevel,
        options: velo_opt::Options,
        feedback: Option<&velo_opt::pgo::Feedback>,
    ) -> Result<(), String> {
        let start = Instant::now();
        let mut cache = backend::Units::new(self, &checked.graph);
        let result = velo_opt::optimize_incremental(program, level, options, feedback, &mut cache);
        self.inner.timings.elapsed("optimize_ir", start);
        result
    }
}

fn unit_id(path: &Path) -> Fingerprint {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    fingerprint(path.as_os_str().as_encoded_bytes())
}

#[cfg(feature = "native")]
pub use backend::NativeBuild;
