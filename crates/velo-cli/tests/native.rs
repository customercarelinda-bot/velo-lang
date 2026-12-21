//! CLI 原生执行和产物发布。所有测试编译的目标都位于 Cargo 的临时输出目录。
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const OBJECT: &str = if cfg!(target_env = "msvc") {
    "obj"
} else {
    "o"
};

fn velo(command: &str) -> Command {
    let mut child = Command::new(env!("CARGO_BIN_EXE_velo"));
    child
        .arg(command)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/stage6/fibonacci.vl"));
    child
}

fn target(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(root).unwrap();
    root.join(format!(
        "velo {name} {}{}",
        std::process::id(),
        std::env::consts::EXE_SUFFIX
    ))
}

#[test]
fn jit_runs_without_a_linker_or_archive() {
    let result = velo("run")
        .arg("-O0")
        .env("RUSTC", "no-such-velo-linker")
        .env("VELO_RT_LIB", "no-such-velo-archive")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"0\n1\n6765\n");
}

#[test]
fn check_displays_ssa_without_executing() {
    let output = velo("check").args(["--ir", "-O2"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    for part in ["BasicBlock", "params:", "Branch", "fib", "Return"] {
        assert!(text.contains(part), "missing {part}: {text}");
    }
    assert!(!text.contains("\n6765\n"));
}

#[test]
fn rejects_unsupported_optimization_level() {
    let output = velo("build")
        .args(["-O4", "-o"])
        .arg(target("bad"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().contains("-O3"));
}

#[test]
fn builds_an_executable_and_retains_the_native_object() {
    let dest = target("正常构建");
    let output = velo("build")
        .args(["-O3", "-o"])
        .arg(&dest)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let object = dest.with_extension(OBJECT);
    assert!(object.metadata().unwrap().len() > 0);
    assert!(!dest.with_extension("s").exists());
    let run = Command::new(&dest).output().unwrap();
    fs::remove_file(dest).unwrap();
    fs::remove_file(object).unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"0\n1\n6765\n");
}

#[test]
fn assembly_listing_comes_from_the_native_build() {
    let dest = target("asm listing");
    let output = velo("build")
        .args(["--emit-asm", "-O3", "-o"])
        .arg(&dest)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let asm = dest.with_extension("s");
    let text = fs::read_to_string(&asm).unwrap();
    for part in [
        "# Velo function fib",
        "# Velo function main",
        "velo_fn_",
        "velo_main:",
    ] {
        assert!(text.contains(part), "missing {part}: {text}");
    }
    if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        assert!(
            text.contains("ret"),
            "expected a native return instruction: {text}"
        );
    }
    let run = Command::new(&dest).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"0\n1\n6765\n");
    for artifact in [asm, dest.with_extension(OBJECT), dest] {
        fs::remove_file(artifact).unwrap();
    }
}

#[test]
fn assembly_cannot_overwrite_the_executable() {
    let dest = target("bad assembly output").with_extension("s");
    let output = velo("build")
        .args(["--emit-asm", "-o"])
        .arg(&dest)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("invalid executable name")
    );
    assert!(!dest.exists());
}

#[test]
fn failed_link_preserves_existing_binary_and_object() {
    let dest = target("link failure");
    let object = dest.with_extension(OBJECT);
    let asm = dest.with_extension("s");
    fs::write(&dest, b"previous executable").unwrap();
    fs::write(&object, b"previous object").unwrap();
    fs::write(&asm, b"previous assembly").unwrap();
    let output = velo("build")
        .args(["-O0", "--emit-asm", "--output"])
        .arg(&dest)
        .env("RUSTC", "no-such-velo-linker")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().contains("rustc"));
    assert_eq!(fs::read(&dest).unwrap(), b"previous executable");
    assert_eq!(fs::read(&object).unwrap(), b"previous object");
    assert_eq!(fs::read(&asm).unwrap(), b"previous assembly");
    fs::remove_file(asm).unwrap();
    fs::remove_file(dest).unwrap();
    fs::remove_file(object).unwrap();
}

#[test]
fn jit_and_aot_preserve_module_locations_in_runtime_errors() {
    let folder = target("跨模块").with_extension("pkg");
    fs::create_dir(&folder).unwrap();
    let root = folder.join("main.vl");
    let math = folder.join("math.vl");
    fs::write(&root, "mod math\nfn main():\n    print(math.divide(0))").unwrap();
    fs::write(
        &math,
        "### 整数除法\r\npub fn divide(n: Int) -> Int:\r\n    return 7 / n",
    )
    .unwrap();
    let invoke = |cmd| {
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&folder)
            .args([cmd, "main.vl", "-O0"])
            .output()
            .unwrap()
    };
    let jit = invoke("run");
    let build = invoke("build");
    assert!(build.status.success(), "{build:?}");
    let exe = root.with_extension(std::env::consts::EXE_EXTENSION);
    let aot = Command::new(&exe).output().unwrap();
    #[cfg(target_env = "msvc")]
    fs::remove_file(root.with_extension("pdb")).expect("native -O0 builds include a PDB");
    for path in [root.with_extension(OBJECT), exe, root, math] {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir_all(folder.join("target/velo-cache")).unwrap();
    fs::remove_dir(folder.join("target")).unwrap();
    fs::remove_dir(folder).unwrap();
    for result in [jit, aot] {
        assert!(!result.status.success(), "{result:?}");
        assert!(result.stdout.is_empty());
        let trace = String::from_utf8(result.stderr).unwrap();
        for part in ["division by zero", "math.vl:2:5", "main.vl:2:1"] {
            assert!(trace.contains(part), "missing {part}: {trace}");
        }
    }
}

#[test]
fn o1_selects_the_same_cfg_in_jit_and_native_builds() {
    let dest = target("opt-one");
    let src = dest.with_extension("vl");
    fs::write(
        &src,
        r#"@cfg(opt = "O1")
fn selected() -> Int:
    return 1

@cfg(not(opt = "O1"))
fn selected() -> Int:
    return 0

fn main():
    print(selected())
"#,
    )
    .unwrap();
    for (flag, expected) in [
        ("-O0", "0\n"),
        ("-O1", "1\n"),
        ("-O2", "0\n"),
        ("-O3", "0\n"),
    ] {
        let jit = Command::new(env!("CARGO_BIN_EXE_velo"))
            .args(["run", flag])
            .arg(&src)
            .output()
            .unwrap();
        assert!(jit.status.success(), "{jit:?}");
        assert_eq!(jit.stdout, expected.as_bytes());
    }
    let build = Command::new(env!("CARGO_BIN_EXE_velo"))
        .args(["build", "-O1", "-o"])
        .arg(&dest)
        .arg(&src)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let aot = Command::new(&dest).output().unwrap();
    assert!(aot.status.success(), "{aot:?}");
    assert_eq!(aot.stdout, b"1\n");
    for file in [src, dest.with_extension(OBJECT), dest] {
        fs::remove_file(file).unwrap();
    }
}

#[test]
fn dynamic_bounds_checks_are_opt_out_even_at_o3() {
    let src = target("bounds").with_extension("vl");
    fs::write(&src, "@inline(never)\nfn lookup(i: Int) -> Int:\n    let a: Array[Int, 2] = [8, 9]\n    return a[i]\n\nfn main():\n    print(lookup(-1))\n").unwrap();
    let cli = env!("CARGO_BIN_EXE_velo");
    for level in ["-O0", "-O1", "-O2", "-O3"] {
        // Inspect unchecked code without running a deliberately invalid access.
        for checked in [true, false] {
            let mut cmd = Command::new(cli);
            cmd.args(["check", "--ir", level]).arg(&src);
            if !checked {
                cmd.arg("--unchecked-bounds");
            }
            let output = cmd.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            let ir = String::from_utf8(output.stdout).unwrap();
            assert_eq!(ir.contains("velo_panic"), checked, "{level}: {ir}");
        }
    }
    let run = Command::new(cli)
        .args(["run", "-O3"])
        .arg(&src)
        .output()
        .unwrap();
    fs::remove_file(src).unwrap();
    assert!(!run.status.success(), "{run:?}");
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("vector index out of bounds"),
        "{run:?}"
    );
}

#[test]
fn target_cpu_and_loop_options_reach_both_backends() {
    let cli = env!("CARGO_BIN_EXE_velo");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/stage15/loops.vl");
    let run = |args: &[&str]| Command::new(cli).args(args).arg(&src).output().unwrap();
    let bad = run(&["check", "-C", "target-cpu=unknown"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("target-cpu=native"));
    for (opt, vector) in [("target-cpu=native", true), ("no-vectorize", false)] {
        let ir = run(&["check", "--ir", "-O3", "-C", opt]);
        assert!(ir.status.success(), "{ir:?}");
        let s = String::from_utf8(ir.stdout).unwrap();
        assert_eq!(s.contains("op: Simd("), vector);
    }
    let jit = run(&["run", "-O3", "-C", "target-cpu=generic"]);
    assert!(jit.status.success(), "{jit:?}");
    assert_eq!(jit.stdout, b"9\n253\n16\n1000000000000000050\n");
    let exe = target("loops native");
    let build = Command::new(cli)
        .args([
            "build",
            "-O3",
            "-C",
            "target-cpu=native",
            "--emit-asm",
            "-o",
        ])
        .arg(&exe)
        .arg(&src)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let aot = Command::new(&exe).output().unwrap();
    assert!(aot.status.success(), "{aot:?}");
    assert_eq!(aot.stdout, jit.stdout);
    let asm = fs::read_to_string(exe.with_extension("s")).unwrap();
    assert!(asm.lines().next().unwrap().contains("Native"));
    for file in [exe.with_extension("s"), exe.with_extension(OBJECT), exe] {
        fs::remove_file(file).unwrap();
    }
}

#[test]
fn excessive_trip_count_keeps_the_first_scalar_trap() {
    let src = target("simd-guard").with_extension("vl");
    fs::write(
        &src,
        r#"@inline(never)
fn update(mut dst: Vec[f64], a: Vec[f64], n: Int):
    for i in 0..n:
        dst[i] = a[i] * a[i]
fn main():
    let a = [1.0] * 2
    var dst = [0.0] * 2
    update(dst, a, 9223372036854775807)
"#,
    )
    .unwrap();
    for opt in ["-O0", "-O3"] {
        let result = Command::new(env!("CARGO_BIN_EXE_velo"))
            .args(["run", opt])
            .arg(&src)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("vector index out of bounds"),
            "{result:?}"
        );
    }
    fs::remove_file(src).unwrap();
}
