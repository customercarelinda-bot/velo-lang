//! Cross-process cold/warm builds, not just a formatted dump of a test IR.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Temp(PathBuf);
impl Temp {
    fn project(example: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(base).unwrap();
        let path = base
            .canonicalize()
            .unwrap()
            .join(format!("region {} {example}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/stage20")
            .join(format!("{example}.vl"));
        fs::copy(source, path.join("main.vl")).unwrap();
        Self(path)
    }
    fn run(&self, cmd: &str, args: &[&str]) -> Output {
        Command::new(cmd)
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
    fn ok(&self, cmd: &str, args: &[&str]) -> String {
        let o = self.run(cmd, args);
        assert!(o.status.success(), "{cmd} {args:?}: {o:?}");
        String::from_utf8(o.stdout).unwrap().replace('\r', "")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
const VELO: &str = env!("CARGO_BIN_EXE_velo");

#[test]
fn region_graph_and_syntax_tree_compile_without_arc_in_cold_and_warm_builds() {
    for example in ["graph", "ast"] {
        let tmp = Temp::project(example);
        assert_eq!(tmp.ok(VELO, &["run", "main.vl"]), "42\n");
        for warm in [false, true] {
            let stats = tmp.ok(
                VELO,
                &[
                    "build",
                    "main.vl",
                    "-O3",
                    "--timings",
                    "--emit-ir",
                    "--emit-clif",
                    "-o",
                    "demo",
                ],
            );
            if warm {
                for stage in ["typecheck_fn", "lower_ir", "optimize_ir", "codegen_unit"] {
                    assert!(
                        stats
                            .lines()
                            .any(|l| l.starts_with(stage) && l.ends_with("100.0%")),
                        "{stats}"
                    );
                }
            }
            let binary = tmp.0.join(format!("demo{}", std::env::consts::EXE_SUFFIX));
            assert_eq!(tmp.ok(binary.to_str().unwrap(), &[]), "42\n");
            for ext in ["before.ir", "after.ir", "clif"] {
                let text = fs::read_to_string(tmp.0.join(format!("demo.{ext}"))).unwrap();
                for forbidden in [
                    "velo_arc_retain",
                    "velo_arc_release",
                    "velo_unique_destroy",
                    "velo_record_new",
                    " = retain ",
                    " release ",
                ] {
                    assert!(
                        !text.contains(forbidden),
                        "{example} {ext} contained {forbidden}"
                    );
                }
                if ext.ends_with("ir") {
                    assert!(
                        text.contains("velo_region_alloc") && text.contains("velo_region_exit")
                    );
                }
            }
        }
    }
}
#[test]
fn arc_and_noarc_interoperate_and_stale_success_never_hides_a_move_error() {
    let tmp = Temp::project("interop");
    assert_eq!(tmp.ok(VELO, &["run", "main.vl"]), "17\n42\n");
    tmp.ok(VELO, &["check", "main.vl"]);
    let path = tmp.0.join("main.vl");
    let mut source = fs::read_to_string(&path).unwrap();
    source.push_str("    print(data.len())\n");
    fs::write(&path, source).unwrap();
    let o = tmp.run(
        VELO,
        &["--lang", "en", "--color", "never", "check", "main.vl"],
    );
    assert!(!o.status.success());
    let msg = String::from_utf8_lossy(&o.stderr);
    assert!(
        msg.contains("main.vl:")
            && msg.contains("moved value")
            && msg.contains('~')
            && msg.contains("print(data.len())"),
        "{msg}"
    );
}
