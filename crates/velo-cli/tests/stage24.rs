//! End-to-end tests execute the CLI with its own native runtime. The ABI
//! oracle is a Rust cdylib; no third-party compiler or network is needed.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("stage24 {name} {}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn velo(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
    fn run(&self, args: &[&str]) -> String {
        success(self.velo(args))
    }
    fn native(&self, source: &str) -> String {
        let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
        self.run(&["build", source, "-O3", "--lto", "-o", &exe]);
        success(Command::new(self.0.join(exe)).output().unwrap())
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

#[test]
fn native_system_exports_jit_and_aot() {
    let dir = Dir::new("system");
    fs::write(
        dir.0.join("main.vl"),
        include_str!("../../../examples/stage24/ffi.vl"),
    )
    .unwrap();
    let jit = dir.run(&["run", "main.vl"]);
    assert_eq!(jit.trim(), "strlen = 4, sqrt = 9, suffix = lo");
    assert_eq!(dir.native("main.vl"), jit);
    fs::write(
        dir.0.join("bad.vl"),
        "extern \"C\" fn abs(n: i32) -> i32\nfn main():\n    print(abs(-1))\n",
    )
    .unwrap();
    let rejected = dir.velo(&["check", "bad.vl"]);
    assert!(!rejected.status.success());
    let err = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        err.contains("unsafe") && err.contains("bad.vl:3:") && err.contains('~'),
        "{err}"
    );
}

#[test]
fn repr_c_mixed_width_aggregates_reference_writeback_and_enum_order() {
    let dir = Dir::new("C ABI");
    let lib = dir
        .0
        .join(format!("oracle{}", std::env::consts::DLL_SUFFIX));
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    success(
        Command::new(rustc)
            .args(["--edition=2024", "--crate-type=cdylib"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ffi.rs"))
            .arg("-o")
            .arg(&lib)
            .output()
            .unwrap(),
    );
    fs::write(
        dir.0.join("main.vl"),
        include_str!("fixtures/ffi.vl").replace("LIBRARY", lib.to_str().unwrap()),
    )
    .unwrap();
    let expected = "-6 2.5 123 -10 3.75\n2 1 -3\n-5 125 -6 1\n";
    assert_eq!(dir.run(&["run", "main.vl"]), expected);
    assert_eq!(dir.run(&["run", "-O3", "main.vl"]), expected);
    assert_eq!(dir.native("main.vl"), expected);
    for target in ["windows-x86_64", "linux-x86_64", "macos-arm64"] {
        dir.run(&[
            "build",
            "main.vl",
            "--emit-object",
            "--target",
            target,
            "-o",
            &format!("{target}.o"),
        ]);
    }
}

#[test]
fn doc_collects_project_headers_impls_and_executes_imports() {
    let dir = Dir::new("guide");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/stage24/docs");
    for path in [
        "velo.toml",
        "include/geometry.vlh",
        "src/geometry.vl",
        "src/main.vl",
        "src/lib.vl",
    ] {
        let dest = dir.0.join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(src.join(path), dest).unwrap();
    }
    dir.run(&["doc"]);
    let index = fs::read_to_string(dir.0.join("target/doc/search_index.json")).unwrap();
    for text in ["perimeter", "square_area", "Measure", "Square", "std.math"] {
        assert!(index.contains(text), "{text}");
    }
    let output = dir.run(&["test", "--doc"]);
    assert!(
        output.contains("square_area") && output.contains("1 passed"),
        "{output}"
    );
    let library = dir.0.join("src/lib.vl");
    fs::write(
        &library,
        fs::read_to_string(&library)
            .unwrap()
            .replace("6), 36", "6), 35"),
    )
    .unwrap();
    dir.run(&["doc", "--no-std"]);
    let index = fs::read_to_string(dir.0.join("target/doc/search_index.json")).unwrap();
    assert!(!index.contains("std.math"));
    let bad = dir.velo(&["test", "--doc"]);
    assert!(!bad.status.success());
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("1 failed"),
        "{bad:?}"
    );
}

#[test]
fn embedded_docs_are_available_outside_the_checkout() {
    let dir = Dir::new("offline");
    dir.run(&["doc", "std", "-o", "site"]);
    assert!(dir.0.join("site/index.html").exists());
    let text = fs::read_to_string(dir.0.join("site/search_index.json")).unwrap();
    assert!(text.contains("std.ffi") && text.contains("std.math"));
    let report = dir.run(&["test", "--doc", "std", "--exact", "std.math.gcd#1"]);
    assert!(report.contains("1 passed"), "{report}");
}
