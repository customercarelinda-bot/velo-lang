use std::{path::Path, process::Command};

fn velo(command: &str, file: &str, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_velo"))
        .arg(command)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(file))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn displays_inferred_types_and_concrete_instances_without_running() {
    let output = velo("check", "../../examples/semantics.vl", &["--sema"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    for fragment in [
        "arr: Vec[Int]",
        "scores: Map[String, Float]",
        "identity[Int]: fn(Int) -> Int",
        "identity[String]: fn(String) -> String",
        "[Stack]",
        "[Escapes]",
    ] {
        assert!(text.contains(fragment), "{text}");
    }
}

#[test]
fn run_never_executes_code_before_a_syntax_error() {
    let output = velo("run", "tests/fixtures/errors.vl", &["--color", "never"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let err = String::from_utf8(output.stderr).unwrap();
    assert_eq!(err.matches("建议：").count(), 3, "{err}");
    assert!(err.contains("errors.vl:3:12") && err.contains("errors.vl:5:"));
    assert!(!err.contains('\x1b'));
}

#[test]
fn check_displays_all_errors_in_english_with_color() {
    let output = velo(
        "check",
        "tests/fixtures/errors.vl",
        &["--lang", "en", "--color", "always"],
    );
    assert!(!output.status.success());
    let err = String::from_utf8(output.stderr).unwrap();
    assert_eq!(err.matches("Help:").count(), 3, "{err}");
    assert!(
        err.contains("Invalid numeric literal") && err.contains("\x1b[") && err.contains("~~~")
    );
}

#[test]
fn check_and_dump_ast_without_executing_the_program() {
    let path = "../../examples/frontend.vl";
    let check = velo("check", path, &[]);
    assert!(check.status.success(), "{check:?}");
    assert!(check.stdout.is_empty() && check.stderr.is_empty());
    let dump = velo("check", path, &["--ast"]);
    assert!(dump.status.success());
    let text = String::from_utf8(dump.stdout).unwrap();
    for kind in [
        "Module",
        "Impl",
        "Interpolated",
        "Lambda",
        "Pipe",
        "MatchArm",
    ] {
        assert!(text.contains(kind));
    }
}

#[test]
fn raw_and_multiline_example_runs() {
    let output = velo("run", "../../examples/strings.vl", &[]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        text,
        "Velo → UTF-8\nsrc\\main.vl\nfirst line\nsecond line\n"
    );
}

#[test]
fn runs_the_checked_in_example() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hello.vl");
    let output = Command::new(env!("CARGO_BIN_EXE_velo"))
        .arg("run")
        .arg(example)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"Hello, Velo!\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn resolves_calls_before_executing_any_output() {
    let source = "fn main():\r\n    print(\"你好\")\r\n    prnt(\"x\")";
    let error = velo_parser::parse(source)
        .and_then(velo_sema::check)
        .unwrap_err();
    assert_eq!(&source[error.span.clone()], "prnt");
    let message = error.render("bad.vl", source);
    assert!(message.contains("bad.vl:3:5"));
    assert!(message.contains("prnt(\"x\")"));
    assert!(message.contains("~~~~"));
    assert!(message.contains("建议：") && message.contains("print"));
}

#[test]
fn preserves_utf8_and_call_order() {
    let source = "# 示例\r\nfn main():\r\n    print(\"你好\")\r\n\r\n    print(\"#2\")";
    let calls = velo_parser::parse(source)
        .and_then(velo_sema::check)
        .unwrap();
    let bytes: Vec<_> = velo_ir::lower(calls)
        .flat_map(|velo_ir::Instruction::Write(bytes)| bytes)
        .collect();
    assert_eq!(bytes, "你好\n#2\n".as_bytes());
}
