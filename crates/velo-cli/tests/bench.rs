//! These smoke tests intentionally require neither external comparison tool.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("velo lab {name} {}", std::process::id()));
        fs::create_dir_all(root.join("benchmarks/suite")).unwrap();
        Self(root)
    }

    fn cli(&self) -> Command {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_velo"));
        cli.current_dir(&self.0)
            .env("VELO_BENCH_CXX", self.0.join("unavailable-compiler"))
            .env("VELO_BENCH_PYTHON", self.0.join("unavailable-interpreter"))
            .arg("bench");
        cli
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn installed_suite_is_a_fallback_and_explicit_root_wins() {
    let f = Fixture::new("outside");
    let bin = f.0.join(format!("velo{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_velo"), &bin).unwrap();
    let cwd = f.0.join("other project");
    fs::create_dir(&cwd).unwrap();
    // Distinct diagnostics identify the chosen suite without linking or running code.
    let probe = |args: &[&str], marker: &str| {
        let result = Command::new(&bin)
            .current_dir(&cwd)
            .args(["bench", "--quick", "--case", "sieve"])
            .args(args)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let diagnostic = String::from_utf8(result.stderr).unwrap();
        assert!(diagnostic.contains(marker), "{diagnostic}");
    };
    let make_suite = |base: PathBuf, marker: &str| {
        let suite = base.join("suite");
        fs::create_dir_all(&suite).unwrap();
        fs::write(suite.join("outputs.md5"), "").unwrap();
        fs::write(
            suite.join("sieve.vl"),
            format!("fn main():\n    print({marker})\n"),
        )
        .unwrap();
    };
    make_suite(f.0.join("benchmarks"), "from_installation");
    probe(&[], "from_installation");
    make_suite(cwd.join("benchmarks"), "from_working_directory");
    probe(&[], "from_working_directory");
    make_suite(cwd.join("other-suite"), "from_explicit_root");
    probe(&["--root", "other-suite"], "from_explicit_root");
}

#[test]
fn fixed_input_fingerprints_do_not_require_external_tools() {
    let f = Fixture::new("inputs");
    let result = f
        .cli()
        .args(["--quick", "--generate-only"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let text = String::from_utf8(result.stdout).unwrap();
    for hash in [
        "9fad1085a53ce0d9fc49b49b27393572",
        "f1f92afdd600d0da9303ba0afc171b04",
        "113ded51207c5ad34afaa4d0f71552e3",
        "63a98316f78c5127e702db8fbea612a6",
        "f4f9a8633846a094ba854ce4b2f6f922",
        "5d550d7b8c98b4402ed7751f6408fdd1",
    ] {
        assert!(text.contains(hash), "{text}");
    }
    let records = f.read("target/velo-bench/quick/json.in");
    assert_eq!(records.len(), 65536);
    assert!(records.starts_with("[\n{\"key\":\"g0448\",\"value\":93623},\n"));
    assert!(records.trim_end().ends_with("}\n]"));
    assert!(!f.0.join("target/velo-bench/quick/report.md").exists());
}

#[test]
fn native_pair_and_failure_preserve_reports() {
    let f = Fixture::new("report");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/suite");
    let suite = f.0.join("benchmarks/suite");
    for file in ["sieve.vl", "outputs.md5"] {
        fs::copy(src.join(file), suite.join(file)).unwrap();
    }
    let official = "benchmarks/V5_BENCHMARK_REPORT.md";
    fs::write(f.0.join(official), "previous").unwrap();
    let args = ["--quick", "--case", "sieve"];
    let output = f.cli().args(args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let log = String::from_utf8(output.stdout).unwrap();
    assert_eq!(log.matches("warmup").count(), 1);
    assert_eq!(log.matches("sample").count(), 2);
    let report = "target/velo-bench/quick/report.md";
    let previous = f.read(report);
    assert!(previous.contains("983fb47eae1723ea3d8c9a22fb729233"));
    assert!(previous.contains("| sieve | O0 |") && previous.contains("| sieve | O3 |"));
    assert_eq!(previous.matches("| sieve |").count(), 4);

    fs::write(suite.join("sieve.vl"), "fn main():\n    print(0)\n").unwrap();
    let bad = f.cli().args(args).output().unwrap();
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("stdout MD5 mismatch"));
    assert_eq!(f.read(report), previous);
    let missing = f.cli().arg("--compare-cpp").output().unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("VELO_BENCH_CXX"));
    assert_eq!(f.read(official), "previous");
}
