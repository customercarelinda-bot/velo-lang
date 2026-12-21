use crate::{Example, model::Page};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use velo_ast::{Diagnostic, Language};
use velo_db::VeloDb;

#[derive(Default)]
pub(crate) struct Site {
    pub pages: Vec<Page>,
    pub tests: Vec<Example>,
}

fn walk(dir: &Path, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let file = entry.path();
        // Do not walk dependencies, build products, hidden trees or symlinks.
        if kind.is_symlink() || entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            if !matches!(
                entry.file_name().to_str(),
                Some("target" | "dist" | "node_modules")
            ) && !file.join("velo.toml").is_file()
            {
                walk(&file, paths)?;
            }
        } else if kind.is_file() && is_source(&file) {
            paths.push(file);
        }
    }
    Ok(())
}

fn is_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("vl" | "vlh")
    )
}

fn package_name(root: &Path) -> Result<Option<String>, String> {
    let file = root.join("velo.toml");
    if !file.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let manifest = text
        .trim_start_matches('\u{feff}')
        .parse::<toml::Table>()
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(manifest
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .map(|n| n.replace('-', "_")))
}

fn module_name(relative: &Path, package: Option<&str>) -> String {
    let local = relative
        .strip_prefix("src")
        .unwrap_or(relative)
        .with_extension("");
    let mut segments = local
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if segments.last().is_some_and(|s| s == "mod") && segments.len() > 1 {
        segments.pop();
    }
    if let Some(prefix) = package {
        if segments == ["lib"] || segments == [prefix] {
            return prefix.to_string();
        }
        segments.insert(0, prefix.to_string());
    }
    segments.join(".")
}

impl Site {
    fn parse(
        &mut self,
        db: &VeloDb,
        path: &Path,
        name: String,
        label: String,
        stdlib: bool,
        text: &str,
    ) -> Result<(), String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let id = db.set_source(path, text);
        let parsed = db.parse_file(&id);
        if !parsed.diagnostics.is_empty() {
            return Err(Diagnostic::render_all(
                &parsed.diagnostics,
                &path.display().to_string(),
                text,
                Language::Chinese,
                false,
            ));
        }
        let header = path.extension().is_some_and(|ext| ext == "vlh");
        if header {
            db.header_interface(&id);
        }
        let mut page = Page::extract(name, label, stdlib, header, &parsed.module, text);
        page.read_comments(db, &parsed.module, path, text, &mut self.tests)?;
        self.pages.push(page);
        Ok(())
    }

    fn disk(&mut self, db: &VeloDb, input: &Path) -> Result<bool, String> {
        let real = input
            .canonicalize()
            .map_err(|e| format!("{}: {e}", input.display()))?;
        let file = real.is_file() && real.file_name().is_none_or(|s| s != "velo.toml");
        if file && !is_source(&real) {
            return Err(format!(
                "需要 Velo 文件或目录 / Expected .vl, .vlh or directory: {}",
                input.display()
            ));
        }
        let mut root = if real.is_file() {
            real.parent().unwrap()
        } else {
            &real
        };
        let checkout_std = root.join("stdlib");
        // From the compiler checkout, avoid indexing invalid diagnostic fixtures
        // and independent example projects.
        if !file
            && root.join("Cargo.toml").is_file()
            && root.join("crates/velo-db").is_dir()
            && root.join("stdlib").is_dir()
        {
            root = &checkout_std;
        }
        let package = package_name(root)?;
        let mut files = Vec::new();
        if file {
            files.push(real.clone());
        } else {
            walk(root, &mut files).map_err(|e| format!("{}: {e}", root.display()))?;
            files.sort();
        }
        let is_std = root.file_name().is_some_and(|s| s == "stdlib");
        for path in files {
            let relative = path.strip_prefix(root).unwrap();
            let stdlib = is_std || relative.starts_with("stdlib");
            let name = if stdlib {
                format!(
                    "std.{}",
                    module_name(relative.strip_prefix("stdlib").unwrap_or(relative), None)
                )
            } else {
                module_name(relative, package.as_deref())
            };
            let label = relative.to_string_lossy().replace('\\', "/");
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            self.parse(db, &path, name, label, stdlib, &text)?;
        }
        Ok(is_std && !file)
    }
}

pub(crate) fn load(db: &VeloDb, input: &Path, include_std: bool) -> Result<Site, String> {
    let mut site = Site::default();
    let embedded = input == Path::new("std") && !input.exists();
    let stdlib_only = !embedded && site.disk(db, input)?;
    if embedded || (include_std && !stdlib_only) {
        for &(name, text) in velo_sema::stdlib::SOURCES {
            if site
                .pages
                .iter()
                .any(|page| page.stdlib && page.name == name)
            {
                continue;
            }
            let label = format!("stdlib/{}", velo_sema::stdlib::relative_path(name).unwrap());
            let key = Path::new("<built-in>").join(&label);
            site.parse(db, &key, name.to_owned(), label, true, text)?;
        }
    }
    if site.pages.is_empty() {
        return Err(format!(
            "没有 Velo 源文件 / No .vl or .vlh files in {}",
            input.display()
        ));
    }
    site.pages
        .sort_by(|a, b| (a.stdlib, &a.name, &a.file).cmp(&(b.stdlib, &b.name, &b.file)));
    // Slugs are safe on Windows, independent of case folding and never contain
    // a path separator, even for unusual package names.
    let mut paths = BTreeSet::new();
    for page in &mut site.pages {
        let mut base = String::from("module-");
        for c in page.name.chars().take(80) {
            base.push(
                if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                    c
                } else {
                    '-'
                },
            );
        }
        if page.header {
            base.push_str("-vlh");
        }
        page.url = format!("{base}.html");
        let mut i = 1;
        while !paths.insert(page.url.to_ascii_lowercase()) {
            i += 1;
            page.url = format!("{base}-{i}.html");
        }
    }
    Ok(site)
}
