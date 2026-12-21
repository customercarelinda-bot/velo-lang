//! 项目发现、入口选择、源码遍历与原子写回。所有路径都以调用者的工作目录为基准。
use crate::{decode_source, formatter, manifest, package};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use velo_ast::{Diagnostic, ItemKind, Language};

/// 展示路径时隐藏 Windows 规范路径的设备前缀，文件操作仍使用完整路径。
pub fn label(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(disk) = path.strip_prefix(r"\\?\") {
        if disk.as_bytes().get(1) == Some(&b':') {
            return disk.to_owned();
        }
    }
    path.into_owned()
}

pub fn new(dir: &Path) -> Result<(), String> {
    let name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("请指定项目名称 / Expected a project name")?;
    manifest::module_name(name)?;
    let create = |path: &Path| fs::create_dir(path).map_err(|e| format!("{}: {e}", path.display()));
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    // 只在新建目录内写模板，既有目录即便为空也不覆盖。
    create(dir)?;
    create(&dir.join("src"))?;
    create(&dir.join("tests"))?;
    let config = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nentry = \"src/main.vl\"\n\n[dependencies]\n"
    );
    let main = format!("fn main():\n    print(\"Hello, {name}!\")\n");
    for (file, contents) in [
        ("velo.toml", config.as_str()),
        ("src/main.vl", &main),
        (
            "tests/smoke.vl",
            "from std.test import assert_eq\n\n@test\nfn smoke():\n    assert_eq(40 + 2, 42)\n",
        ),
        (".gitignore", "/target/\n/.velo/\n*.vlh.pch\n"),
    ] {
        let path = dir.join(file);
        fs::write(&path, contents).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    println!("Created {name}  {}", dir.display());
    Ok(())
}

fn is_manifest(path: &Path) -> bool {
    path.file_name().is_some_and(|s| s == "velo.toml")
}

pub(crate) fn project_root(path: &Path) -> Option<PathBuf> {
    let full = path.canonicalize().ok()?;
    full.ancestors()
        .find(|dir| dir.join("velo.toml").is_file())
        .map(Path::to_owned)
}

pub fn resolve(path: &Path, update: bool, offline: bool) -> Result<(), String> {
    let root = project_root(path).ok_or_else(|| missing_manifest(path))?;
    let config = manifest::read(&root)?;
    let deps = manifest::resolve(&root, update, offline)?;
    let count = if deps.len() == 1 {
        "dependency"
    } else {
        "dependencies"
    };
    println!("{} {}  {} {count}", config.name, config.version, deps.len());
    for (name, file) in deps {
        println!(
            "  {name}  {}",
            label(file.strip_prefix(&root).unwrap_or(&file))
        );
    }
    println!("Locked {}", label(&root.join("velo.lock")));
    Ok(())
}

pub(crate) fn missing_manifest(path: &Path) -> String {
    format!(
        "{}: 未找到 velo.toml，请使用 velo new 创建项目 / No velo.toml found. Use velo new to create a project.",
        path.display()
    )
}

#[derive(Clone, clap::Args)]
pub struct Frontend {
    /// 头文件搜索目录。可重复指定，优先于 velo.toml 中的 include_dirs。
    #[arg(short = 'I', long = "include-dir", value_name = "DIR")]
    pub dirs: Vec<PathBuf>,
    /// 启用 @cfg(feature = "...") 开关，可重复指定。
    #[arg(short='D',long="define",value_name="FEATURE", value_parser=feature_name)]
    pub features: Vec<String>,
    /// 显示预编译头缓存命中和重建记录（写入标准错误）。
    #[arg(long)]
    pub pch_stats: bool,
    /// 跳过预编译头缓存的读取和写入。
    #[arg(long)]
    pub no_pch: bool,
    /// 仅用于已验证下标的压测。去掉单下标越界检查，越界可能导致内存损坏。
    #[arg(long)]
    pub unchecked_bounds: bool,
    /// 代码生成选项，可重复指定 target-cpu=native、target-cpu=generic 或 no-vectorize。
    #[arg(short = 'C', long = "codegen", value_name="OPTION", value_parser = ["target-cpu=native", "target-cpu=generic", "no-vectorize"])]
    codegen: Vec<String>,
}

fn feature_name(s: &str) -> Result<String, String> {
    if s.is_empty()
        || s.chars()
            .any(|c| !(c.is_alphanumeric() || c == '_' || c == '-'))
    {
        Err("请提供非空特性名 / Expected a feature name".into())
    } else {
        Ok(s.into())
    }
}
impl Frontend {
    pub fn fast_native(&mut self) {
        self.unchecked_bounds = true;
        self.codegen.push("target-cpu=native".to_owned());
    }

    pub fn cpu(&self) -> velo_codegen::TargetCpu {
        match self
            .codegen
            .iter()
            .rev()
            .find_map(|s| s.strip_prefix("target-cpu="))
        {
            Some("native") => velo_codegen::TargetCpu::Native,
            _ => velo_codegen::TargetCpu::Generic,
        }
    }
    pub fn optimizations(&self) -> velo_opt::Options {
        velo_opt::Options {
            unchecked_bounds: self.unchecked_bounds,
            no_vectorize: self.codegen.iter().any(|o| o == "no-vectorize"),
            ..Default::default()
        }
    }
    pub fn forward(&self, cmd: &mut std::process::Command) {
        for option in &self.codegen {
            cmd.arg("-C").arg(option);
        }
        for d in &self.dirs {
            cmd.arg("-I").arg(d);
        }
        for f in &self.features {
            cmd.arg("-D").arg(f);
        }
        if self.unchecked_bounds {
            cmd.arg("--unchecked-bounds");
        }
        if self.no_pch {
            cmd.arg("--no-pch");
        }
        if self.pch_stats {
            cmd.arg("--pch-stats");
        }
    }
}

pub struct Input {
    pub db: velo_db::VeloDb,
    pub path: PathBuf,
    pub frontend: Frontend,
    pub cfg: velo_ast::CfgOptions,
    project: Option<(PathBuf, manifest::Manifest)>,
    dependencies: BTreeMap<String, PathBuf>,
}

impl Input {
    pub fn game_version(&self) -> &str {
        self.project
            .as_ref()
            .map_or("unversioned", |(_, m)| m.version.as_str())
    }

    pub fn open(
        path: &Path,
        frontend: &Frontend,
        level: velo_ir::OptLevel,
    ) -> Result<Self, String> {
        let mut project = None;
        let mut dependencies = BTreeMap::new();
        let mut path = path.to_owned();
        if let Some(root) = project_root(&path) {
            let config = manifest::read(&root)?;
            if config.has_dependencies || root.join("velo.lock").is_file() {
                dependencies = manifest::resolve(&root, false, false)?;
            }
            if path == Path::new(".") || is_manifest(&path) {
                path = root.clone();
            }
            project = Some((root, config));
        } else if is_manifest(&path) {
            return Err(missing_manifest(&path));
        }
        if path.is_dir() {
            path = path
                .canonicalize()
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(Self {
            db: velo_db::VeloDb::new(),
            path,
            frontend: frontend.clone(),
            cfg: velo_ast::CfgOptions {
                opt: format!("{level:?}"),
                features: frontend.features.iter().cloned().collect(),
                ..Default::default()
            },
            project,
            dependencies,
        })
    }

    pub fn enable_disk_cache(&mut self) {
        let root = self
            .project
            .as_ref()
            .map(|(root, _)| root.as_path())
            .or_else(|| self.path.parent())
            .unwrap_or(Path::new("."));
        self.db = velo_db::VeloDb::persistent(root);
    }

    pub fn parse(&self, path: &Path, source: &str, base: usize) -> velo_parser::ParseResult {
        let id = self.db.set_source(path, source);
        if path.extension().is_some_and(|s| s == "vlh") {
            let mut memory_hit = true;
            let result = self.db.parse_header_with(&id, base, || {
                memory_hit = false;
                crate::pch::parse(path, source, 0, &self.frontend)
            });
            if memory_hit && self.frontend.pch_stats && !self.frontend.no_pch {
                eprintln!(
                    "PCH hit  {} (memory)",
                    label(&path.with_extension("vlh.pch"))
                );
            }
            result
        } else {
            self.db.parse_at(&id, base)
        }
    }

    /// 每个依赖在它自己的项目根目录下解析清单内的路径。
    pub fn search_paths(&self, file: &Path) -> Result<(Vec<PathBuf>, PathBuf), String> {
        let mut dirs = self.frontend.dirs.clone();
        let folder = file.parent().unwrap_or(Path::new("."));
        let root = project_root(file);
        if let Some(root) = &root {
            if let Some((_, config)) = self.project.as_ref().filter(|(p, _)| p == root) {
                dirs.extend_from_slice(&config.include_dirs);
            } else {
                dirs.extend(manifest::read(root)?.include_dirs);
            }
        }
        let root = root.unwrap_or_else(|| folder.to_owned());
        dirs.push(root.join("include"));
        if let Ok(exe) = std::env::current_exe() {
            if let Some(bin) = exe.parent() {
                dirs.push(bin.join("stdlib/include"));
                dirs.push(bin.join("stdlib"));
            }
        }
        Ok((dirs, root))
    }

    pub fn entry(&self) -> Result<&Path, String> {
        if !self.path.is_dir() {
            return Ok(&self.path);
        }
        self.project
            .as_ref()
            .map(|(_, p)| p.entry.as_path())
            .ok_or_else(|| missing_manifest(&self.path))
    }

    pub fn output(&self) -> Result<PathBuf, String> {
        if self.path.is_dir() {
            let (root, config) = self
                .project
                .as_ref()
                .ok_or_else(|| missing_manifest(&self.path))?;
            manifest::module_name(&config.name)?;
            Ok(root
                .join("target")
                .join(&config.name)
                .with_extension(std::env::consts::EXE_EXTENSION))
        } else {
            Ok(self.path.with_extension(std::env::consts::EXE_EXTENSION))
        }
    }

    /// 先按入口和库的完整模块树检查，再扫描独立测试文件。子模块不能作为
    /// 独立入口再检查一次，否则 super 及兄弟模块的导入将失去原来的作用域。
    pub fn visit_targets(
        &self,
        language: Language,
        color: bool,
        mut visit: impl FnMut(&Path, &package::Package, &velo_sema::Analysis) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut roots = Vec::new();
        if let Some((root, config)) = &self.project {
            if self.path == *root {
                if config.entry.exists() {
                    roots.push(config.entry.clone());
                }
                if let Some(library) = &config.library {
                    roots.push(library.clone());
                }
            }
        }
        let primary = roots.len();
        roots.extend(sources(&self.path)?);
        let mut covered = BTreeSet::new();
        for (i, path) in roots.into_iter().enumerate() {
            let key = path
                .canonicalize()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if covered.contains(&key) {
                continue;
            }
            let source = read_source(&path, language, color)?;
            if self.path.is_dir() && i >= primary {
                if !source.contains('@') && !source.contains("mod") {
                    continue;
                }
                // 过滤字符串或注释中的 @，并保留自身没有测试、但声明了测试子模块的入口。
                use velo_lexer::TokenKind;
                if !velo_lexer::lex(&source)
                    .tokens
                    .iter()
                    .any(|t| matches!(t.kind, TokenKind::At | TokenKind::Keyword("mod")))
                {
                    continue;
                }
            }
            let (package, analysis) = self.analyze_source(&path, source, language, color)?;
            for file in package.local_files() {
                covered.insert(
                    file.canonicalize()
                        .map_err(|e| format!("{}: {e}", file.display()))?,
                );
            }
            visit(&path, &package, &analysis)?;
        }
        Ok(())
    }

    pub fn analyze(
        &self,
        file: &Path,
        language: Language,
        color: bool,
    ) -> Result<(package::Package, velo_db::Checked), String> {
        self.analyze_source(file, read_source(file, language, color)?, language, color)
    }

    pub fn libraries(
        &self,
        file: &Path,
        module: &velo_ast::Module,
    ) -> Result<BTreeMap<String, PathBuf>, String> {
        let mut dependencies = self.dependencies.clone();
        // 独立测试文件和二进制入口可显式导入同一项目的库。
        if let Some((_, config)) = &self.project {
            if let Some(lib) = &config.library {
                let alias = config.name.replace('-', "_");
                let imports_library = module.items.iter().any(|item| match &item.kind {
                    ItemKind::Import { path, .. } | ItemKind::FromImport { path, .. } => {
                        path.first().is_some_and(|n| n.text == alias)
                    }
                    _ => false,
                });
                if imports_library
                    && file.canonicalize().ok() != lib.canonicalize().ok()
                    && dependencies.insert(alias.clone(), lib.clone()).is_some()
                {
                    return Err(format!("项目库与依赖重名 / Ambiguous package name {alias}"));
                }
            }
        }
        Ok(dependencies)
    }

    pub fn is_root(&self) -> bool {
        self.project
            .as_ref()
            .is_some_and(|(root, _)| *root == self.path)
    }

    pub(crate) fn analyze_source(
        &self,
        file: &Path,
        source: String,
        language: Language,
        color: bool,
    ) -> Result<(package::Package, velo_db::Checked), String> {
        let name = label(file);
        let parsed = self.parse(file, &source, 0);
        if !parsed.diagnostics.is_empty() {
            return Err(Diagnostic::render_all(
                &parsed.diagnostics,
                &name,
                &source,
                language,
                color,
            ));
        }
        let package = package::load(file, source, parsed.module, self, language, color)?;
        let analysis = self
            .db
            .check_package(file, &package.module, &package.modules);
        if !analysis.diagnostics.is_empty() {
            return Err(package.render(&analysis.diagnostics, language, color));
        }
        Ok((package, analysis))
    }
}

pub fn read_source(path: &Path, language: Language, color: bool) -> Result<String, String> {
    let name = label(path);
    decode_source(
        &name,
        fs::read(path).map_err(|e| format!("{name}: {e}"))?,
        language,
        color,
    )
}

pub fn sources(path: &Path) -> Result<Vec<PathBuf>, String> {
    source_files(path, false)
}

fn source_files(path: &Path, headers: bool) -> Result<Vec<PathBuf>, String> {
    fn visit(dir: &Path, headers: bool, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let kind = item.file_type()?;
            let path = item.path();
            if kind.is_dir() {
                let name = item.file_name();
                if name == "target"
                    || name.to_string_lossy().starts_with('.')
                    || path.join("velo.toml").is_file()
                {
                    continue;
                }
                visit(&path, headers, files)?;
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e == "vl" || (headers && e == "vlh"))
            {
                files.push(path);
            }
        }
        Ok(())
    }
    if !path.is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    let mut files = Vec::new();
    visit(path, headers, &mut files).map_err(|e| format!("{}: {e}", path.display()))?;
    files.sort_by(|a, b| {
        a.components()
            .count()
            .cmp(&b.components().count())
            .then_with(|| a.cmp(b))
    });
    Ok(files)
}

fn write_source(path: &Path, text: &str) -> std::io::Result<()> {
    let target = path.canonicalize()?;
    let tmp = target.with_extension(format!("vl.{}.tmp", std::process::id()));
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| {
        output.write_all(text.as_bytes())?;
        output.set_permissions(fs::metadata(&target)?.permissions())?;
        output.sync_all()?;
        drop(output);
        fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn format(path: &Path, check: bool, language: Language, color: bool) -> Result<(), String> {
    let root = if path == Path::new(".") || is_manifest(path) {
        project_root(path).unwrap_or_else(|| path.to_owned())
    } else {
        path.to_owned()
    };
    let mut changes = Vec::new();
    // 先验证所有文件，避免在另一个文件存在语法错误时留下部分格式化的项目。
    for file in source_files(&root, true)? {
        let source = read_source(&file, language, color)?;
        let new = formatter::format(&label(&file), &source, language, color)?;
        if new != source {
            changes.push((file, new));
        }
    }
    for (file, text) in &changes {
        if check {
            println!("Would format {}", label(&file));
        } else {
            write_source(file, text).map_err(|e| format!("{}: {e}", file.display()))?;
            println!("Formatted {}", label(&file));
        }
    }
    if check && !changes.is_empty() {
        return Err(format!("Run velo fmt to format {} file(s).", changes.len()));
    }
    Ok(())
}
