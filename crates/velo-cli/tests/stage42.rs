//! Exercise the same .vl sources through the CLI as users, not just AST snapshots.
use std::{path::Path, process::Command};

fn cli() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_velo"));
    c.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/phase42"));
    c
}
fn output(c: &mut Command) -> String {
    let r = c.output().unwrap();
    assert!(r.status.success(), "{r:?}");
    String::from_utf8(r.stdout).unwrap().replace("\r\n", "\n")
}

#[test]
fn real_script_prelude_and_short_circuit_operators() {
    assert_eq!(output(cli().args(["run", "prelude.vl"])), "10\n");
    assert_eq!(output(cli().args(["run", "syntax.vl"])), "syntax ok\n");
}

#[test]
fn derives_roundtrip_through_jit_and_aot() {
    let expected = "Enemy(name=星港, hp=70, alive=true, speed=3.5)\nderive ok\n";
    assert_eq!(output(cli().args(["run", "derive.vl"])), expected);
    let dst = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("derive-{}", std::process::id()));
    std::fs::create_dir_all(&dst).unwrap();
    let binary = dst.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    output(cli().args(["build", "derive.vl", "-O3", "-o"]).arg(&binary));
    assert_eq!(output(Command::new(&binary).current_dir(&dst)), expected);
    std::fs::remove_file(binary.with_extension(if cfg!(target_env = "msvc") {
        "obj"
    } else {
        "o"
    }))
    .unwrap();
    std::fs::remove_file(binary).unwrap();
    std::fs::remove_dir(dst).unwrap();
}

#[test]
fn invalid_derives_are_actionable() {
    for attrs in ["@derive(Debug, Debug)", "@derive(Unknown)", "@derive()"] {
        let source = format!("{attrs}\nstruct Hero:\n    hp: Int\n");
        assert!(velo_parser::parse(&source).is_err());
    }
    assert!(velo_parser::parse("@derive(Clone)\nfn make():\n    return\n").is_err());
}
