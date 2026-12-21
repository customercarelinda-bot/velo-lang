//! 清单中的相对路径以声明它的包为基准。编译器使用扁平模块表，因此同名
//! 依赖必须指向同一包。仅在整张依赖图校验成功后原子替换 velo.lock。

mod archive;
mod cleanup;
mod edit;
mod http;
mod registry;
pub use archive::pack;
pub use edit::{add, remove};
use registry::Registry;
pub use registry::publish;
use semver::{Version, VersionReq};
mod git;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

pub struct Manifest {
    pub include_dirs: Vec<PathBuf>,
    pub name: String,
    pub version: String,
    pub entry: PathBuf,
    pub library: Option<PathBuf>,
    pub has_dependencies: bool,
}

pub fn module_name(name: &str) -> Result<String, String> {
    let alias = name.replace('-', "_");
    if alias == "std" || name.starts_with('-') || velo_lexer::parse_name(&alias, 0).is_err() {
        return Err(format!(
            "无效模块名 / invalid module {name} (use letters, digits, _ or - and avoid reserved words)"
        ));
    }
    Ok(alias)
}

#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    build: Build,
    package: Package,
    lib: Option<Library>,
    #[serde(default)]
    dependencies: BTreeMap<String, Spec>,
    registry: Option<RegistryConfig>,
}

#[derive(Default, Deserialize)]
struct Build {
    #[serde(default)]
    include_dirs: Vec<PathBuf>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    entry: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Library {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RegistryConfig {
    Direct(String),
    Path { path: String },
    Url { url: String },
}
impl RegistryConfig {
    fn location(&self) -> &str {
        match self {
            Self::Direct(x) | Self::Path { path: x } | Self::Url { url: x } => x,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Spec {
    Short(String),
    Detail(Dependency),
}
impl Spec {
    fn details(self) -> Dependency {
        match self {
            Self::Detail(dep) => dep,
            Self::Short(req) => Dependency {
                version: Some(req),
                ..Dependency::default()
            },
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub registry: Option<String>,
    pub version: Option<String>,
    pub path: Option<String>,
    pub git: Option<String>,
    pub rev: Option<String>,
    pub branch: Option<String>,
    pub tag: Option<String>,
}

impl Dependency {
    fn has_selector(&self) -> bool {
        self.rev.is_some() || self.tag.is_some() || self.branch.is_some()
    }

    fn requirement(&self) -> Result<VersionReq, String> {
        let req = self
            .version
            .as_deref()
            .ok_or("expected version, path or git")?
            .trim();
        // A bare full version is exact. Partial versions and explicit
        // operators use normal SemVer ranges and prerelease matching.
        if Version::parse(req).is_ok() {
            return VersionReq::parse(&format!("={req}")).map_err(|e| e.to_string());
        }
        VersionReq::parse(req).map_err(|e| format!("invalid SemVer requirement '{req}': {e}"))
    }
}

fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn document(dir: &Path) -> Result<Document, String> {
    let path = dir.join("velo.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_document(&path, &text)
}
fn parse_document(path: &Path, text: &str) -> Result<Document, String> {
    let doc: Document = toml::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
    if doc.package.name.trim().is_empty() || doc.package.version.trim().is_empty() {
        return Err(format!(
            "{}: [package] 需要非空 name 和 version",
            path.display()
        ));
    }
    Ok(doc)
}

impl Document {
    fn library(&self, dir: &Path) -> Option<PathBuf> {
        let lib = dir.join("src/lib.vl");
        self.lib
            .as_ref()
            .map(|v| dir.join(&v.path))
            .or_else(|| lib.is_file().then_some(lib))
    }

    fn entry(&self, dir: &Path, library: bool) -> PathBuf {
        let main = dir.join("src/main.vl");
        let explicit_main = self.package.entry.as_ref().map(|v| dir.join(v));
        if library {
            self.library(dir).or(explicit_main).unwrap_or_else(|| {
                if main.is_file() {
                    main
                } else {
                    dir.join("src/lib.vl")
                }
            })
        } else {
            explicit_main.unwrap_or_else(|| {
                if main.is_file() {
                    main
                } else {
                    self.library(dir).unwrap_or(main)
                }
            })
        }
    }
}

pub fn read(root: &Path) -> Result<Manifest, String> {
    let dir = canonical(root)?;
    let doc = document(&dir)?;
    Ok(Manifest {
        entry: doc.entry(&dir, false),
        library: doc.library(&dir),
        include_dirs: doc
            .build
            .include_dirs
            .into_iter()
            .map(|p| dir.join(p))
            .collect(),
        has_dependencies: !doc.dependencies.is_empty(),
        name: doc.package.name,
        version: doc.package.version,
    })
}

#[derive(Serialize, Deserialize)]
struct Lock {
    version: u32,
    package: Vec<Locked>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Locked {
    name: String,
    version: String,
    module: Option<String>,
    source: String,
    rev: Option<String>,
    sha256: Option<String>,
    dependencies: Vec<String>,
}
impl Lock {
    fn parse(old: Option<&str>) -> Result<BTreeMap<String, Locked>, String> {
        let mut entries = BTreeMap::new();
        if let Some(text) = old {
            let lock: Lock = toml::from_str(text).map_err(|e| format!("velo.lock: {e}"))?;
            if !matches!(lock.version, 1 | 2) {
                return Err(format!("unsupported velo.lock format {}", lock.version));
            }
            for item in lock.package {
                if item.rev.as_deref().is_some_and(|x| !git::is_commit(x)) {
                    return Err("velo.lock: invalid commit".into());
                }
                if item
                    .sha256
                    .as_ref()
                    .is_some_and(|x| !registry::valid_hash(x))
                    || (lock.version == 2 && item.sha256.is_none())
                {
                    return Err("velo.lock: invalid SHA-256".into());
                }
                if entries
                    .insert(item.module.clone().unwrap_or_default(), item)
                    .is_some()
                {
                    return Err("velo.lock: duplicate module".into());
                }
            }
        }
        Ok(entries)
    }
}

fn save(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let written = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    written.and_then(|_| fs::rename(&tmp, path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

#[derive(Default)]
pub struct Options {
    pub offline: bool,
    pub update: bool,
    pub registry: Option<String>,
}

struct Resolver {
    root: PathBuf,
    cache: PathBuf,
    registry: Option<String>,
    offline: bool,
    previous: BTreeMap<String, Locked>,
    prefer_locked: bool,
    pins: BTreeMap<String, String>,
    visiting: BTreeSet<PathBuf>,
    modules: BTreeMap<String, PathBuf>,
    packages: BTreeMap<String, Locked>,
    decisions: Vec<Decision>,
    conflict: bool,
}

struct Decision {
    alias: String,
    source: String,
    choices: Vec<(Version, String)>,
}

struct Origin {
    dir: PathBuf,
    source: String,
    rev: Option<String>,
    checkout: Option<PathBuf>,
    registry: Option<Selection>,
}

struct Selection {
    registry: Registry,
    version: Version,
    hash: String,
}

impl Origin {
    // 锁文件与缓存以项目相对位置区分不同包中同名的本地仓库。此处仅计算
    // 标识，不访问仓库，离线时原 Git 仓库可能已经被移走。
    fn source_path(&self, name: &str) -> String {
        let base = self.source.strip_prefix("path+").unwrap_or(".");
        let mut value = PathBuf::new();
        for part in Path::new(base).join(name).components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir if value.file_name().is_some() => {
                    value.pop();
                }
                _ => value.push(part),
            }
        }
        if value.as_os_str().is_empty() {
            value.push(".");
        }
        value
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/")
    }

    fn source_path_or_url(&self, name: &str) -> String {
        if name.contains("://") {
            name.to_owned()
        } else {
            self.source_path(name)
        }
    }

    fn check(&self, path: &Path) -> Result<PathBuf, String> {
        let path = canonical(path)?;
        if self
            .checkout
            .as_ref()
            .is_some_and(|root| !path.starts_with(root))
        {
            return Err(format!(
                "{}: Git 依赖超出仓库 / outside checkout",
                path.display()
            ));
        }
        Ok(path)
    }
}

impl Resolver {
    fn dependency(
        &mut self,
        parent: &Origin,
        alias: &str,
        name: &str,
        dep: &Dependency,
    ) -> Result<Origin, String> {
        match (&dep.path, &dep.git) {
            (Some(path), None)
                if !path.is_empty()
                    && !dep.has_selector()
                    && dep.registry.is_none()
                    && parent.registry.is_none() =>
            {
                Ok(Origin {
                    dir: parent.check(&parent.dir.join(path))?,
                    source: format!("path+{}", parent.source_path(path)),
                    rev: None,
                    checkout: parent.checkout.clone(),
                    registry: None,
                })
            }
            (None, Some(url)) if dep.registry.is_none() && parent.registry.is_none() => {
                self.git(parent, url, dep)
            }
            (None, None) if !dep.has_selector() => {
                let reg = if let Some(inherited) = &parent.registry {
                    if dep.registry.is_some() {
                        return Err("a published package cannot change registry".into());
                    }
                    inherited.registry.clone()
                } else if let Some(location) = &dep.registry {
                    if parent.checkout.is_some() {
                        return Err("a remote checkout cannot select your local registry".into());
                    }
                    Registry::new(&self.root, &parent.source_path_or_url(location))?
                } else {
                    // If the initial resolution used a one-shot --registry,
                    // allow the locked cache to be used without that flag.
                    // A lockfile alone must not initiate an HTTP request.
                    let fallback = self
                        .previous
                        .get(alias)
                        .and_then(|p| p.source.strip_prefix("registry+"));
                    let location = self
                        .registry
                        .as_deref()
                        .or(fallback)
                        .ok_or("specify a registry in velo.toml or pass --registry")?;
                    let mut reg = Registry::new(&self.root, location)?;
                    if self.registry.is_none() {
                        reg.cached_only = true
                    }
                    reg
                };
                self.registry_package(reg, name, alias, &dep.requirement()?)
            }
            _ => Err(
                "specify either path or git or a registry version, only Git accepts rev/branch/tag"
                    .into(),
            ),
        }
    }

    // The compiler uses one flat namespace. Try compatible versions highest
    // first. A later constraint may require undoing an earlier decision.
    fn registry_package(
        &mut self,
        reg: Registry,
        name: &str,
        alias: &str,
        req: &VersionReq,
    ) -> Result<Origin, String> {
        archive::package_name(name)?;
        let source = reg.source();
        let (version, hash) = if let Some(pkg) = self.packages.get(alias) {
            if pkg.source != source || pkg.name != name {
                return Err(format!("conflicting module {alias}"));
            }
            let v = Version::parse(&pkg.version).map_err(|e| e.to_string())?;
            if !req.matches(&v) {
                self.conflict = true;
                return Err(format!(
                    "version conflict on {alias}: {v} does not satisfy {req}"
                ));
            }
            (v, pkg.sha256.clone().unwrap())
        } else if let Some(decision) = self
            .decisions
            .iter()
            .find(|d| d.alias == alias && d.source == source)
        {
            decision.choices.last().unwrap().clone()
        } else {
            let pin = self
                .previous
                .get(alias)
                .filter(|item| self.prefer_locked && item.source == source && item.name == name)
                .and_then(|item| Some((Version::parse(&item.version).ok()?, item.sha256.clone()?)))
                .filter(|(v, _)| req.matches(v));
            if let Some(pin) = pin {
                pin
            } else {
                if self.offline || reg.cached_only {
                    return Err(format!("offline cache miss for {name} {req}"));
                }
                let choices: Vec<_> = reg
                    .versions(name)?
                    .into_iter()
                    .filter(|(v, _)| req.matches(v))
                    .collect();
                let Some(top) = choices.last().cloned() else {
                    self.conflict = true;
                    return Err(format!("no version of {name} satisfies {req}"));
                };
                self.decisions.push(Decision {
                    source: source.clone(),
                    alias: alias.into(),
                    choices,
                });
                top
            }
        };
        if self.previous.get(alias).is_some_and(|p| {
            p.source == source
                && p.name == name
                && p.version == version.to_string()
                && p.sha256.as_ref().is_some_and(|old| *old != hash)
        }) {
            return Err(format!(
                "{name} {version}: registry changed locked SHA-256 checksum"
            ));
        }
        let dir = self.root.join(".velo/registry").join(&hash);
        if !dir.exists() {
            if self.offline || reg.cached_only {
                return Err(format!("offline cache miss for {name} {version}"));
            }
            let bytes = reg.download(name, &version)?;
            archive::install(&dir, &bytes, name, &version, &hash)?;
        }
        let dir = canonical(&dir)?;
        Ok(Origin {
            checkout: Some(dir.clone()),
            source,
            rev: None,
            dir,
            registry: Some(Selection {
                registry: reg,
                version,
                hash,
            }),
        })
    }

    fn visit(
        &mut self,
        module: Option<String>,
        origin: Origin,
        doc: Document,
        checksum: String,
    ) -> Result<(), String> {
        if self.visiting.len() >= 128 {
            return Err("dependency depth exceeds 128".into());
        }
        if !self.visiting.insert(origin.dir.clone()) {
            return Err(format!(
                "循环依赖 / dependency cycle: {}",
                origin.dir.display()
            ));
        }
        if let Some(alias) = &module {
            let entry = origin.check(&doc.entry(&origin.dir, true))?;
            if !entry.is_file() || entry.extension().is_none_or(|ext| ext != "vl") {
                return Err(format!("{}: 依赖入口必须是 .vl 文件", entry.display()));
            }
            if let Some(other) = self.modules.get(alias) {
                if other != &entry {
                    return Err(format!(
                        "conflicting module {alias}: {} / {}",
                        other.display(),
                        entry.display()
                    ));
                }
                self.visiting.remove(&origin.dir);
                return Ok(());
            }
            self.modules.insert(alias.clone(), entry);
        }
        let mut dependencies = BTreeSet::new();
        for (name, spec) in doc.dependencies {
            let alias = module_name(&name)?;
            if !dependencies.insert(alias.clone()) {
                return Err(format!("conflicting module {alias}"));
            }
            let dep = spec.details();
            let result = (|| {
                let child = self.dependency(&origin, &alias, &name, &dep)?;
                let hash = archive::digest(&child.dir)?;
                if let Some(selected) = &child.registry {
                    if hash != selected.hash {
                        return Err(format!("{name}: SHA-256 checksum mismatch in cache"));
                    }
                } else if child.rev.is_some()
                    && self.previous.get(&alias).is_some_and(|p| {
                        p.source == child.source
                            && p.rev == child.rev
                            && p.sha256.as_ref().is_some_and(|old| *old != hash)
                    })
                {
                    return Err("locked Git SHA-256 checksum mismatch".into());
                }
                let next = document(&child.dir)?;
                if child.registry.as_ref().is_some_and(|s| {
                    next.package.name != name || next.package.version != s.version.to_string()
                }) {
                    return Err(format!("registry identity mismatch: {name}"));
                }
                if dep.version.is_some() {
                    let req = dep.requirement()?;
                    let v = Version::parse(&next.package.version)
                        .map_err(|e| format!("expected SemVer: {e}"))?;
                    if !req.matches(&v) {
                        return Err(format!("{} does not satisfy {req}", next.package.version));
                    }
                }
                self.visit(Some(alias), child, next, hash)
            })();
            result.map_err(|e| format!("{} -> {name}: {e}", doc.package.name))?;
        }
        self.visiting.remove(&origin.dir);
        self.packages.insert(
            module.clone().unwrap_or_default(),
            Locked {
                name: doc.package.name,
                version: doc.package.version,
                module,
                source: origin.source,
                rev: origin.rev,
                sha256: Some(checksum),
                dependencies: dependencies.into_iter().collect(),
            },
        );
        Ok(())
    }

    fn solve(&mut self, text: &str) -> Result<(), String> {
        for _ in 0..4096 {
            self.conflict = false;
            self.visiting.clear();
            self.modules.clear();
            self.packages.clear();
            let root = Origin {
                dir: self.root.clone(),
                source: "path+.".into(),
                rev: None,
                checkout: None,
                registry: None,
            };
            let doc = parse_document(&self.root.join("velo.toml"), text)?;
            let Err(error) = self.visit(None, root, doc, archive::sha(text.as_bytes())) else {
                return Ok(());
            };
            if !self.conflict {
                return Err(error);
            }
            // Stop at the nearest decision with an untried alternative.
            loop {
                let Some(choice) = self.decisions.last_mut() else {
                    if self.prefer_locked && !self.offline && !self.previous.is_empty() {
                        // A newly introduced constraint may make an old pin
                        // impossible. Retry without version preferences, but
                        // never relax previously locked archive checksums.
                        self.prefer_locked = false;
                        break;
                    }
                    return Err(error);
                };
                choice.choices.pop();
                if !choice.choices.is_empty() {
                    break;
                }
                self.decisions.pop();
            }
        }
        Err("dependency resolution exceeded 4096 attempts".into())
    }
}

pub fn resolve(
    root: &Path,
    update: bool,
    offline: bool,
) -> Result<BTreeMap<String, PathBuf>, String> {
    resolve_with(
        root,
        Options {
            update,
            offline,
            registry: None,
        },
    )
}
pub fn resolve_with(root: &Path, options: Options) -> Result<BTreeMap<String, PathBuf>, String> {
    resolve_graph(root, options, true, None)
}

/// Editors only read existing checkouts, without network, Git or disk writes.
pub fn cached(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    resolve_graph(
        root,
        Options {
            offline: true,
            ..Options::default()
        },
        false,
        None,
    )
}

fn resolve_graph(
    root: &Path,
    options: Options,
    write: bool,
    replacement: Option<&str>,
) -> Result<BTreeMap<String, PathBuf>, String> {
    let root = canonical(root)?;
    let manifest = root.join("velo.toml");
    let before =
        fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let text = replacement.unwrap_or(&before);
    let doc = parse_document(&manifest, text)?;
    let lock_path = root.join("velo.lock");
    let old = match fs::read_to_string(&lock_path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", lock_path.display())),
    };
    let previous = Lock::parse(old.as_deref())?;
    let mut pins = BTreeMap::new();
    for pkg in previous.values().filter(|_| !options.update) {
        if let Some(sha) = &pkg.rev {
            if pins
                .insert(pkg.source.clone(), sha.clone())
                .is_some_and(|s| s != *sha)
            {
                return Err("velo.lock: conflicting commits".into());
            }
        }
    }
    let registry = options
        .registry
        .or_else(|| doc.registry.map(|v| v.location().to_owned()))
        .or_else(|| std::env::var("VELO_REGISTRY").ok());
    let mut resolver = Resolver {
        cache: root.join(".velo/git"),
        root,
        offline: options.offline,
        registry,
        previous,
        prefer_locked: !options.update,
        pins,
        visiting: BTreeSet::new(),
        modules: BTreeMap::new(),
        packages: BTreeMap::new(),
        decisions: vec![],
        conflict: false,
    };
    resolver.solve(text)?;
    let lock = Lock {
        version: 2,
        package: resolver.packages.into_values().collect(),
    };
    let content = toml::to_string(&lock).map_err(|e| format!("velo.lock: {e}"))?;
    if write {
        let changed = text != before;
        if changed {
            save(&manifest, text.as_bytes())?
        }
        if old.as_ref() != Some(&content) {
            if let Err(err) = save(&lock_path, content.as_bytes()) {
                if changed {
                    save(&manifest, before.as_bytes())?
                }
                return Err(err);
            }
        }
    }
    Ok(resolver.modules)
}
