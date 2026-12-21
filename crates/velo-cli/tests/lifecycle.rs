//! 通过真实 velo 进程验证项目、原生程序和跨文件测试的完整生命周期。
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Sandbox(PathBuf);

fn assert_frontend_only(target: &Path) {
    let entries = fs::read_dir(target)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(entries, ["velo-cache"]);
    for version in fs::read_dir(target.join("velo-cache")).unwrap() {
        let dir = version.unwrap().path();
        assert!(dir.join("typecheck").is_dir());
        for stage in ["lower_ir", "optimize_ir", "objects"] {
            assert!(!dir.join(stage).exists(), "{stage} ran during check");
        }
    }
}

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(base).unwrap();
        let root = base.canonicalize().unwrap().join(format!(
            "velo 项目 {}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn run(&self, dir: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(self.0.join(dir))
            .args(["--lang", "en", "--color", "never"])
            .args(args)
            .output()
            .unwrap()
    }

    fn ok(&self, dir: &str, args: &[&str]) -> String {
        let out = self.run(dir, args);
        assert!(out.status.success(), "{args:?} {out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        assert_eq!(
            self.0.parent(),
            Some(
                Path::new(env!("CARGO_TARGET_TMPDIR"))
                    .canonicalize()
                    .unwrap()
                    .as_path()
            )
        );
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn scaffold_nested_discovery_and_argument_boundary() {
    let temp = Sandbox::new();
    temp.ok(".", &["new", "projects/my-app"]);
    for file in ["velo.toml", "src/main.vl", "tests/smoke.vl", ".gitignore"] {
        assert!(temp.0.join("projects/my-app").join(file).is_file());
    }
    assert_eq!(
        temp.ok(".", &["run", "projects/my-app"]),
        "Hello, my-app!\n"
    );
    assert_eq!(temp.ok("projects/my-app/src", &["run"]), "Hello, my-app!\n");
    assert_eq!(
        temp.ok("projects/my-app", &["run", "velo.toml"]),
        "Hello, my-app!\n"
    );
    temp.write("projects/my-app/src/main.vl", "from std.cli import args\nfn main():\n    let argv = args()\n    print(argv.len())\n    print(argv[0])\n    print(argv[1])\n    print(argv[2])\n");
    assert!(!temp.run(".", &["new", "projects/my-app"]).status.success());
    assert!(!temp.run(".", &["new", "bad name"]).status.success());
    assert!(!temp.0.join("bad name").exists());
    for target in ["src/main.vl", "."] {
        assert_eq!(
            temp.ok(
                "projects/my-app",
                &["run", target, "-O2", "--", "--help", "hello 世界", "-O3"]
            ),
            "3\n--help\nhello 世界\n-O3\n"
        );
    }
    assert_eq!(
        temp.ok("projects/my-app", &["run", "--", "a", "b", "-c"]),
        "3\na\nb\n-c\n"
    );
    temp.ok("projects/my-app/src", &["pkg", "--offline"]);
    assert!(temp.0.join("projects/my-app/velo.lock").is_file());
}

#[test]
fn project_check_has_no_codegen_and_build_reports_real_size() {
    let temp = Sandbox::new();
    temp.ok(".", &["new", "sample"]);
    temp.write(
        "sample/src/main.vl",
        "fn main():\n    let x: Int = \"bad\"\n",
    );
    let check = temp.run("sample", &["check"]);
    assert!(!check.status.success());
    let msg = String::from_utf8(check.stderr).unwrap();
    assert!(
        msg.contains("main.vl:2:") && msg.contains('~') && msg.contains("Help:"),
        "{msg}"
    );
    temp.write("sample/src/main.vl", "fn main():\n    print(6 * 7)\n");
    assert_eq!(temp.ok("sample", &["check"]), "");
    assert_frontend_only(&temp.0.join("sample/target"));
    assert!(
        !temp
            .run("sample", &["build", "-o", "velo.toml"])
            .status
            .success()
    );
    for (args, name, level) in [
        (&["build"][..], "target/sample", "-O2"),
        (
            &["build", "src/main.vl", "-O0", "-o", "bin/out"][..],
            "bin/out",
            "-O0",
        ),
        (&["build", "-O3", "-o", "bin/fast"][..], "bin/fast", "-O3"),
    ] {
        let log = temp.ok("sample", args);
        let exe = temp
            .0
            .join("sample")
            .join(name)
            .with_extension(std::env::consts::EXE_EXTENSION);
        assert!(
            log.contains(&format!("{} bytes", exe.metadata().unwrap().len()))
                && log.contains(" ms")
                && log.contains(level),
            "{log}"
        );
        let run = Command::new(exe).current_dir(&temp.0).output().unwrap();
        assert!(run.status.success(), "{run:?}");
        assert_eq!(run.stdout, b"42\n");
    }
}

#[test]
fn parallel_discovery_covers_nested_modules_and_independent_tests_once() {
    let temp = Sandbox::new();
    temp.ok(".", &["new", "suite"]);
    temp.write(
        "suite/src/main.vl",
        "mod nested\nfn main():\n    print(0)\n@test\nfn entry_test():\n    print(1)\n",
    );
    temp.write(
        "suite/src/nested.vl",
        "mod child\n@test\nfn nested_test():\n    print(2)\n",
    );
    temp.write(
        "suite/src/nested/child.vl",
        "@test\nfn leaf():\n    print(3)\n",
    );
    temp.write(
        "suite/tests/other/sub.vl",
        "@test\nfn smoke():\n    print(4)\n",
    );
    for dir in ["target", ".velo", ".git", "vendor/demo"] {
        temp.write(&format!("suite/{dir}/ignored.vl"), "@test\nfn invalid(\n");
    }
    temp.write(
        "suite/vendor/demo/velo.toml",
        "[package]\nname = 'demo'\nversion = '0.1.0'\n",
    );
    let report = temp.ok(".", &["test", "suite", "-j2"]);
    assert!(
        report.contains("5 passed, 0 failed")
            && report.contains("100.0%")
            && report.contains("2 worker"),
        "{report}"
    );
    assert_eq!(report.matches("test smoke ... ok").count(), 2, "{report}");
    assert_eq!(report.matches("test nested.child.leaf ... ok").count(), 1);
    let filtered = temp.ok("suite", &["test", "--exact", "nested.child.leaf"]);
    assert!(
        filtered.contains("1 passed") && !filtered.contains("smoke"),
        "{filtered}"
    );
    assert!(!temp.run("suite", &["test", "-j0"]).status.success());
    temp.write(
        "suite/tests/broken.vl",
        "from std.test import assert_eq\n@test\nfn failed():\n    assert_eq(1, 2)\n",
    );
    let failed = temp.run("suite", &["test", "-j3"]);
    assert!(!failed.status.success());
    let err = String::from_utf8(failed.stderr).unwrap();
    assert!(
        err.contains("5 passed, 1 failed") && err.contains("83.3%") && err.contains("broken.vl"),
        "{err}"
    );
    assert!(
        String::from_utf8(failed.stdout)
            .unwrap()
            .contains("test smoke ... ok")
    );
}

#[test]
fn project_library_and_path_dependencies_are_real_modules() {
    let temp = Sandbox::new();
    temp.write(
        "dep/velo.toml",
        "[package]\nname = 'upstream'\nversion = '1.0.0'\n",
    );
    temp.write("dep/src/lib.vl", "pub mod inner\nfn hidden() -> Int:\n    return 7\n@test\nfn dependency_test():\n    print(100)\n");
    temp.write(
        "dep/src/inner.vl",
        "pub fn twice(n: Int) -> Int:\n    return n + n\n",
    );
    temp.write(
        "app/velo.toml",
        "[package]\nname = 'my-app'\nversion = '1'\n[dependencies]\nops = { path = '../dep' }\n",
    );
    temp.write("app/src/lib.vl", "from ops.inner import twice\npub fn answer() -> Int:\n    return twice(21)\n@test\nfn library_test():\n    print(7)\n");
    temp.write(
        "app/src/main.vl",
        "import my_app\nfn main():\n    print(my_app.answer())\n",
    );
    temp.write("app/tests/integration.vl", "from my_app import answer\nfrom std.test import assert_eq\n@test\nfn works():\n    assert_eq(answer(), 42)\n");
    assert_eq!(temp.ok(".", &["run", "app"]), "42\n");
    assert!(temp.0.join("app/velo.lock").is_file());
    let tests = temp.ok("app", &["test"]);
    assert!(
        tests.contains("2 passed") && !tests.contains("dependency_test"),
        "{tests}"
    );
    temp.write(
        "app/src/main.vl",
        "from ops import hidden\nfn main():\n    print(hidden())\n",
    );
    let out = temp.run("app", &["check"]);
    assert!(!out.status.success());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("main.vl:1:") && err.contains("private"),
        "{err}"
    );
}

#[test]
fn project_check_visits_test_files_and_nested_imports_without_running_code() {
    let temp = Sandbox::new();
    temp.ok(".", &["new", "frontend"]);
    temp.write(
        "frontend/src/main.vl",
        "mod sub\nfn main():\n    print(sub.read())\n",
    );
    temp.write(
        "frontend/src/sub.vl",
        "from frontend import value\npub fn read() -> Int:\n    return value()\n",
    );
    temp.write(
        "frontend/src/lib.vl",
        "pub fn value() -> Int:\n    return 42\n",
    );
    temp.write(
        "frontend/tests/errors.vl",
        "@test\nfn example():\n    print(unknown)\n",
    );
    assert_eq!(temp.ok("frontend", &["check", "src/main.vl"]), "");
    let failure = temp.run("frontend", &["check"]);
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("errors.vl:3:"));
    temp.write(
        "frontend/tests/errors.vl",
        "@test\nfn example():\n    print(1 / 0)\n",
    );
    assert_eq!(temp.ok("frontend", &["check"]), "");
    assert_eq!(temp.ok("frontend", &["run"]), "42\n");
    assert_frontend_only(&temp.0.join("frontend/target"));
}

#[test]
fn executable_help_lists_the_complete_toolchain() {
    let temp = Sandbox::new();
    let help = temp.ok(".", &["--help"]);
    for subcommand in ["new", "run", "build", "test", "fmt", "repl", "check", "pkg"] {
        assert!(help.contains(subcommand), "{help}");
        let usage = temp.ok(".", &[subcommand, "--help"]);
        assert!(
            usage.contains("Usage:") && usage.contains("--lang") && usage.contains("--color"),
            "{usage}"
        );
    }
}
