//! 标准库验收从用户入口出发。工作目录不含 stdlib，验证嵌入式模块加载。
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};
use velo_ast::ItemKind;

fn temporary() -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("standard library {}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}
fn cli(sub: &str, file: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_velo"));
    c.current_dir(temporary()).arg(sub).arg(file);
    c
}
fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/stdlib_tests")
        .join(format!("{name}.vl"))
}
fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

#[test]
fn every_external_declaration_matches_a_single_registered_abi() {
    let mut registered = BTreeSet::new();
    for (name, _) in velo_rt::runtime_symbols()
        .filter(|(name, _)| name.starts_with("velo_std_") || name.starts_with("velo_game_"))
    {
        assert!(registered.insert(name), "duplicate export {name}");
    }
    let mut declared = BTreeMap::new();
    for (module, source) in velo_sema::stdlib::SOURCES {
        let ast =
            velo_parser::parse(source).unwrap_or_else(|e| panic!("{}", e.render(module, source)));
        for item in ast.items {
            if let ItemKind::Function(f) = item.kind {
                if let Some(name) = f.external {
                    assert!(registered.contains(name.as_str()), "{module}: {name}");
                    let arity = f.signature.params.len() + f.signature.generics.len();
                    assert_eq!(
                        velo_rt::standard_arity(&name),
                        Some(arity),
                        "{module}: {name}"
                    );
                    declared.insert(name, arity);
                }
            }
        }
    }
    for name in registered {
        assert!(
            declared.contains_key(name) || name == "velo_std_drain_tasks",
            "orphan ABI {name}"
        );
    }
}

#[test]
fn all_bundled_modules_execute_in_jit_and_as_standalone_programs() {
    for (module, _) in velo_sema::stdlib::SOURCES {
        let name = module.strip_prefix("std.").unwrap();
        let file = example(name);
        assert!(file.exists(), "missing example for {module}");
        let expected = format!("{module} ok\n");
        let jit = success(
            cli("run", &file)
                .env("VELOPLAY_AUDIO", "silent")
                .arg("-O0")
                .output()
                .unwrap(),
        );
        assert_eq!(jit, expected, "JIT: {module}");
        let exe = temporary().join(format!("stdlib-{name}{}", std::env::consts::EXE_SUFFIX));
        success(
            cli("build", &file)
                .args(["-O2", "-o"])
                .arg(&exe)
                .output()
                .unwrap(),
        );
        fs::remove_file(exe.with_extension(if cfg!(target_env = "msvc") {
            "obj"
        } else {
            "o"
        }))
        .unwrap();
        let result = Command::new(&exe)
            .env("VELOPLAY_AUDIO", "silent")
            .current_dir(temporary())
            .output()
            .unwrap();
        fs::remove_file(exe).unwrap();
        assert_eq!(success(result), expected, "AOT: {module}");
    }
}

#[test]
fn discovery_isolates_failures_and_continues_without_main() {
    let f = temporary().join("tests.vl");
    fs::write(&f,"from std.test import assert_eq\n@test\nfn a_fail():\n    assert_eq(1, 2)\n@test\nfn b_pass():\n    assert_eq(40+2, 42)\n").unwrap();
    let result = cli("test", &f).output().unwrap();
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("a_fail") && stderr.contains("1 passed, 1 failed"),
        "{stderr}"
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("test b_pass ... ok"));
    let out = success(cli("test", &example("test")).output().unwrap());
    assert!(out.contains("2 passed"), "{out}");
}

#[test]
fn scanner_reads_real_stdin_and_cli_receives_only_program_args() {
    let f = temporary().join("input.vl");
    fs::write(&f,"from std.io import FastScanner, println\nfrom std.cli import parse_args\nfn main():\n    let s = FastScanner.stdin()\n    let name = parse_args().value_or(\"name\", \"missing\")\n    let x = s.next_int() + s.next_int()\n    let unit = s.next_string()\n    println(f\"{name} {x}{unit}\")\n").unwrap();
    let mut cmd = cli("run", &f);
    cmd.arg("--");
    for mode in ["jit", "aot"] {
        if mode == "aot" {
            let exe = temporary().join(format!("input{}", std::env::consts::EXE_SUFFIX));
            success(cli("build", &f).arg("-o").arg(&exe).output().unwrap());
            cmd = Command::new(exe);
        }
        let mut process = cmd
            .args(["--name", "sum in kg"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        process
            .stdin
            .take()
            .unwrap()
            .write_all(b"51 -9 kg\n")
            .unwrap();
        assert_eq!(
            success(process.wait_with_output().unwrap()),
            "sum in kg 42kg\n"
        );
    }
}

#[test]
fn import_aliases_and_qualified_names_compose() {
    let f = temporary().join("aliases.vl");
    fs::write(&f,"import std as lib\nimport std.str\nfrom std import collections as c\nfn main():\n    let label: str = \"  label  \"\n    let q = c.Deque[Int].new()\n    q.push_back(lib.math.gcd(84, 42))\n    print(label.trim())\n    print(q.to_vec()[0])\n    print(std . math . pow_mod(3, 2, 7))\n").unwrap();
    assert_eq!(success(cli("run", &f).output().unwrap()), "label\n42\n2\n");
}
