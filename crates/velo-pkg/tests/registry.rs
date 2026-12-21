//! All registries are temporary local directories or a loopback HTTP server.
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};
use velo_pkg::{Dependency, Options, add, cached, pack, publish, remove, resolve};

struct Site {
    root: PathBuf,
    reg: String,
    app: PathBuf,
}
impl Site {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "reg-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let app = root.join("app");
        fs::create_dir(&app).unwrap();
        let reg = root.join("registry").to_str().unwrap().to_owned();
        Self { root, reg, app }
    }
    fn app(&self, deps: &str) {
        fs::write(self.app.join("velo.toml"),format!("# preserve me\n[package]\nname='consumer'\nversion='1.0.0'\n[registry]\npath='../registry'\n[dependencies]\n{deps}\n")).unwrap()
    }
    fn project(&self, name: &str, version: &str, deps: &str) -> PathBuf {
        let base = self.root.join(name);
        fs::create_dir_all(base.join("src")).unwrap();
        fs::write(
            base.join("src/lib.vl"),
            format!("### {name} {version}\npub fn answer() -> Int:\n    return 42\n"),
        )
        .unwrap();
        fs::write(
            base.join("velo.toml"),
            format!("[package]\nname='{name}'\nversion='{version}'\n[dependencies]\n{deps}\n"),
        )
        .unwrap();
        base
    }
    fn release(&self, name: &str, v: &str, deps: &str) {
        publish(&self.project(name, v, deps), &self.reg).unwrap();
    }
    fn lock(&self) -> String {
        fs::read_to_string(self.app.join("velo.lock")).unwrap()
    }
}
impl Drop for Site {
    fn drop(&mut self) {
        assert_eq!(
            self.root.parent().unwrap(),
            Path::new(env!("CARGO_TARGET_TMPDIR"))
                .canonicalize()
                .unwrap()
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn exact_caret_tilde_pre_release_offline_and_update() {
    let t = Site::new();
    for v in [
        "0.8.1",
        "0.8.9",
        "0.9.0",
        "1.2.0",
        "1.9.0",
        "1.9.1-alpha.1",
        "2.1.0",
    ] {
        t.release("alpha", v, "");
    }
    for (req, v) in [
        ("1.2.0", "1.2.0"),
        ("=0.8.1", "0.8.1"),
        ("~0.8", "0.8.9"),
        ("^1.2", "1.9.0"),
    ] {
        t.app(&format!("alpha='{req}'"));
        let map = resolve(&t.app, true, false).unwrap();
        assert!(
            fs::read_to_string(&map["alpha"])
                .unwrap()
                .contains(&format!("alpha {v}\n"))
        );
    }
    let old = t.lock();
    t.release("alpha", "1.9.2", "");
    resolve(&t.app, false, false).unwrap();
    assert_eq!(t.lock(), old);
    resolve(&t.app, true, false).unwrap();
    assert!(t.lock().contains("1.9.2"));
    fs::rename(&t.reg, t.root.join("closed")).unwrap();
    assert_eq!(
        cached(&t.app).unwrap(),
        resolve(&t.app, false, true).unwrap()
    );
    assert!(resolve(&t.app, true, false).is_err());
}

#[test]
fn chooses_one_shared_version_and_backtracks_on_diamond() {
    let t = Site::new();
    for v in ["1.1.0", "1.2.0"] {
        t.release("common", v, "");
    }
    t.release("left", "1.0.0", "common='^1'");
    t.release("right", "1.0.0", "common='1.1.0'");
    t.app("left='1.0.0'\nright='1.0.0'");
    let result = resolve(&t.app, false, false).unwrap();
    assert_eq!(result.len(), 3);
    assert!(
        fs::read_to_string(&result["common"])
            .unwrap()
            .contains("1.1.0")
    );
    let ok = t.lock();
    t.app("common='=1.2.0'\nright='1.0.0'");
    assert!(
        resolve(&t.app, true, false)
            .unwrap_err()
            .contains("conflict")
    );
    assert_eq!(t.lock(), ok);
}

#[test]
fn new_transitive_constraint_can_release_a_compatible_direct_pin() {
    let t = Site::new();
    t.release("base", "1.0.0", "");
    t.release("base", "1.2.0", "");
    t.release("user", "1.0.0", "base='1.0.0'");
    t.app("base='^1.0'");
    resolve(&t.app, false, false).unwrap();
    assert!(t.lock().contains("1.2.0"));
    t.app("base='^1.0'\nuser='^1'");
    resolve(&t.app, false, false).unwrap();
    assert!(!t.lock().contains("1.2.0"));
}

#[test]
fn update_rejects_rewritten_versions_and_preserves_lock() {
    let t = Site::new();
    t.release("stable", "1.0.0", "");
    t.app("stable='1.0.0'");
    resolve(&t.app, false, false).unwrap();
    let old = t.lock();
    let index = Path::new(&t.reg).join("index/stable.json");
    fs::write(index, format!(r#"{{"1.0.0":"{}"}}"#, "f".repeat(64))).unwrap();
    assert!(
        resolve(&t.app, true, false)
            .unwrap_err()
            .contains("SHA-256")
    );
    assert_eq!(t.lock(), old);
}

#[test]
fn explicit_registry_cache_can_be_reused_with_no_network_configuration() {
    let t = Site::new();
    t.release("local", "2.0.0", "");
    fs::write(
        t.app.join("velo.toml"),
        "[package]\nname='app'\nversion='1.0.0'\n[dependencies]\nlocal='2.0.0'\n",
    )
    .unwrap();
    let options = Options {
        registry: Some("../registry".into()),
        ..Options::default()
    };
    let dep = velo_pkg::resolve_with(&t.app, options).unwrap();
    assert_eq!(cached(&t.app).unwrap(), dep);
}

#[test]
fn package_is_deterministic_skips_secrets_and_rejects_unsafe_files() {
    let t = Site::new();
    let lib = t.project("tools", "1.0.0", "");
    fs::write(lib.join(".env"), "secret").unwrap();
    fs::write(lib.join("notes.txt"), "secret").unwrap();
    fs::create_dir_all(lib.join("target")).unwrap();
    fs::write(lib.join("target/test.vl"), "secret").unwrap();
    fs::write(lib.join("api.vlh"), "fn api() -> Int").unwrap();
    let (file, hash) = pack(&lib, None).unwrap();
    let bytes = fs::read_to_string(&file).unwrap();
    assert!(!bytes.contains("secret"));
    assert!(bytes.contains("api.vlh"));
    assert_eq!(hash, format!("{:x}", Sha256::digest(bytes)));
    assert_eq!(pack(&lib, None).unwrap(), (file, hash));
    publish(&lib, &t.reg).unwrap();
    assert!(
        publish(&lib, &t.reg)
            .unwrap_err()
            .contains("already published")
    );
    let other = t.project("other", "1.0.0", "x = {path='../tools'}");
    assert!(pack(&other, None).is_err());
    assert!(pack(&lib, Some(&lib.join("velo.toml"))).is_err());
}

#[test]
fn corrupt_payload_and_cache_fail_closed_without_replacing_lock() {
    let t = Site::new();
    t.release("tools", "1.0.0", "");
    t.app("tools='^1'");
    let map = resolve(&t.app, false, false).unwrap();
    let old = t.lock();
    let cache = &map["tools"];
    fs::write(cache, "changed").unwrap();
    assert!(cached(&t.app).unwrap_err().contains("SHA-256"));
    assert_eq!(t.lock(), old);
    fs::rename(
        cache.parent().unwrap().parent().unwrap(),
        t.root.join("saved"),
    )
    .unwrap();
    fs::write(
        Path::new(&t.reg).join("packages/tools/1.0.0.vlpkg"),
        "modified",
    )
    .unwrap();
    assert!(
        resolve(&t.app, false, false)
            .unwrap_err()
            .contains("SHA-256")
    );
    assert_eq!(t.lock(), old);
}

#[test]
fn invalid_archive_path_rejected_even_with_valid_hash() {
    let t = Site::new();
    t.app("bad='1.0.0'");
    let index = Path::new(&t.reg).join("index");
    let data = Path::new(&t.reg).join("packages/bad");
    fs::create_dir_all(&index).unwrap();
    fs::create_dir_all(&data).unwrap();
    for key in [
        "../escape.vl",
        "C:/escaped.vl",
        "NUL.vl",
        "src/../escape.vl",
        "src/file:ads.vl",
    ] {
        let bytes=serde_json::to_vec(&serde_json::json!({"format":1,"files":{key:"malicious","velo.toml":"[package]\nname='bad'\nversion='1.0.0'"}})).unwrap();
        fs::write(data.join("1.0.0.vlpkg"), &bytes).unwrap();
        fs::write(
            index.join("bad.json"),
            format!(r#"{{"1.0.0":"{:x}"}}"#, Sha256::digest(bytes)),
        )
        .unwrap();
        assert!(
            resolve(&t.app, false, false)
                .unwrap_err()
                .contains("unsafe archive")
        );
        assert!(!t.app.join(".velo/registry/escape.vl").exists());
        assert!(!t.app.join("velo.lock").exists());
    }
}

#[test]
fn manifest_edits_commit_only_after_resolution() {
    let t = Site::new();
    t.release("helper", "0.2.4", "");
    t.app("");
    let before = fs::read_to_string(t.app.join("velo.toml")).unwrap();
    let spec = |s: &str| Dependency {
        version: Some(s.to_owned()),
        ..Dependency::default()
    };
    assert!(add(&t.app, "helper", spec("^1"), Options::default()).is_err());
    assert_eq!(fs::read_to_string(t.app.join("velo.toml")).unwrap(), before);
    assert_eq!(
        add(&t.app, "helper", spec("~0.2"), Options::default()).unwrap(),
        1
    );
    assert!(t.lock().contains("helper"));
    assert_eq!(remove(&t.app, "helper", Options::default()).unwrap(), 0);
    assert!(!t.lock().contains("helper"));
    assert!(
        fs::read_to_string(t.app.join("velo.toml"))
            .unwrap()
            .contains("# preserve me")
    );
}

#[test]
fn http_publish_get_and_cached_offline() {
    let t = Site::new();
    t.app("");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let reg = format!("http://{}/v1", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let mut objects: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for _ in 0..6 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap();
            let file = parts.next().unwrap().to_owned();
            assert!(file.starts_with("/v1/"));
            let mut size = 0usize;
            loop {
                let mut hdr = String::new();
                assert!(reader.read_line(&mut hdr).unwrap() > 0);
                if hdr.trim().is_empty() {
                    break;
                }
                if let Some(len) = hdr.strip_prefix("Content-Length: ") {
                    size = len.trim().parse().unwrap();
                }
            }
            let (status, data) = if method == "PUT" {
                let mut bytes = vec![0; size];
                reader.read_exact(&mut bytes).unwrap();
                objects.insert(file, bytes);
                (201, vec![])
            } else if let Some(bytes) = objects.get(&file) {
                (200, bytes.clone())
            } else {
                (404, vec![])
            };
            write!(
                stream,
                "HTTP/1.1 {status} response\r\nContent-Length: {}\r\n\r\n",
                data.len()
            )
            .unwrap();
            stream.write_all(&data).unwrap();
        }
        objects
    });
    publish(&t.project("tools", "1.0.0", ""), &reg).unwrap();
    add(
        &t.app,
        "tools",
        Dependency {
            version: Some("1.0.0".into()),
            registry: Some(reg),
            ..Dependency::default()
        },
        Options::default(),
    )
    .unwrap();
    assert_eq!(worker.join().unwrap().len(), 2);
    assert!(resolve(&t.app, false, true).unwrap().contains_key("tools"));
}
