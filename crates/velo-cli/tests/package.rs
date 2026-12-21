//! 使用真实的文件树和命令行进程检查包解析及跨文件诊断。

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn invoke(args: &[&str], files: &[(&str, &str)]) -> Output {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(base).unwrap();
    let base = base.canonicalize().unwrap();
    let folder = base.join(format!(
        "velo-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&folder).unwrap();
    for (name, text) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_velo"))
        .current_dir(&folder)
        .args(["--lang", "en", "--color", "never"])
        .args(args)
        .arg("main.vl")
        .output()
        .unwrap();
    assert_eq!(
        folder.canonicalize().unwrap().parent(),
        Some(base.as_path())
    );
    fs::remove_dir_all(folder).unwrap();
    output
}

fn rejection(files: &[(&str, &str)]) -> String {
    let output = invoke(&["check"], files);
    assert!(!output.status.success(), "{output:?}");
    let report = String::from_utf8(output.stderr).unwrap();
    assert!(
        report.contains('~') && report.contains("Help: "),
        "{report}"
    );
    report
}

#[test]
fn resolves_public_function_through_nested_module_and_alias() {
    let output = invoke(
        &["check", "--sema"],
        &[
            (
                "main.vl",
                "mod a\nfrom a.util import double as twice\nfn main():\n    print(twice(21))",
            ),
            ("a.vl", "pub mod util"),
            (
                "a/util.vl",
                "pub fn double(n: Int) -> Int:\n    return n + n",
            ),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("a.util.double")
    );
}

#[test]
fn private_names_are_rejected_even_if_never_used() {
    let msg = rejection(&[
        ("main.vl", "mod a\nfrom a import hidden"),
        ("a.vl", "fn hidden():\n    return"),
    ]);
    assert!(
        msg.contains("main.vl:2:15") && msg.contains("private"),
        "{msg}"
    );
}

#[test]
fn direct_module_call_identifies_the_private_function() {
    let msg = rejection(&[
        ("main.vl", "mod a\nfn main():\n    a.hidden()"),
        ("a.vl", "fn hidden():\n    return"),
    ]);
    assert!(
        msg.contains("main.vl:3:") && msg.contains("hidden") && msg.contains("private"),
        "{msg}"
    );
}

#[test]
fn resolves_constant_dependencies_through_super_and_import_aliases() {
    let output = invoke(
        &["check"],
        &[
            (
                "main.vl",
                "mod math\nfrom math import TOTAL as VALUE\npub const BASE: Int = 6\nconst ANSWER: Int = VALUE",
            ),
            (
                "math.vl",
                "from super import BASE as N\npub const TOTAL: Int = N * 7",
            ),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn public_type_does_not_expose_private_fields_or_methods() {
    for access in ["read().secret", "read().hidden()"] {
        let msg = rejection(&[
            (
                "main.vl",
                &format!(
                    "mod vault\nfrom vault import read\nfn reveal() -> Int:\n    return {access}"
                ),
            ),
            (
                "vault.vl",
                "pub struct Token:\n    secret: Int\npub fn read() -> Token:\n    return Token(7)\nimpl Token:\n    fn hidden(ref self) -> Int:\n        return self.secret",
            ),
        ]);
        assert!(
            msg.contains("main.vl:4:") && msg.to_lowercase().contains("private"),
            "{msg}"
        );
    }
}

#[test]
fn private_type_in_public_result_is_reported_at_its_signature() {
    let msg = rejection(&[
        ("main.vl", "mod a"),
        (
            "a.vl",
            "struct Hidden:\n    x: Int\npub fn leak() -> Hidden:\n    return Hidden(1)",
        ),
    ]);
    assert!(
        msg.contains("a.vl:3:") && msg.contains("private type"),
        "{msg}"
    );
}

#[test]
fn public_signature_cannot_leak_type_through_private_module() {
    let root = "mod a\nfrom a import Token as T\npub fn leak() -> T:\n    return T(1)";
    let module = "pub struct Token:\n    pub code: Int";
    let msg = rejection(&[("main.vl", root), ("a.vl", module)]);
    assert!(
        msg.contains("main.vl:3:") && msg.contains("private"),
        "{msg}"
    );
    let output = invoke(
        &["check"],
        &[("main.vl", &format!("pub {root}")), ("a.vl", module)],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn semantic_error_in_grandchild_maps_back_to_its_own_source() {
    let msg = rejection(&[
        ("main.vl", "### 中文注释\r\nmod empty\r\nmod a"),
        ("empty.vl", ""),
        ("a.vl", "mod child"),
        ("a/child.vl", "fn invalid() -> Int:\r\n    return false"),
    ]);
    assert!(
        msg.contains("child.vl:2:") && msg.contains("return false"),
        "{msg}"
    );
}

#[test]
fn missing_modules_and_reloading_the_root_point_to_mod_declaration() {
    for file in ["missing", "main"] {
        let msg = rejection(&[("main.vl", &format!("mod {file}"))]);
        assert!(msg.contains("main.vl:1:5"), "{msg}");
    }
}

#[test]
fn syntax_errors_cannot_cross_module_boundaries() {
    let msg = rejection(&[
        ("main.vl", "mod child"),
        ("child.vl", "fn broken():\n    let x ="),
    ]);
    assert!(msg.contains("child.vl:2:12"), "{msg}");
}

#[test]
fn run_checks_submodules_before_producing_any_output() {
    let output = invoke(
        &["run"],
        &[
            (
                "main.vl",
                "mod a\nfn main():\n    print(\"must not print\")",
            ),
            ("a.vl", "fn invalid():\n    break"),
        ],
    );
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("a.vl:2:")
    );
}

#[test]
fn runtime_trace_includes_the_lambda_definition() {
    let output = invoke(
        &["run"],
        &[(
            "main.vl",
            "fn main():\n    let quotient = lambda (n: Int) => 7 / n\n    print(quotient(0))",
        )],
    );
    assert!(!output.status.success());
    let trace = String::from_utf8(output.stderr).unwrap();
    for part in ["main::<lambda>", "main.vl:2:20", "main.vl:1:1"] {
        assert!(trace.contains(part), "missing {part}: {trace}");
    }
}

#[test]
fn run_uses_evaluated_constants_from_semantic_analysis() {
    let output = invoke(
        &["run"],
        &[("main.vl", include_str!("../../../examples/constants.vl"))],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"Velo\n42\ntrue\n");
}
