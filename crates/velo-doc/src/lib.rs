//! Offline Velo API documentation from incremental source queries.
mod collect;
mod example;
mod model;
mod render;

use std::{
    path::{Path, PathBuf},
    process::Command,
};
use velo_db::VeloDb;

#[derive(Debug)]
pub struct Summary {
    pub modules: usize,
    pub items: usize,
    pub tests: usize,
    pub index: PathBuf,
}

/// A complete, independent Velo program. The caller decides when to execute it.
#[derive(Debug)]
pub struct Example {
    pub path: PathBuf,
    pub line: usize,
    pub name: String,
    pub source: String,
}

/// Discover explicitly marked examples only in the requested sources. Never
/// collect tests from implicitly included dependencies or the standard library.
pub fn examples(db: &VeloDb, input: &Path) -> Result<Vec<Example>, String> {
    Ok(collect::load(db, input, false)?.tests)
}

/// Builds a self-contained site. No user code is executed by this operation.
pub fn generate(
    db: &VeloDb,
    input: &Path,
    output: &Path,
    include_std: bool,
) -> Result<Summary, String> {
    let site = collect::load(db, input, include_std)?;
    render::write(&site, output)?;
    Ok(Summary {
        modules: site.pages.len(),
        items: site.pages.iter().map(|p| p.items.len()).sum(),
        tests: site.tests.len(),
        index: output.join("index.html"),
    })
}

/// Open only a generated local file. Pass a single OS argument, even if the
/// output directory contains shell metacharacters or spaces.
pub fn open(index: &Path) -> Result<(), String> {
    if !index.is_file() || index.file_name().is_none_or(|n| n != "index.html") {
        return Err(format!(
            "缺少文档入口 / Missing index.html: {}",
            index.display()
        ));
    }
    let path = std::path::absolute(index).map_err(|e| e.to_string())?;
    let viewer = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(viewer)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            format!(
                "无法启动浏览器，请手动打开 / Open {} manually ({viewer}: {e})",
                index.display()
            )
        })
}
