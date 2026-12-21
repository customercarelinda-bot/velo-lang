//! 由 CLI 与语言服务器共同使用的头文件和实现文件查找规则。
use std::path::{Path, PathBuf};
use velo_ast::{Diagnostic, Include, ItemKind, Module};

pub fn locate(parent: &Path, inc: &Include, dirs: &[PathBuf]) -> Result<PathBuf, Diagnostic> {
    locate_with(parent, inc, dirs, |candidate| {
        candidate
            .is_file()
            .then(|| candidate.canonicalize())
            .transpose()
    })
}

/// 编辑器可在每个候选路径上优先查询未保存文本，搜索次序和非法路径诊断与 CLI 一致。
pub fn locate_with<T>(
    parent: &Path,
    inc: &Include,
    dirs: &[PathBuf],
    mut resolve: impl FnMut(&Path) -> std::io::Result<Option<T>>,
) -> Result<T, Diagnostic> {
    let name = Path::new(&inc.path);
    let error = |message: String| Diagnostic {
        span: inc.span.clone(),
        message: message.into(),
        help: "检查 .vlh 路径，或用 -I 和 [build] include_dirs 添加搜索目录 / Check the .vlh path, -I and [build] include_dirs",
    };
    if name.extension().is_none_or(|ext| ext != "vlh") || (inc.system && name.is_absolute()) {
        return Err(error(format!(
            "无效的头文件路径 {} / Invalid header path {}",
            inc.path, inc.path
        )));
    }
    let mut searched = vec![];
    let relative = parent.parent().filter(|_| !inc.system);
    for dir in relative
        .into_iter()
        .chain(dirs.iter().map(PathBuf::as_path))
    {
        let candidate = dir.join(name);
        if let Some(found) =
            resolve(&candidate).map_err(|e| error(format!("{} ({e})", candidate.display())))?
        {
            return Ok(found);
        }
        searched.push(dir.display().to_string());
    }
    let paths = searched.join(", ");
    Err(error(format!(
        "找不到头文件 {}（搜索目录 {paths}） / Header not found {} (searched {paths})",
        inc.path, inc.path
    )))
}

pub fn needs_impl(module: &Module) -> bool {
    module.items.iter().any(|i| {
        i.attrs.forward || matches!(&i.kind, ItemKind::Impl{methods,..} if methods.iter().any(|m|m.attrs.forward))
    })
}

pub fn companion(header: &Path, entry: &Path, dirs: &[PathBuf], root: &Path) -> Option<PathBuf> {
    companion_candidates(header, entry, dirs, root)
        .into_iter()
        .find(|p| p.is_file())
}

fn relative<'a>(file: &'a Path, dir: &Path) -> Option<&'a Path> {
    // Windows 上编辑器提供的文件路径大小写可能与清单的规范化目录不同。
    if cfg!(windows) {
        let prefix = file
            .ancestors()
            .find(|p| p.as_os_str().eq_ignore_ascii_case(dir.as_os_str()))?;
        file.strip_prefix(prefix).ok()
    } else {
        file.strip_prefix(dir).ok()
    }
}

/// 保留未创建的候选路径供语言服务器跟踪依赖。
pub fn companion_candidates(
    header: &Path,
    entry: &Path,
    dirs: &[PathBuf],
    root: &Path,
) -> Vec<PathBuf> {
    let Some(name) = header.file_name() else {
        return vec![];
    };
    let mut candidates = vec![header.with_extension("vl")];
    for dir in dirs {
        let base = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if let Some(rel) = relative(header, &base).or_else(|| relative(header, dir)) {
            candidates.push(root.join("src").join(rel).with_extension("vl"));
            if let Some(parent) = base.parent() {
                candidates.push(parent.join("src").join(rel).with_extension("vl"));
            }
        }
    }
    candidates.push(root.join("src").join(name).with_extension("vl"));
    if let Some(dir) = entry.parent() {
        candidates.push(dir.join(name).with_extension("vl"));
    }
    candidates
}
