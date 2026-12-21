use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("listings {name} {}", std::process::id()));
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn exe(&self) -> PathBuf {
        self.0
            .join(format!("hot loop{}", std::env::consts::EXE_SUFFIX))
    }
    fn read(&self, ext: &str) -> String {
        fs::read_to_string(self.exe().with_extension(ext)).unwrap()
    }
    fn cli(&self) -> Command {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_velo"));
        cli.current_dir(&self.0)
            .arg("build")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/stage17/hot_loop.vl"));
        cli
    }
    fn build(&self, flags: &[&str]) {
        let out = self
            .cli()
            .args(flags)
            .arg("-o")
            .arg(self.exe())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let run = Command::new(self.exe())
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        assert_eq!(run.stdout, b"10416\n");
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn fast_uses_the_same_native_pipeline_and_rejects_cross_compilation() {
    let f = Fixture::new("fast");
    f.build(&["--fast", "--emit-ir", "--emit-asm"]);
    let ir = f.read("after.ir");
    let asm = f.read("s");
    assert!(asm.lines().next().unwrap().contains("Native"));
    f.build(&[
        "-O3",
        "--lto",
        "-C",
        "target-cpu=native",
        "--unchecked-bounds",
        "--emit-ir",
        "--emit-asm",
    ]);
    assert_eq!(ir, f.read("after.ir"));
    assert_eq!(asm, f.read("s"));
    let out = f
        .cli()
        .args(["--fast", "--target", "wasm32-wasi"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("target-cpu=generic"));
}

#[test]
fn one_build_correlates_optimized_ssa_clif_and_native_ranges() {
    let f = Fixture::new("combined");
    f.build(&["-O3", "--lto", "--emit-ir", "--emit-clif", "--emit-asm"]);
    let before = f.read("before.ir");
    let after = f.read("after.ir");
    let clif = f.read("clif");
    let assembly = f.read("s");
    assert!(before.contains("call square("));
    assert!(!after.contains("call square("));
    for text in [&before, &after, &clif, &assembly] {
        assert!(text.contains("Velo function sum_squares"));
        assert!(text.contains("hot_loop.vl:7:1"));
    }
    let mul = after.lines().find(|line| line.contains(" = Mul ")).unwrap();
    let marker = mul.split_whitespace().next().unwrap();
    assert!(clif.contains("function u0:") && clif.contains("block0:"));
    assert!(
        clif.lines()
            .any(|line| line.starts_with(marker) && line.contains("mul"))
    );
    assert!(assembly.contains(&format!("# {marker}  +")));
    assert!(assembly.contains("bytes before relocation"));
    assert!(assembly.contains("velo_main:"));
    #[cfg(target_arch = "x86_64")]
    {
        assert!(assembly.contains("# x86-64 disassembly (Intel, before relocation)"));
        assert!(
            assembly.lines().any(|line| line.starts_with('+')
                && line.contains(marker)
                && line.contains("imul "))
        );
        assert!(assembly.lines().any(|line| line.starts_with('+')
            && line.contains("# reloc")
            && line.contains("velo_frame_push")));
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn disassembler_skips_inline_jump_table_and_finds_case_blocks() {
    let f = Fixture::new("jump-table");
    fs::write(
        f.0.join("dispatch.vl"),
        r#"@inline(never)
fn classify(x: Int) -> Int:
    match x:
        case 0:
            return 11
        case 1:
            return 17
        case 2:
            return 23
        case _:
            return 29

fn main():
    print(classify(1))
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_velo"))
        .current_dir(&f.0)
        .args([
            "build",
            "dispatch.vl",
            "-O0",
            "--emit-asm",
            "--emit-clif",
            "-o",
        ])
        .arg(f.exe())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(f.read("clif").contains("br_table"));
    let listing = f.read("s");
    let body = listing
        .split("# x86-64 disassembly")
        .nth(1)
        .unwrap()
        .split("# Velo function")
        .next()
        .unwrap();
    let mut lines = body.lines();
    let gap = lines
        .find(|line| line.contains("not decoded"))
        .expect("inline table");
    let (start, end) = gap
        .split_whitespace()
        .nth(1)
        .unwrap()
        .split_once("..")
        .unwrap();
    let offset = |s: &str| usize::from_str_radix(s.trim_start_matches('+'), 16).unwrap();
    assert!(offset(end) - offset(start) >= 12, "{gap}");
    assert!(lines.any(|line| line.starts_with('+') && line.contains("ret")));
}

#[test]
fn independent_outputs_and_profile_protection() {
    let f = Fixture::new("independent");
    f.build(&["-O0", "--emit-ir", "--pgo-gen"]);
    assert!(f.read("before.ir").contains("count.branch"));
    assert_eq!(
        f.read("before.ir").lines().skip(1).collect::<Vec<_>>(),
        f.read("after.ir").lines().skip(1).collect::<Vec<_>>()
    );
    assert!(!f.exe().with_extension("clif").exists());
    assert!(!f.exe().with_extension("s").exists());
    let data = f.0.join("velo.profdata");
    let collision = f.exe().with_extension("clif");
    fs::copy(&data, &collision).unwrap();
    let result = f
        .cli()
        .args(["--emit-clif", "--pgo-use"])
        .arg(&collision)
        .arg("-o")
        .arg(f.exe())
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read(&data).unwrap(), fs::read(&collision).unwrap());
    f.build(&["--emit-clif", "--pgo-use=velo.profdata"]);
    assert!(f.read("clif").contains("; Velo function velo_main"));
    assert!(!f.read("clif").contains("atomic_rmw"));
    assert!(!f.exe().with_extension("s").exists());
}

#[test]
fn conflicts_and_link_failures_leave_existing_listings_alone() {
    let f = Fixture::new("failure");
    let flags = ["--emit-clif", "--emit-ir", "--emit-asm"];
    let clif = f.exe().with_extension("clif");
    let collision = f.cli().args(flags).arg("-o").arg(&clif).output().unwrap();
    assert!(!collision.status.success());
    assert!(!clif.exists());
    let old = ["before.ir", "after.ir", "clif", "s"];
    for ext in old {
        fs::write(f.exe().with_extension(ext), "old").unwrap();
    }
    let failure = f
        .cli()
        .args(flags)
        .arg("-o")
        .arg(f.exe())
        .env("RUSTC", "nonexistent-velo-linker")
        .output()
        .unwrap();
    assert!(!failure.status.success());
    for ext in old {
        assert_eq!(f.read(ext), "old");
    }
    assert_eq!(fs::read_dir(&f.0).unwrap().count(), old.len());
}
