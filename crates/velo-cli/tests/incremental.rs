//! Exercise real CLI processes. A new process cannot hit an in-memory memo.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const MAIN: &str = include_str!("../../../examples/stage19/src/main.vl");
const MATH: &str = include_str!("../../../examples/stage19/src/math.vl");
const STAGES: [&str; 4] = ["typecheck_fn", "lower_ir", "optimize_ir", "codegen_unit"];

struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "incremental {}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("velo.toml"),
            include_str!("../../../examples/stage19/velo.toml"),
        )
        .unwrap();
        fs::write(root.join("src/main.vl"), MAIN).unwrap();
        let project = Self(root);
        project.math(MATH);
        project
    }
    fn math(&self, text: &str) {
        fs::write(self.0.join("src/math.vl"), text).unwrap();
    }
    fn run(&self, args: &[&str]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .args(args)
            .arg("--timings")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }
    fn build(&self, expected: i64, options: &[&str]) -> String {
        let mut args = vec!["build", "-O3", "-o", "demo"];
        args.extend_from_slice(options);
        let report = self.run(&args);
        let out = Command::new(self.0.join(format!("demo{}", std::env::consts::EXE_SUFFIX)))
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim(),
            expected.to_string(),
            "{report}"
        );
        report
    }
    fn entries(&self, stage: &str) -> Vec<PathBuf> {
        let version = fs::read_dir(self.0.join("target/velo-cache"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::read_dir(version.join(stage))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn counts(report: &str, stages: &[&str], hits: usize, misses: usize) {
    for stage in stages {
        let line = report
            .lines()
            .find(|l| l.split_whitespace().next() == Some(stage))
            .unwrap_or_else(|| panic!("missing {stage} in {report}"));
        let mut fields = line
            .split_whitespace()
            .skip(2)
            .map(|x| x.parse::<usize>().unwrap());
        assert_eq!(
            (fields.next(), fields.next()),
            (Some(hits), Some(misses)),
            "{stage}\n{report}"
        );
    }
}

#[test]
fn check_and_build_share_results_and_cut_off_at_the_module_boundary() {
    let p = Project::new();
    counts(&p.run(&["check"]), &["parse_file", "typecheck_fn"], 0, 2);
    let first = p.build(42, &[]);
    counts(
        &first,
        &["parse_file", "file_symbols", "typecheck_fn"],
        2,
        0,
    );
    counts(&first, &STAGES[1..], 0, 2);
    assert_eq!(p.entries("lower_ir").len(), 2);
    assert_eq!(p.entries("graph").len(), 1);
    counts(&p.build(42, &[]), &STAGES, 2, 0);
    let edited = MATH.replace("+ delta", "+ delta + 100");
    p.math(&edited);
    let body = p.build(142, &[]);
    counts(&body, &STAGES, 1, 1);
    assert!(!body.contains("rebuilt main"), "{body}");
    assert!(body.contains("rebuilt math.bump"), "{body}");
    // The signature changes, even though its native calling convention is unchanged.
    p.math(&edited.replace("= 1", "= 3"));
    counts(&p.build(144, &[]), &STAGES, 0, 2);
    counts(&p.run(&["check"]), &["typecheck_fn"], 2, 0);
}

#[test]
fn a_broken_object_or_ir_is_a_local_miss_and_diagnostics_can_be_regenerated() {
    let p = Project::new();
    counts(&p.build(42, &[]), &STAGES, 0, 2);
    let objects: Vec<_> = p
        .entries("objects")
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == velo_codegen::OBJECT)
        })
        .collect();
    assert_eq!(objects.len(), 2);
    fs::write(&objects[0], b"truncated").unwrap();
    fs::write(&p.entries("lower_ir")[0], b"truncated").unwrap();
    let repaired = p.build(42, &[]);
    counts(&repaired, &["lower_ir", "codegen_unit"], 1, 1);
    counts(&repaired, &["typecheck_fn", "optimize_ir"], 2, 0);
    counts(&p.build(42, &[]), &STAGES, 2, 0);
    let listings = ["--emit-clif", "--emit-asm", "--emit-ir"];
    counts(&p.build(42, &listings), &["codegen_unit"], 0, 2);
    counts(&p.build(42, &listings), &STAGES, 2, 0);
    for ext in ["clif", "s"] {
        assert!(
            p.0.join("demo")
                .with_extension(ext)
                .metadata()
                .unwrap()
                .len()
                > 64
        );
    }
}

#[test]
fn copied_inline_body_is_an_optimization_dependency_only() {
    let p = Project::new();
    let src = format!("@inline(always)\n{MATH}");
    p.math(&src);
    p.build(42, &[]);
    p.math(&src.replace("+ delta", "+ delta + 77"));
    let change = p.build(119, &[]);
    counts(&change, &["typecheck_fn", "lower_ir"], 1, 1);
    assert!(
        change
            .lines()
            .any(|line| line.starts_with("  rebuilt main")),
        "{change}"
    );
    let warm = p.build(119, &[]);
    counts(&warm, &["typecheck_fn", "lower_ir"], 2, 0);
}

#[test]
fn header_interface_drives_reuse_even_when_a_pch_is_rebuilt() {
    let p = Project::new();
    let header = p.0.join("src/bump.vlh");
    let signature = "fn bump(x: Int, delta: Int = 1) -> Int\n";
    fs::write(&header, signature).unwrap();
    fs::write(
        p.0.join("src/main.vl"),
        "include \"bump.vlh\"\nfn main():\n    print(bump(41))\n",
    )
    .unwrap();
    fs::write(
        p.0.join("src/bump.vl"),
        "@inline(never)\nfn bump(x: Int, delta: Int) -> Int:\n    return x + delta\n",
    )
    .unwrap();
    let first = p.build(42, &[]);
    counts(&first, &["header_interface"], 0, 1);
    let warm = p.build(42, &[]);
    counts(&warm, &["parse_file"], 3, 0);
    counts(&warm, &STAGES, 2, 0);
    fs::write(&header, format!("# changed location\n{signature}")).unwrap();
    let shifted = p.build(42, &[]);
    counts(&shifted, &["parse_file"], 2, 1);
    counts(&shifted, &["header_interface"], 1, 0);
    counts(&shifted, &STAGES, 2, 0);
    fs::write(&header, signature.replace("= 1", "= 3")).unwrap();
    let edited = p.build(44, &[]);
    counts(&edited, &["header_interface"], 0, 1);
    counts(&edited, &STAGES, 0, 2);
}

#[test]
fn cfg_is_reapplied_after_a_parse_hit() {
    let p = Project::new();
    p.math(&format!(
        "@cfg(feature = \"alt\")\n{}\n@cfg(not(feature = \"alt\"))\n{}",
        MATH.replace("+ delta", "+ delta + 3"),
        MATH
    ));
    p.build(42, &[]);
    let alternate = p.build(45, &["-D", "alt"]);
    counts(&alternate, &["parse_file"], 2, 0);
    counts(&alternate, &STAGES, 1, 1);
    let back = p.build(42, &[]);
    counts(&back, &["codegen_unit"], 2, 0);
}
