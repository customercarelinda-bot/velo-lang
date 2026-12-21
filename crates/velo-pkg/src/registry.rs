use super::{archive, http, save};
use semver::Version;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use url::Url;

const INDEX_LIMIT: usize = 1024 * 1024;
type Index = BTreeMap<Version, String>;

pub(super) fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[derive(Clone)]
enum Endpoint {
    Directory(PathBuf),
    Http(Url),
}
#[derive(Clone)]
pub(super) struct Registry {
    endpoint: Endpoint,
    id: String,
    pub(super) cached_only: bool,
}

fn index(name: &str) -> String {
    format!("index/{name}.json")
}
fn package(name: &str, v: &Version) -> String {
    format!("packages/{name}/{v}.vlpkg")
}

impl Registry {
    pub(super) fn new(base: &Path, location: &str) -> Result<Self, String> {
        if location.trim().is_empty() || location.chars().any(char::is_control) {
            return Err("invalid registry location".into());
        }
        let (endpoint, id) = if location.contains("://") {
            let u = Url::parse(location).map_err(|e| e.to_string())?;
            if !u.username().is_empty()
                || u.password().is_some()
                || u.fragment().is_some()
                || u.query().is_some()
            {
                return Err("registry URL must not contain credentials, query or fragment".into());
            }
            let endpoint = match u.scheme() {
                "http" if u.host().is_some() => Endpoint::Http(u.clone()),
                "file" => Endpoint::Directory(u.to_file_path().map_err(|_| "invalid file URI")?),
                _ => return Err("expected a local directory or an http:// registry".into()),
            };
            (endpoint, u.to_string())
        } else {
            (
                Endpoint::Directory(base.join(location)),
                location.replace(std::path::MAIN_SEPARATOR, "/"),
            )
        };
        Ok(Self {
            endpoint,
            id,
            cached_only: false,
        })
    }
    pub(super) fn source(&self) -> String {
        format!("registry+{}", self.id)
    }
    fn load(&self, path: &str, limit: usize) -> Result<(Option<Vec<u8>>, Option<String>), String> {
        match &self.endpoint {
            Endpoint::Directory(base) => {
                let file = base.join(path);
                let found = file.try_exists().map_err(|e| e.to_string())?;
                Ok((
                    if found {
                        Some(archive::bounded_file(&file, limit)?)
                    } else {
                        None
                    },
                    None,
                ))
            }
            Endpoint::Http(url) => {
                let response = http::request(url, path, None, limit)?;
                Ok((
                    (response.status != 404).then_some(response.data),
                    response.etag,
                ))
            }
        }
    }

    fn put(&self, path: &str, data: &[u8], etag: Option<&str>) -> Result<(), String> {
        match &self.endpoint {
            Endpoint::Directory(base) => {
                let path = base.join(path);
                fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                save(&path, data)
            }
            Endpoint::Http(url) => {
                http::request(url, path, Some((data, etag)), INDEX_LIMIT).map(|_| ())
            }
        }
    }

    fn read_index(&self, name: &str) -> Result<(Index, Option<String>), String> {
        archive::package_name(name)?;
        let (data, etag) = self.load(&index(name), INDEX_LIMIT)?;
        let Some(bytes) = data else {
            return Ok((Index::new(), None));
        };
        let versions: BTreeMap<String, String> = serde_json::from_slice(&bytes)
            .map_err(|e| format!("invalid registry index {name}: {e}"))?;
        let mut parsed = Index::new();
        for (v, sha) in versions {
            if !valid_hash(&sha) {
                return Err(format!("{name}: invalid SHA-256"));
            }
            let version =
                Version::parse(&v).map_err(|e| format!("invalid registry version: {e}"))?;
            parsed.insert(version, sha);
        }
        Ok((parsed, etag))
    }
    pub(super) fn versions(&self, name: &str) -> Result<Index, String> {
        Ok(self.read_index(name)?.0)
    }
    pub(super) fn download(&self, name: &str, version: &Version) -> Result<Vec<u8>, String> {
        self.load(&package(name, version), archive::LIMIT)?
            .0
            .ok_or_else(|| format!("missing archive for {name} {version}"))
    }
}

// A per-package writer lease prevents two local publishers losing each
// other's versions. Remote stores can enforce HTTP conditional writes.
struct Lease(PathBuf);
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn publish(root: &Path, location: &str) -> Result<(String, String), String> {
    let registry = Registry::new(Path::new("."), location)?;
    let artifact = archive::build(root)?;
    let name = &artifact.name;
    let _lease = if let Endpoint::Directory(base) = &registry.endpoint {
        let dir = base.join("index");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!(".{name}.lock"));
        fs::File::create_new(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Some(Lease(path))
    } else {
        None
    };
    let (mut entries, etag) = registry.read_index(name)?;
    let id = format!("{name}@{}", artifact.version);
    if entries.contains_key(&artifact.version) {
        return Err(format!("{id} already published"));
    }
    let path = package(name, &artifact.version);
    if let Some(old) = registry.load(&path, archive::LIMIT)?.0 {
        if old != artifact.bytes {
            return Err(format!("immutable archive already exists: {id}"));
        }
    } else {
        registry.put(&path, &artifact.bytes, None)?;
    }
    let updated = (!entries.is_empty()).then_some(etag.as_deref().unwrap_or("*"));
    entries.insert(artifact.version, artifact.sha256.clone());
    let json = serde_json::to_vec_pretty(
        &entries
            .into_iter()
            .map(|(v, h)| (v.to_string(), h))
            .collect::<BTreeMap<_, _>>(),
    )
    .map_err(|e| e.to_string())?;
    if json.len() > INDEX_LIMIT {
        return Err("registry index exceeds 1 MiB".into());
    }
    registry.put(&index(name), &json, updated)?;
    Ok((id, artifact.sha256))
}
