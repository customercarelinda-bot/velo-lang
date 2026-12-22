//! 内存文档覆盖磁盘，同一包中的所有位置使用全局字节范围。
//! 文件解析按内容缓存，单态化实例由 VeloDb 按实际依赖增量检查。
mod loader;
mod units;
use crate::text::Lines;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower_lsp::lsp_types::{Position, Range, Url};
use velo_ast::{Diagnostic, Module, Span};
pub use velo_db::VeloDb as Cache;

#[derive(Debug)]
pub struct File {
    pub uri: Url,
    pub source: String,
    pub name: String,
    pub base: usize,
    lines: Lines,
}

impl File {
    fn new(uri: Url, source: String, name: String, base: usize) -> Self {
        let lines = Lines::new(&source);
        Self {
            uri,
            source,
            name,
            base,
            lines,
        }
    }

    pub fn range(&self, span: Span) -> Range {
        self.lines.range(
            &self.source,
            span.start.saturating_sub(self.base)..span.end.saturating_sub(self.base),
        )
    }

    pub fn byte(&self, pos: Position) -> Option<usize> {
        Some(self.base + self.lines.byte(&self.source, pos)?)
    }
}

pub struct Snapshot {
    pub includes: Vec<(Span, Url)>,
    pub include_dirs: Vec<PathBuf>,
    pub open_headers: Vec<PathBuf>,
    /// 声明和实现的标识符起点都可以查到同一组精确位置。
    pub links: BTreeMap<usize, (Span, Span)>,
    /// 宏展开可以把多个表达式映射到同一个调用点。保留后端所需的唯一键，
    /// 仅在编辑器读取语义结果时还原到用户文档的字节区间。
    origins: BTreeMap<(usize, usize), (usize, usize)>,
    pub files: Vec<File>,
    pub module: Module,
    pub analysis: velo_sema::Analysis,
    pub current: usize,
    pub syntax: Vec<Diagnostic>,
    pub references: BTreeSet<Url>,
    /// 首次查看函数时才执行到内联阶段，按源签名记录被内联的直接调用数量。
    pub inline_preview: std::sync::OnceLock<BTreeMap<usize, (usize, usize)>>,
}

impl Snapshot {
    pub fn file(&self) -> &File {
        &self.files[self.current]
    }

    pub fn at(&self, global: usize) -> &File {
        &self.files[self.files.partition_point(|f| f.base <= global) - 1]
    }

    pub fn source_bounds(&self, key: (usize, usize)) -> (usize, usize) {
        self.origins.get(&key).copied().unwrap_or(key)
    }

    pub fn source_span(&self, span: &Span) -> Span {
        let (lo, hi) = self.source_bounds((span.start, span.end));
        lo..hi
    }

    pub fn source_value<'a, T>(
        &self,
        map: &'a BTreeMap<(usize, usize), T>,
        span: &Span,
    ) -> Option<&'a T> {
        let key = (span.start, span.end);
        map.get(&key).or_else(|| {
            if self.origins.is_empty() {
                return None;
            }
            map.iter()
                .find_map(|(&bounds, value)| (self.source_bounds(bounds) == key).then_some(value))
        })
    }

    pub fn depends_on(&self, uri: &Url) -> bool {
        if self.references.contains(uri) {
            return true;
        }
        let Some(path) = lookup_path(uri) else {
            return false;
        };
        if path.file_name().is_some_and(|p| p == "velo.toml") {
            return lookup_path(&self.file().uri).is_some_and(|current| {
                current
                    .ancestors()
                    .any(|dir| path.parent().is_some_and(|p| same_path(p, dir)))
            });
        }
        self.references.iter().any(|reference| {
            reference
                .to_file_path()
                .is_ok_and(|candidate| same_path(&path, &candidate))
        })
    }

    /// 新开或关闭的头文件缓冲区也会改变尚未写完的 include 补全候选。
    pub fn offers_header(&self, uri: &Url) -> bool {
        let Some(path) = lookup_path(uri) else {
            return false;
        };
        let file = lookup_path(&self.file().uri);
        let local = file.as_deref().and_then(Path::parent);
        local
            .into_iter()
            .chain(self.include_dirs.iter().map(PathBuf::as_path))
            .any(|dir| path.ancestors().any(|p| same_path(p, dir)))
    }

    #[cfg(test)]
    pub fn single(source: &str) -> Self {
        Self::test_source(source, None)
    }

    #[cfg(test)]
    pub fn completing(source: &str, caret: usize) -> Self {
        Self::test_source(source, Some(caret))
    }

    #[cfg(test)]
    fn test_source(source: &str, completion: Option<usize>) -> Self {
        let uri = Url::parse("untitled:main.vl").unwrap();
        let inputs = Inputs {
            uri: uri.clone(),
            open: HashMap::from([(uri, Arc::new(source.to_owned()))]),
            cache: Cache::default(),
        };
        inputs.build(completion)
    }
}

pub fn source_path(uri: &Url) -> PathBuf {
    uri.to_file_path()
        .unwrap_or_else(|_| PathBuf::from(uri.as_str()))
}

#[derive(Clone)]
pub struct Inputs {
    pub uri: Url,
    pub open: HashMap<Url, Arc<String>>,
    pub cache: Cache,
}

impl Inputs {
    fn parse(&self, uri: &Url, text: &str, base: usize) -> (Module, Vec<Diagnostic>) {
        let file = self.cache.set_source(source_path(uri), text);
        let parsed = self.cache.parse_at(&file, base);
        (parsed.module, parsed.diagnostics)
    }

    pub fn build(&self, completion: Option<usize>) -> Snapshot {
        let mut package = loader::load(self, completion);
        let mut modules: Vec<_> = package
            .files
            .iter()
            .map(|f| (f.base, f.name.clone()))
            .collect();
        let first = modules.len();
        package.syntax.extend(self.cache.load_stdlib(
            &mut package.module,
            &mut modules,
            BTreeSet::new(),
        ));
        for (base, name) in &modules[first..] {
            let source = velo_sema::stdlib::source(name).unwrap().to_owned();
            package
                .files
                .push(File::new(std_uri(name), source, name.clone(), *base));
        }
        units::analyze(&mut package, modules, &self.cache, completion);
        package
    }
}

pub fn std_uri(name: &str) -> Url {
    let filename = velo_sema::stdlib::relative_path(name)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}.vl", name.trim_start_matches("std.")));
    let mut roots = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.push(dir.join("stdlib"));
        }
    }
    // Local development builds may live outside the workspace. Never embed the
    // build machine's checkout path in the distributed language server.
    #[cfg(debug_assertions)]
    roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib"));
    roots
        .iter()
        .map(|r| r.join(&filename))
        .find(|p| p.is_file())
        .and_then(|p| path_uri(&p))
        .unwrap_or_else(|| Url::parse(&format!("velo-stdlib:/{filename}")).unwrap())
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a == b || cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

pub(crate) fn path_uri(path: &Path) -> Option<Url> {
    // 未保存的文件可能连父目录都不存在。先解析最长的现有前缀，让 Windows
    // 的 8.3 短路径和清单中的长路径一致，再补回尚未创建的部分。
    let (mut full, suffix) = path
        .ancestors()
        .find_map(|dir| Some((dir.canonicalize().ok()?, path.strip_prefix(dir).ok()?)))
        .unwrap_or_else(|| (PathBuf::new(), path));
    for component in suffix.components() {
        if component == std::path::Component::ParentDir {
            full.pop();
        } else {
            full.push(component);
        }
    }
    Url::from_file_path(&full)
        .ok()
        .or_else(|| Url::from_file_path(path).ok())
}

// 仅用于路径查找和比较。对外跳转与内存文档仍使用客户端传入的原始 URI。
fn lookup_path(uri: &Url) -> Option<PathBuf> {
    let path = uri.to_file_path().ok()?;
    path_uri(&path)
        .and_then(|u| u.to_file_path().ok())
        .or(Some(path))
}

fn read(inputs: &Inputs, uri: &Url) -> Option<String> {
    if let Some(source) = inputs.open.get(uri) {
        return Some((**source).clone());
    }
    let path = uri.to_file_path().ok()?;
    std::fs::read_to_string(path).ok()
}

/// 补全时暂时抹去尚未完成的点号成员；保留接收者表达式、原始行号和所有字节偏移。
pub fn member_edit(text: &str, caret: usize) -> Option<Span> {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let prefix = text
        .get(..caret)?
        .trim_end_matches(is_ident)
        .trim_end_matches([' ', '\t']);
    let before_dot = prefix.strip_suffix('.')?;
    if before_dot.is_empty() || before_dot.ends_with('.') {
        return None;
    }
    let end = text.len() - text[caret..].trim_start_matches(is_ident).len();
    Some(before_dot.len()..end)
}
