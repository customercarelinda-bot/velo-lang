//! 只读加载模块树。对同一个文件优先采用客户端的 URI 与尚未保存的文本。
use super::*;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use velo_ast::{ItemKind, Name};
use velo_cli::{includes, manifest};

struct Pending {
    uri: Url,
    name: String,
    declared: Option<Name>,
    library: bool,
    noarc: bool,
    /// 只跟踪连续的 include 边。实现文件可以再次包含自己的头文件。
    trace: Vec<Url>,
}

struct Loader<'a> {
    root: PathBuf,
    entry: PathBuf,
    inputs: &'a Inputs,
    completion: Option<usize>,
    pending: VecDeque<Pending>,
    seen: BTreeSet<Url>,
    loaded: BTreeSet<(Url, String)>,
    snapshot: Snapshot,
}

impl Inputs {
    fn url(&self, path: &Path) -> Option<Url> {
        let url = path_uri(path)?;
        if self.open.contains_key(&url) {
            return Some(url);
        }
        // VS Code 和 url crate 对盘符的大小写及冒号转义可能不同。
        let normalized = url.to_file_path().ok()?;
        for open in self.open.keys() {
            if lookup_path(open).is_some_and(|p| same_path(&p, &normalized)) {
                return Some(open.clone());
            }
        }
        Some(url)
    }

    /// 前面的候选即使还未创建也要跟踪，以便新增同名本地头文件时刷新搜索优先级。
    fn candidate(&self, path: &Path, references: &mut BTreeSet<Url>) -> Option<Url> {
        let uri = self.url(path)?;
        references.insert(uri.clone());
        (self.open.contains_key(&uri) || path.is_file()).then_some(uri)
    }
}

impl<'a> Loader<'a> {
    fn new(
        inputs: &'a Inputs,
        completion: Option<usize>,
        root: Url,
        project: Option<&manifest::Manifest>,
        project_dir: Option<&Path>,
    ) -> Self {
        let mut snapshot = Snapshot {
            files: Vec::new(),
            current: 0,
            module: Module::default(),
            includes: Vec::new(),
            include_dirs: Vec::new(),
            open_headers: inputs
                .open
                .keys()
                .filter(|u| u.path().ends_with(".vlh"))
                .filter_map(lookup_path)
                .collect(),
            links: BTreeMap::new(),
            origins: BTreeMap::new(),
            syntax: Vec::new(),
            analysis: Default::default(),
            references: BTreeSet::new(),
            inline_preview: Default::default(),
        };
        let entry = lookup_path(&root).unwrap_or_default();
        let base = project_dir
            .or_else(|| {
                entry
                    .parent()?
                    .ancestors()
                    .take(8)
                    .find(|d| {
                        d.file_name()
                            .is_some_and(|name| name == "include" || name == "src")
                    })?
                    .parent()
            })
            .or_else(|| entry.parent())
            .unwrap_or(Path::new("."))
            .to_owned();
        let mut dirs = project.map(|p| p.include_dirs.clone()).unwrap_or_default();
        if project_dir.is_none() && entry.parent() != Some(&base) {
            if let Some(dir) = entry.parent() {
                dirs.push(dir.join("include"));
            }
        }
        dirs.push(base.join("include"));
        if let Ok(binary) = std::env::current_exe() {
            if let Some(folder) = binary.parent() {
                dirs.extend([folder.join("stdlib/include"), folder.join("stdlib")]);
            }
        }
        // 清单路径在 Windows 上常带 verbatim 前缀，先统一为和编辑器 URI 一样的
        // 路径形式，让嵌套 include_dirs 的相对路径也能反向映射到 src。
        for dir in dirs {
            let dir = path_uri(&dir)
                .and_then(|u| u.to_file_path().ok())
                .unwrap_or(dir);
            if !snapshot.include_dirs.iter().any(|d| same_path(d, &dir)) {
                snapshot.include_dirs.push(dir);
            }
        }
        let mut loader = Self {
            entry,
            root: base,
            inputs,
            completion,
            seen: BTreeSet::new(),
            loaded: BTreeSet::new(),
            pending: VecDeque::new(),
            snapshot,
        };
        loader.pending.push_back(Pending {
            uri: root,
            name: String::new(),
            declared: None,
            library: true,
            noarc: false,
            trace: Vec::new(),
        });
        loader.drain();
        loader
    }

    fn drain(&mut self) {
        while let Some(Pending {
            uri,
            name,
            declared,
            library,
            noarc,
            mut trace,
        }) = self.pending.pop_front()
        {
            self.snapshot.references.insert(uri.clone());
            let first = self.seen.insert(uri.clone());
            let source = if (first || declared.is_none())
                && self.loaded.insert((uri.clone(), name.clone()))
            {
                read(self.inputs, &uri)
            } else {
                None
            };
            let Some(source) = source else {
                if let Some(n) = declared {
                    self.snapshot.syntax.push(Diagnostic {
                        span: n.span,
                        message: format!(
                            "无法读取模块或文件重复加载 {name} / Missing or cyclic module {name}"
                        )
                        .into(),
                        help: "请检查 mod 声明和对应文件 / Check the module declaration and file",
                    });
                }
                continue;
            };
            let snap = &mut self.snapshot;
            let base = if snap.files.is_empty() {
                0
            } else {
                snap.module.span.end + 1
            };
            let mut parse_source = source.clone();
            if uri == self.inputs.uri {
                snap.current = snap.files.len();
                if let Some(edit) = self.completion.and_then(|at| member_edit(&source, at)) {
                    parse_source.replace_range(edit.clone(), &" ".repeat(edit.len()));
                }
            }
            let (mut module, errors) = self.inputs.parse(&uri, &parse_source, base);
            // 与 CLI 使用相同的模块边界。头文件自己的属性只作用于其声明。
            let inherited = noarc || (base == 0 || declared.is_some()) && module.noarc;
            if noarc {
                module.apply_noarc();
            }
            if base == 0 {
                snap.module.noarc = module.noarc;
            }
            module.apply_cfg(&velo_ast::CfgOptions::default());
            if let Some(path) = lookup_path(&uri) {
                // 文件监视器可能用规范路径报告变化，客户端仍用短路径打开文档。
                if let Ok(canonical) = Url::from_file_path(&path) {
                    snap.references.insert(canonical);
                }
                if path.extension().is_some_and(|e| e == "vlh") {
                    trace.push(uri.clone());
                    if includes::needs_impl(&module) {
                        if let Some(implementation) = includes::companion_candidates(
                            &path,
                            &self.entry,
                            &snap.include_dirs,
                            &self.root,
                        )
                        .iter()
                        .find_map(|file| self.inputs.candidate(file, &mut snap.references))
                        {
                            self.pending.push_back(Pending {
                                uri: implementation,
                                noarc: inherited,
                                name: name.clone(),
                                declared: None,
                                library: true,
                                trace: vec![],
                            });
                        }
                    }
                }
                for inc in module.includes.into_iter().rev() {
                    let target =
                        match includes::locate_with(&path, &inc, &snap.include_dirs, |file| {
                            Ok(self.inputs.candidate(file, &mut snap.references))
                        }) {
                            Ok(target) => target,
                            Err(error) => {
                                snap.syntax.push(error);
                                continue;
                            }
                        };
                    snap.includes.push((inc.span.clone(), target.clone()));
                    if trace.contains(&target) {
                        let chain = trace
                            .iter()
                            .chain([&target])
                            .map(Url::path)
                            .collect::<Vec<_>>()
                            .join(" -> ");
                        snap.syntax.push(Diagnostic {
                            span: inc.span,
                            message: format!("循环包含 {chain} / Include cycle {chain}").into(),
                            help: "移除回到上游头文件的 include / Break the include cycle",
                        });
                        continue;
                    }
                    self.pending.push_front(Pending {
                        uri: target,
                        noarc: inherited,
                        name: name.clone(),
                        declared: None,
                        library: true,
                        trace: trace.clone(),
                    });
                }
                let dir = if library {
                    path.parent().unwrap_or(Path::new("")).to_owned()
                } else {
                    path.with_extension("")
                };
                for item in &module.items {
                    if let ItemKind::Module(child) = &item.kind {
                        let Some(child_uri) =
                            self.inputs.url(&dir.join(&child.text).with_extension("vl"))
                        else {
                            continue;
                        };
                        self.pending.push_back(Pending {
                            uri: child_uri,
                            noarc: item.attrs.hints.noarc,
                            declared: Some(child.clone()),
                            library: false,
                            trace: vec![],
                            name: if name.is_empty() {
                                child.text.clone()
                            } else {
                                format!("{name}.{}", child.text)
                            },
                        });
                    }
                }
            }
            snap.syntax.extend(errors);
            snap.module.span.end = base + source.len();
            snap.module.items.extend(module.items);
            snap.module.macros.extend(module.macros);
            snap.module.docs.extend(module.docs);
            snap.module.std_modules.extend(module.std_modules);
            snap.files.push(File::new(uri, source, name, base));
        }
    }

    /// 单独打开实现文件时可能既无入口，也没有反向 include。只探测编译器认可的
    /// 同名文件组合，不扫描整个工作区，不把其他模块的同名声明混入当前作用域。
    fn standalone_header(&mut self) {
        if self.entry.extension().is_none_or(|ext| ext != "vl") {
            return;
        }
        let Some(name) = self.entry.file_name() else {
            return;
        };
        let relative = self
            .entry
            .strip_prefix(self.root.join("src"))
            .unwrap_or(Path::new(name));
        let mut paths = vec![self.entry.with_extension("vlh")];
        for dir in &self.snapshot.include_dirs {
            paths.push(dir.join(relative).with_extension("vlh"));
            if relative != Path::new(name) {
                paths.push(dir.join(name).with_extension("vlh"));
            }
        }
        for path in paths {
            let Some(header) = self.inputs.candidate(&path, &mut self.snapshot.references) else {
                continue;
            };
            if self.seen.contains(&header) {
                break;
            }
            let implementation = includes::companion_candidates(
                &path,
                &self.entry,
                &self.snapshot.include_dirs,
                &self.root,
            )
            .iter()
            .find_map(|p| self.inputs.candidate(p, &mut self.snapshot.references));
            if implementation.as_ref() != Some(&self.inputs.uri) {
                continue;
            }
            let Some(source) = read(self.inputs, &header) else {
                continue;
            };
            let (mut module, _) =
                self.inputs
                    .parse(&header, &source, self.snapshot.module.span.end + 1);
            module.apply_cfg(&velo_ast::CfgOptions::default());
            if includes::needs_impl(&module) {
                self.pending.push_back(Pending {
                    uri: header,
                    noarc: self.snapshot.module.noarc,
                    name: String::new(),
                    declared: None,
                    library: true,
                    trace: Vec::new(),
                });
                self.drain();
                break;
            }
        }
    }

    fn libraries(&mut self, root: &Path, project: &manifest::Manifest) {
        let mut dependencies = if project.has_dependencies {
            manifest::cached(root).unwrap_or_else(|message| {
                self.snapshot.syntax.push(Diagnostic {
                    span: 0..0,
                    message: message.into(),
                    help: "检查清单并运行 velo pkg / Check velo.toml and run velo pkg",
                });
                BTreeMap::new()
            })
        } else {
            BTreeMap::new()
        };
        if let Some(path) = &project.library {
            let alias = project.name.replace('-', "_");
            if self
                .snapshot
                .module
                .items
                .iter()
                .any(|item| match &item.kind {
                    ItemKind::Import { path, .. } | ItemKind::FromImport { path, .. } => {
                        path.first().is_some_and(|name| name.text == alias)
                    }
                    _ => false,
                })
                && self
                    .inputs
                    .url(path)
                    .is_some_and(|url| !self.seen.contains(&url))
            {
                dependencies.entry(alias).or_insert_with(|| path.clone());
            }
        }
        let root_end = self.snapshot.files[0].source.len() + 1;
        for (name, path) in dependencies {
            let Some(uri) = self.inputs.url(&path) else {
                continue;
            };
            let declared =
                manifest::declare_library(&mut self.snapshot.module, root_end, name.clone());
            self.pending.push_back(Pending {
                uri,
                name,
                noarc: false,
                declared: Some(declared),
                library: true,
                trace: vec![],
            });
        }
        self.drain();
    }
}

pub(super) fn load(inputs: &Inputs, completion: Option<usize>) -> Snapshot {
    let file = lookup_path(&inputs.uri);
    let root = file
        .as_deref()
        .and_then(Path::parent)
        .and_then(|dir| dir.ancestors().find(|p| p.join("velo.toml").is_file()));
    let project = root.and_then(|root| manifest::read(root).ok());
    let mut candidates = Vec::<PathBuf>::new();
    if let Some(p) = &project {
        candidates.push(p.entry.clone());
        candidates.extend(p.library.iter().cloned());
    }
    if let Some(dir) = file.as_deref().and_then(Path::parent) {
        // 独立脚本与同级 mod 文件也能共享符号。限制上溯，避免遍历整棵磁盘。
        for d in dir.ancestors().take(8) {
            candidates.push(d.join("main.vl"));
            candidates.push(d.join("lib.vl"));
            if Some(d) == root || d.parent().is_none() {
                break;
            }
        }
    }
    let mut roots = BTreeSet::new();
    for path in candidates {
        let Some(uri) = inputs.url(&path) else {
            continue;
        };
        if uri == inputs.uri {
            break;
        }
        if roots.contains(&uri) {
            continue;
        }
        if !inputs.open.contains_key(&uri) && !path.is_file() {
            if file.as_deref().and_then(Path::parent) == path.parent() {
                roots.insert(uri);
            }
            continue;
        }
        roots.insert(uri.clone());
        let mut loader = Loader::new(inputs, completion, uri, project.as_ref(), root);
        if loader.seen.contains(&inputs.uri) {
            if let (Some(root), Some(p)) = (root, &project) {
                loader.libraries(root, p);
            }
            return loader.snapshot;
        }
    }
    let mut loader = Loader::new(
        inputs,
        completion,
        inputs.uri.clone(),
        project.as_ref(),
        root,
    );
    loader.standalone_header();
    // 子文件可能先于入口打开。入口首次出现或新增 mod 声明时需刷新其作用域。
    loader.snapshot.references.extend(roots);
    if let (Some(root), Some(p)) = (root, &project) {
        loader.libraries(root, p);
    }
    loader.snapshot
}
