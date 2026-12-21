//! Exercise the real AOT writer, optimizer and linker with the same files users build.
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("pgo {name} {}", std::process::id()));
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn build(&self, name: &str, flags: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .arg("build")
            .args(flags)
            .args(["-o", name])
            .output()
            .unwrap()
    }

    fn run(&self, name: &str, flags: &[&str], want: &str) -> String {
        let exe = format!("{name}{EXE_SUFFIX}");
        let build = self.build(&exe, flags);
        assert!(build.status.success(), "{name}: {build:?}");
        let run = Command::new(self.0.join(exe))
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(run.status.success(), "{name}: {run:?}");
        assert_eq!(
            String::from_utf8(run.stdout).unwrap().replace('\r', ""),
            want
        );
        String::from_utf8(build.stdout).unwrap()
    }

    fn counts(&self) -> Vec<u64> {
        let data = fs::read(self.0.join("velo.profdata")).unwrap();
        assert_eq!(&data[..8], b"VELOPGO1");
        let n = u64::from_le_bytes(data[40..48].try_into().unwrap()) as usize;
        assert_eq!(data.len(), 80 + n * 8);
        data[48..48 + n * 8]
            .chunks_exact(8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
            .collect()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn header_module_and_stdlib_share_one_link_unit_and_profile() {
    let project = Project::new("modules");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/stage16");
    for file in [
        "velo.toml",
        "include/limits.vlh",
        "src/main.vl",
        "src/scores.vl",
    ] {
        let path = project.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(root.join(file), path).unwrap();
    }
    let asm = |name: &str| fs::read_to_string(project.0.join(format!("{name}.s"))).unwrap();
    let want = "505526\n12\n";
    project.run("base", &[".", "-O2", "--emit-asm"], want);
    assert!(asm("base").contains("# Velo function scores.unused_mode"));
    project.run("lto", &[".", "-O2", "--lto", "--emit-asm"], want);
    let before = asm("lto");
    assert!(!before.contains("# Velo function scores.unused_mode"));
    assert!(before.contains("# Velo function scores.mix"));
    assert!(before.contains("# Velo function std.math.gcd"));
    let saved = project.0.join("velo.profdata");
    assert!(!saved.exists());
    project.run("train", &[".", "-O2", "--lto", "--pgo-gen"], want);
    let counts = project.counts();
    assert!(
        counts.windows(2).any(|edges| edges == [11, 1013]),
        "{counts:?}"
    );
    fs::rename(&saved, project.0.join("my profile.data")).unwrap();
    let report = project.run(
        "use",
        &[
            ".",
            "-O2",
            "--lto",
            "--emit-asm",
            "--pgo-use=my profile.data",
        ],
        want,
    );
    assert!(report.contains("2 hot functions"), "{report}");
    assert!(!asm("use").contains("# Velo function scores.mix"));
    assert!(asm("use").contains("# Velo function scores.rank"));
    assert!(!saved.exists());
}

#[test]
fn standalone_profile_is_bound_to_its_program_and_cannot_overwrite_input() {
    let p = Project::new("standalone");
    let src = p.0.join("single.vl");
    fs::write(&src, "fn main():\n    print(17)\n").unwrap();
    let flags = ["single.vl", "-O0", "--pgo-use=velo.profdata"];
    assert!(!p.build("invalid", &flags).status.success());
    assert!(
        !p.build("invalid", &["single.vl", "--pgo-gen", "--pgo-use=other"])
            .status
            .success()
    );
    p.run("train", &["single.vl", "-O0", "--pgo-gen"], "17\n");
    assert_eq!(p.counts()[0], 1);
    p.run("use", &flags, "17\n");
    let profile = p.0.join("velo.profdata");
    let mut bytes = fs::read(&profile).unwrap();
    assert!(!p.build("./velo.profdata", &flags).status.success());
    assert_eq!(fs::read(&profile).unwrap(), bytes);
    fs::write(&src, "fn main():\n    print(18)\n").unwrap();
    let bad = p.build("stale", &flags);
    assert!(!bad.status.success() && String::from_utf8_lossy(&bad.stderr).contains("fingerprint"));
    bytes[48] ^= 1;
    fs::write(&profile, &bytes).unwrap();
    let bad = p.build("damaged", &flags);
    assert!(
        !bad.status.success() && String::from_utf8_lossy(&bad.stderr).contains("corrupt profile")
    );
}

#[test]
fn jump_table_keeps_holes_and_full_width_default_edges_distinct() {
    let project = Project::new("switch");
    fs::write(
        project.0.join("arms.vl"),
        r#"@inline(never)
fn classify(x: Int) -> Int:
    match x:
        case 0:
            return 11
        case 2:
            return 17
        case _:
            return 29

fn main():
    var total = 0
    for x in [0, 1, 1, 2, 2, 2, -1, 4294967296, 3, 4]:
        total = total + classify(x)
    print(total)
"#,
    )
    .unwrap();
    project.run("train", &["arms.vl", "-O3", "--pgo-gen"], "236\n");
    let counts = project.counts();
    // 1 is a hole and shares the fallback destination with four out-of-range keys.
    assert!(
        counts.windows(4).any(|arms| arms == [1, 2, 3, 4]),
        "{counts:?}"
    );
    project.run(
        "use",
        &["arms.vl", "-O3", "--pgo-use=velo.profdata"],
        "236\n",
    );
}
