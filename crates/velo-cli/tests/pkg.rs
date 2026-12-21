//! 用临时项目和本地 Git 仓库验证包管理器。不访问网络或用户仓库。

#[path = "../../velo-pkg/src/cleanup.rs"]
mod cleanup;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(base).unwrap();
        let dir = base.canonicalize().unwrap().join(format!(
            "pkg-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.0.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn package(&self, dir: &str, dependencies: &str) {
        self.write(
            &format!("{dir}/velo.toml"),
            &format!(
                "[package]\nname = 'demo'\nversion = '1.0.0'\n[dependencies]\n{dependencies}\n"
            ),
        );
        self.write(
            &format!("{dir}/src/lib.vl"),
            "pub fn answer() -> Int:\n    return 42\n",
        );
    }

    fn lock(&self) -> String {
        fs::read_to_string(self.0.join("velo.lock")).unwrap()
    }

    fn cli(&self, args: &[&str], success: bool) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.success(), success, "{args:?}: {out:?}");
        String::from_utf8(if success { out.stdout } else { out.stderr }).unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        for (key, _) in std::env::vars_os() {
            if key
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("GIT_")
            {
                cmd.env_remove(key);
            }
        }
        let out = cmd
            .current_dir(self.0.join("local repo"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args([
                "-c",
                "core.hooksPath=.git/disabled-hooks",
                "-c",
                "user.name=Velo",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "--", "."]);
        self.git(&["commit", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .canonicalize()
            .unwrap();
        assert_eq!(
            self.0.canonicalize().unwrap().parent(),
            Some(base.as_path())
        );
        if let Err(e) = cleanup::remove_tree(&self.0) {
            assert!(
                std::thread::panicking(),
                "could not remove {}: {e}",
                self.0.display()
            );
        }
    }
}

#[test]
fn recursive_path_graph_uses_declaring_manifest_and_compiles() {
    let p = Project::new();
    p.write("velo.toml", "[package]\nname='demo'\nversion='1'\nentry='app/start.vl'\n[dependencies]\nmath-plus={path='packages/math'}\nbase={path='packages/base'}\n");
    p.write(
        "app/start.vl",
        "from math_plus import get\nfn main():\n    print(get())\n",
    );
    p.write("packages/math/velo.toml", "[package]\nname='math'\nversion='2'\n[lib]\npath='api.vl'\n[dependencies]\nbase={path='../base'}\n");
    p.write(
        "packages/math/api.vl",
        "from base import answer\npub fn get() -> Int:\n    return answer()\n",
    );
    p.package("packages/base", "");
    p.cli(&["pkg", ".", "--offline"], true);
    let lock = p.lock();
    assert!(!lock.contains(env!("CARGO_TARGET_TMPDIR")));
    let parsed: toml::Value = toml::from_str(&lock).unwrap();
    assert_eq!(parsed["package"].as_array().unwrap().len(), 3);
    assert!(lock.contains("math_plus"));
    let file = p.0.join("velo.lock");
    let timestamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(timestamp)
        .unwrap();
    assert_eq!(p.cli(&["run", "."], true).trim(), "42");
    assert_eq!(p.lock(), lock);
    assert_eq!(fs::metadata(file).unwrap().modified().unwrap(), timestamp);
}

#[test]
fn cycles_conflicts_and_invalid_sources_leave_previous_lock_intact() {
    let p = Project::new();
    p.package(".", "a={path='a'}");
    p.package("a", "");
    p.cli(&["pkg"], true);
    let lock = p.lock();
    p.package("a", "root={path='..'}");
    assert!(p.cli(&["pkg"], false).contains("cycle"));
    p.package("a", "b={path='nested'}");
    p.package("a/nested", "");
    p.package("b", "");
    for (deps, expected) in [
        ("a={path='a'}\nb={path='b'}", "conflicting module"),
        ("x-y={path='b'}\nx_y={path='b'}", "conflicting module"),
        ("a={path='b',git='b'}", "either path or git"),
        ("a={git='-q'}", "invalid Git source"),
        ("a={git='b',tag='t',rev='r'}", "conflicting Git selectors"),
        ("a={git='b',branch='--help'}", "invalid Git"),
        ("std={path='b'}", "invalid module"),
    ] {
        p.package(".", deps);
        let msg = p.cli(&["pkg"], false);
        assert!(msg.contains(expected), "{msg}");
        assert_eq!(p.lock(), lock);
    }
}

#[test]
fn git_branch_is_locked_until_update_and_survives_offline() {
    let p = Project::new();
    p.package(".", "lib={git='local repo',branch='work'}");
    p.write(
        "src/main.vl",
        "from lib import answer\nfn main():\n    print(answer())\n",
    );
    p.package("local repo", "");
    p.git(&["init", "--template=", "-b", "work", "."]);
    let first = p.commit("first");
    assert!(p.cli(&["pkg", "--offline"], false).contains("offline"));
    assert!(!p.0.join("velo.lock").exists());
    p.write("local repo/src/lib.vl", "invalid staged data");
    p.git(&["add", "--", "src/lib.vl"]);
    let index = fs::read(p.0.join("local repo/.git/index")).unwrap();
    p.write("local repo/src/lib.vl", "invalid working tree data");
    p.cli(&["pkg"], true);
    assert_eq!(fs::read(p.0.join("local repo/.git/index")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(p.0.join("local repo/src/lib.vl")).unwrap(),
        "invalid working tree data"
    );
    let initial = p.lock();
    assert!(initial.contains(&first));
    p.write(
        "local repo/src/lib.vl",
        "pub fn answer() -> Int:\n    return 99\n",
    );
    let second = p.commit("second");
    p.cli(&["pkg"], true);
    assert_eq!(initial, p.lock());
    assert_eq!(p.cli(&["run", "."], true).trim(), "42");
    p.cli(&["pkg", "--update"], true);
    let updated = p.lock();
    assert!(updated.contains(&second));
    fs::rename(p.0.join("local repo"), p.0.join("hidden repo")).unwrap();
    p.cli(&["pkg", "--offline"], true);
    assert_eq!(p.cli(&["run", "."], true).trim(), "99");
    p.cli(&["pkg", "--update"], false);
    assert_eq!(updated, p.lock());
}

#[test]
fn git_tag_rev_and_checkout_boundaries() {
    let p = Project::new();
    p.package("local repo", "");
    p.git(&["init", "--template=", "-b", "work", "."]);
    let first = p.commit("first");
    p.git(&["tag", "v1"]);
    p.package("local repo", "escape={path='../../../..'}");
    p.commit("invalid dependency");
    for selector in ["tag='v1'".to_owned(), format!("rev='{first}'")] {
        p.package(".", &format!("lib={{git='local repo',{selector}}}"));
        p.cli(&["pkg"], true);
        assert!(p.lock().contains(&first));
    }
    p.package(".", "lib={git='local repo'}");
    assert!(p.cli(&["pkg"], false).contains("outside checkout"));
    assert!(p.lock().contains(&first));
}

#[test]
fn file_url_resolves_an_escaped_local_repository() {
    let p = Project::new();
    p.package("local repo", "");
    p.git(&["init", "--template=", "-b", "work", "."]);
    let first = p.commit("first");
    let repo = p.0.join("local repo");
    let path = repo
        .to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let escaped = path
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23");
    let url = format!("file:///{}", escaped.trim_start_matches('/'));
    p.package(".", &format!("dep={{git='{url}'}}"));
    p.cli(&["pkg"], true);
    assert!(p.lock().contains(&first));
    p.cli(&["pkg", "--offline"], true);
}

#[test]
fn pack_publish_add_import_update_and_remove_via_directory_registry() {
    let p = Project::new();
    p.package(".", "");
    p.write(
        "src/main.vl",
        "from plus_one import plus\nfn main():\n    print(plus(41))\n",
    );
    let publish = |version: &str, increment: i32| {
        p.write(
            "provider/velo.toml",
            &format!("[package]\nname='plus-one'\nversion='{version}'\n"),
        );
        p.write(
            "provider/src/lib.vl",
            &format!("pub fn plus(n: Int) -> Int:\n    return n + {increment}\n"),
        );
        let packed = p.cli(&["pkg", "pack", "provider", "-o", "publish.vlpkg"], true);
        assert!(packed.contains("SHA-256"));
        let result = p.cli(
            &["pkg", "publish", "provider", "--registry", "registry"],
            true,
        );
        assert!(result.contains(&format!("plus-one@{version}")));
        assert_eq!(
            fs::read(p.0.join("publish.vlpkg")).unwrap(),
            fs::read(p.0.join(format!("registry/packages/plus-one/{version}.vlpkg"))).unwrap()
        );
    };
    publish("1.2.0", 1);
    p.cli(
        &["pkg", "add", "plus-one@^1.2", "--registry", "registry"],
        true,
    );
    let pinned = p.lock();
    assert!(pinned.contains("sha256"));
    assert_eq!(p.cli(&["run", "."], true).trim(), "42");
    publish("1.4.0", 2);
    p.cli(&["pkg", "."], true);
    assert_eq!(p.lock(), pinned);
    p.cli(&["pkg", "update"], true);
    assert!(p.lock().contains("1.4.0"));
    fs::rename(p.0.join("registry"), p.0.join("gone")).unwrap();
    p.cli(&["pkg", "--offline"], true);
    assert_eq!(p.cli(&["run", "."], true).trim(), "43");
    p.cli(&["pkg", "remove", "plus-one"], true);
    assert!(!p.lock().contains("plus-one"));
}
