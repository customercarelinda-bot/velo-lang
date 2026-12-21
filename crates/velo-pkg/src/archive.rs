//! Canonical JSON of sorted, UTF-8 Velo sources. No filesystem metadata,
//! native payload, build scripts, glob expansion or symlinks in the format.
use super::{Document, canonical, document, module_name, save};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) const LIMIT: usize = 16 * 1024 * 1024;
const MAX_FILES: usize = 4096;

pub(crate) fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn bounded_file(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let mut data = vec![];
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    file.take(max as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() > max {
        return Err(format!("{}: package size limit exceeded", path.display()));
    }
    Ok(data)
}

fn component(part: &str) -> bool {
    // Also rule out NTFS streams, device aliases, trailing dots and aliases
    // which could mask a traversal component when a package changes platforms.
    let base = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !part.is_empty()
        && !part.starts_with('.')
        && !part.ends_with([' ', '.'])
        && !part.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '~'])
        && !part.chars().any(char::is_control)
        && !matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !((base.starts_with("COM") || base.starts_with("LPT"))
            && base.chars().count() == 4
            && base.ends_with(char::is_numeric))
}

pub(crate) fn package_name(name: &str) -> Result<(), String> {
    module_name(name)?;
    if !component(name)
        || name.len() > 128
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(format!("invalid registry package name: {name}"));
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    format: u32,
    files: BTreeMap<String, String>,
}
impl Bundle {
    fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > LIMIT {
            return Err("package exceeds 16 MiB".into());
        }
        Ok(bytes)
    }

    fn validate(&self, name: &str, version: &Version) -> Result<(), String> {
        if self.format != 1 || self.files.len() > MAX_FILES {
            return Err("invalid archive format or file count".into());
        }
        let mut seen = BTreeSet::new();
        for path in self.files.keys() {
            if path.len() > 2048
                || path.split('/').count() > 64
                || !path.split('/').all(component)
                || !(path == "velo.toml" || path.ends_with(".vl") || path.ends_with(".vlh"))
                || !seen.insert(path.to_lowercase())
            {
                return Err(format!("unsafe archive path: {path}"));
            }
        }
        let doc: Document = toml::from_str(
            self.files
                .get("velo.toml")
                .ok_or("archive missing velo.toml")?,
        )
        .map_err(|e| format!("velo.toml: {e}"))?;
        if doc.package.name != name || doc.package.version != version.to_string() {
            return Err("archive identity mismatch".into());
        }
        for (alias, spec) in doc.dependencies {
            package_name(&alias)?;
            let dep = spec.details();
            if dep.path.is_some()
                || dep.git.is_some()
                || dep.registry.is_some()
                || dep.has_selector()
            {
                return Err(format!(
                    "{alias}: published dependencies must use versions in the same registry"
                ));
            }
            dep.requirement()?;
        }
        // An explicit entry cannot escape the extraction root. The default
        // for a library is src/lib.vl, with the normal main.vl fallback.
        let entry = doc
            .lib
            .map(|l| l.path)
            .or_else(|| {
                self.files
                    .contains_key("src/lib.vl")
                    .then(|| PathBuf::from("src/lib.vl"))
            })
            .or(doc.package.entry)
            .unwrap_or_else(|| PathBuf::from("src/main.vl"));
        let key = entry.to_string_lossy().replace('\\', "/");
        if !key.ends_with(".vl")
            || !self
                .files
                .contains_key(key.strip_prefix("./").unwrap_or(&key))
        {
            return Err(format!("missing package source entry: {key}"));
        }
        Ok(())
    }
}

fn collect(
    root: &Path,
    dir: &Path,
    bundle: &mut Bundle,
    remaining: &mut usize,
    depth: usize,
) -> Result<(), String> {
    if depth > 64 {
        return Err("package tree exceeds depth limit".into());
    }
    for item in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let item = item.map_err(|e| e.to_string())?;
        let path = item.path();
        let name = item.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if meta.is_symlink() {
            return Err(format!(
                "symbolic links are not package files: {}",
                path.display()
            ));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("registry package contains a reparse point".into());
            }
        }
        if meta.is_dir() {
            if !path.join("velo.toml").exists() {
                collect(root, &path, bundle, remaining, depth + 1)?
            }
        } else if meta.is_file()
            && (matches!(
                path.extension().and_then(|x| x.to_str()),
                Some("vl" | "vlh")
            ) || (dir == root && name == "velo.toml"))
        {
            if bundle.files.len() >= MAX_FILES {
                return Err("too many package files".into());
            }
            let file = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .ok_or("non-UTF-8 filename")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            let bytes = bounded_file(&path, *remaining)?;
            *remaining -= bytes.len();
            bundle.files.insert(
                file,
                String::from_utf8(bytes)
                    .map_err(|_| format!("{}: invalid UTF-8", path.display()))?,
            );
        }
    }
    Ok(())
}

fn contents(dir: &Path) -> Result<Bundle, String> {
    let mut bundle = Bundle {
        format: 1,
        files: BTreeMap::new(),
    };
    let mut remaining = LIMIT;
    collect(dir, dir, &mut bundle, &mut remaining, 0)?;
    Ok(bundle)
}

pub(crate) fn digest(path: &Path) -> Result<String, String> {
    Ok(sha(&contents(path)?.encode()?))
}

pub struct Artifact {
    pub name: String,
    pub version: Version,
    pub sha256: String,
    pub bytes: Vec<u8>,
}
impl Artifact {
    pub fn filename(&self) -> String {
        format!("{}-{}.vlpkg", self.name, self.version)
    }
}

pub fn build(root: &Path) -> Result<Artifact, String> {
    let root = canonical(root)?;
    let doc = document(&root)?;
    let name = doc.package.name;
    package_name(&name)?;
    let version =
        Version::parse(&doc.package.version).map_err(|e| format!("expected SemVer: {e}"))?;
    let bundle = contents(&root)?;
    bundle.validate(&name, &version)?;
    let bytes = bundle.encode()?;
    Ok(Artifact {
        name,
        version,
        sha256: sha(&bytes),
        bytes,
    })
}
pub fn pack(root: &Path, output: Option<&Path>) -> Result<(PathBuf, String), String> {
    let artifact = build(root)?;
    let dest = output
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/package").join(artifact.filename()));
    if dest.extension().is_none_or(|e| e != "vlpkg") {
        return Err("choose a .vlpkg output path".into());
    }
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?
    }
    save(&dest, &artifact.bytes)?;
    Ok((dest, artifact.sha256))
}

pub(crate) fn install(
    dir: &Path,
    bytes: &[u8],
    name: &str,
    version: &Version,
    expected: &str,
) -> Result<(), String> {
    if sha(bytes) != expected {
        return Err(format!("{name} {version}: SHA-256 checksum mismatch"));
    }
    let bundle: Bundle =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid package: {e}"))?;
    bundle.validate(name, version)?;
    if bundle.encode()? != bytes {
        return Err("noncanonical package".into());
    }
    let parent = dir.parent().ok_or("bad cache directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(".unpack-{}-{expected}", std::process::id()));
    fs::create_dir(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let result = (|| -> std::io::Result<()> {
        for (key, text) in bundle.files {
            let path = tmp.join(key);
            fs::create_dir_all(path.parent().unwrap())?;
            use std::io::Write;
            fs::File::create_new(&path)?.write_all(text.as_bytes())?;
        }
        fs::rename(&tmp, dir)
    })();
    if let Err(e) = result {
        let _ = super::cleanup::remove_tree(&tmp);
        if !dir.is_dir() {
            return Err(format!("unpack {name}: {e}"));
        }
    }
    Ok(())
}
