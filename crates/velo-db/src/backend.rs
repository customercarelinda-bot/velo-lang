//! Adapt the compiler's query hooks to immutable per-function disk entries.
use super::*;
use velo_ir::{IrCache, IrStage};

pub(crate) struct Units<'a> {
    db: &'a VeloDb,
    graph: &'a DependencyGraph,
    signatures: BTreeMap<String, Fingerprint>,
}

impl<'a> Units<'a> {
    pub fn new(db: &'a VeloDb, graph: &'a DependencyGraph) -> Self {
        Self {
            db,
            graph,
            signatures: BTreeMap::new(),
        }
    }

    // Even if two signatures lower to the same machine ABI, a changed
    // declaration is a dependency of each direct use. Never hash other bodies.
    fn key(&mut self, name: &str, input: Fingerprint) -> Fingerprint {
        let graph = self.graph;
        let interface = self.signatures.entry(name.to_owned()).or_insert_with(|| {
            let deps: Vec<_> = graph
                .edges
                .get(name)
                .into_iter()
                .flatten()
                .map(|f| (f, graph.interfaces.get(f)))
                .collect();
            fingerprint(&(name, graph.interfaces.get(name), deps))
        });
        fingerprint(&(*interface, input))
    }
}

fn stage(s: IrStage) -> &'static str {
    match s {
        IrStage::Lower => "lower_ir",
        IrStage::Local => "optimize_local",
        IrStage::Inline => "inline",
        IrStage::Optimize => "optimize_ir",
    }
}

impl IrCache for Units<'_> {
    fn checked_fingerprint(&self, symbol: &str) -> Option<Fingerprint> {
        self.graph.fingerprints.get(symbol).copied()
    }
    fn load(&mut self, kind: IrStage, name: &str, key: Fingerprint) -> Option<Program> {
        let key = self.key(name, key);
        let label = stage(kind);
        let inner = &self.db.inner;
        let value = if let Some(disk) = &inner.disk {
            disk.load(label, &key, "ir")
        } else {
            inner.ir.lock().unwrap().get(&(label, key)).cloned()
        };
        inner.timings.count(label, name, value.is_some());
        value
    }
    fn store(&mut self, kind: IrStage, name: &str, key: Fingerprint, value: &Program) {
        let key = self.key(name, key);
        let label = stage(kind);
        let inner = &self.db.inner;
        if inner.disk.is_some() {
            self.db.save(inner.disk.as_ref(), label, &key, "ir", value);
        } else {
            let mut map = inner.ir.lock().unwrap();
            if map.len() >= 4096 {
                map.clear();
            }
            map.insert((label, key), value.clone());
        }
    }
}

#[cfg(feature = "native")]
impl velo_codegen::ObjectCache for Units<'_> {
    fn codegen_units(&self) -> usize {
        let available = std::thread::available_parallelism().map_or(1, usize::from);
        std::env::var("VELO_CODEGEN_UNITS")
            .ok()
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(8)
            .min(available)
    }

    fn load(&mut self, name: &str, key: &Fingerprint) -> Option<Vec<u8>> {
        let key = self.key(name, *key);
        let inner = &self.db.inner;
        let data = if let Some(disk) = &inner.disk {
            disk.object(&key)
        } else {
            inner.objects.lock().unwrap().get(&key).cloned()
        };
        inner.timings.count("codegen_unit", name, data.is_some());
        data
    }
    fn store(&mut self, name: &str, key: &Fingerprint, data: &[u8]) {
        let key = self.key(name, *key);
        let inner = &self.db.inner;
        if let Some(disk) = &inner.disk {
            if disk.save_object(&key, data).is_none() {
                inner.timings.failed_write();
            }
        } else {
            let mut map = inner.objects.lock().unwrap();
            if map.len() >= 2048 {
                map.clear();
            }
            map.insert(key, data.to_owned());
        }
    }
}

#[cfg(feature = "native")]
pub struct NativeBuild<'a> {
    pub level: OptLevel,
    pub frames: &'a velo_codegen::SourceMap,
    pub cpu: velo_codegen::TargetCpu,
    pub training: Option<velo_opt::pgo::Schema>,
}

#[cfg(feature = "native")]
impl VeloDb {
    /// A linked Wasm module or foreign relocatable is one backend unit. Cache
    /// its bytes independently of the output name and of host object entries.
    /// The optimized graph alone is not enough: Float and Int share SSA slots.
    pub fn target_unit(
        &self,
        checked: &Checked,
        program: &Program,
        target: &str,
        settings: impl Serialize,
        compile: impl FnOnce() -> Result<Vec<u8>, String>,
    ) -> Result<Vec<u8>, String> {
        let start = Instant::now();
        let exports: Vec<_> = checked
            .exports
            .iter()
            .map(|(id, name)| {
                let signature = checked.instances.get(id).map(|f| (&f.params, &f.result));
                (id, name, signature)
            })
            .collect();
        let key = fingerprint(&("target-unit-v1", target, settings, program, exports));
        let inner = &self.inner;
        let cached: Option<Vec<u8>> = match &inner.disk {
            Some(disk) => disk.load("targets", &key, "bin"),
            None => inner.objects.lock().unwrap().get(&key).cloned(),
        };
        inner
            .timings
            .count("codegen_unit", target, cached.is_some());
        let result = match cached {
            Some(bytes) => Ok(bytes),
            None => compile().inspect(|bytes| {
                if inner.disk.is_some() {
                    self.save(inner.disk.as_ref(), "targets", &key, "bin", bytes);
                } else {
                    let mut objects = inner.objects.lock().unwrap();
                    if objects.len() >= 256 {
                        objects.clear();
                    }
                    objects.insert(key, bytes.clone());
                }
            }),
        };
        inner.timings.elapsed("codegen_unit", start);
        result
    }

    /// Regenerate output files even on a fully warm build. An output path is
    /// never a cache key and previous executables are never read as input.
    pub fn build(
        &self,
        checked: &Checked,
        program: &Program,
        path: &Path,
        listings: &mut velo_codegen::Listings,
        build: NativeBuild<'_>,
    ) -> Result<PathBuf, String> {
        let mut link = None;
        let result = velo_codegen::link_with(path, listings, |reports| {
            let bytes = self.codegen_unit(checked, program, reports, build)?;
            link = Some(Instant::now());
            Ok(bytes)
        });
        if let Some(start) = link {
            self.inner.timings.elapsed("link_and_publish", start);
        }
        result
    }

    pub fn codegen_unit(
        &self,
        checked: &Checked,
        program: &Program,
        listings: &mut velo_codegen::Listings,
        build: NativeBuild<'_>,
    ) -> Result<Vec<u8>, String> {
        let mut cache = Units::new(self, &checked.graph);
        let start = Instant::now();
        let result = velo_codegen::emit_cached_object(
            program,
            build.level,
            build.frames,
            listings,
            build.cpu,
            build.training,
            &mut cache,
        );
        self.inner.timings.elapsed("codegen_unit", start);
        result
    }
}
