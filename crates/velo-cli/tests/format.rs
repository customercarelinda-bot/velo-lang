//! 使用真实 CLI 验证检查模式、项目预检、文件写回和运行结果。
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(base).unwrap();
        let base = base.canonicalize().unwrap();
        let dir = base.join(format!("velo_fmt_{name}_{}", std::process::id()));
        let result = Command::new(env!("CARGO_BIN_EXE_velo"))
            .arg("new")
            .arg(&dir)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        Self(dir)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .args(["--lang", "en", "--color", "never"])
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .canonicalize()
            .unwrap();
        assert_eq!(
            self.0.canonicalize().unwrap().parent(),
            Some(base.as_path())
        );
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn check_is_read_only_and_file_formatting_preserves_execution() {
    let project = Project::new("file");
    let check = project.run(&["fmt", "--check"]);
    assert!(check.status.success(), "{check:?}");

    let source = "fn main( ):\n    let n= 6*7\n    print(f\"answer = {n}\")# output";
    let file = project.0.join("src/main.vl");
    fs::write(&file, source).unwrap();
    let before = project.run(&["run", "src/main.vl"]);
    assert!(before.status.success(), "{before:?}");

    let check = project.run(&["fmt", "src/main.vl", "--check"]);
    assert!(!check.status.success(), "{check:?}");
    assert!(String::from_utf8_lossy(&check.stdout).contains("main.vl"));
    assert_eq!(fs::read_to_string(&file).unwrap(), source);

    let write = project.run(&["fmt", "src/main.vl"]);
    assert!(write.status.success(), "{write:?}");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "fn main():\n    let n = 6 * 7\n    print(f\"answer = {n}\")  # output\n"
    );
    let check = project.run(&["fmt", "--check"]);
    assert!(check.status.success(), "{check:?}");
    let after = project.run(&["run", "src/main.vl"]);
    assert!(after.status.success(), "{after:?}");
    assert_eq!(after.stdout, before.stdout);
    assert!(String::from_utf8_lossy(&after.stdout).contains("answer = 42"));
}

#[test]
fn a_parse_error_cancels_the_entire_project_rewrite() {
    let project = Project::new("project");
    let main = project.0.join("src/main.vl");
    let test = project.0.join("tests/smoke.vl");
    let source = "fn  main( ):\n  print(42)";
    let invalid = "@test\nfn smoke():\n    let x =\n";
    fs::write(&main, source).unwrap();
    fs::write(&test, invalid).unwrap();
    let result = project.run(&["fmt", "."]);
    assert!(!result.status.success(), "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("smoke.vl:3:") && error.contains('~'),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&main).unwrap(), source);
    assert_eq!(fs::read_to_string(&test).unwrap(), invalid);

    fs::write(&test, "@test\nfn smoke():\n  return").unwrap();
    let result = project.run(&["fmt", "."]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        "fn main():\n    print(42)\n"
    );
    assert_eq!(
        fs::read_to_string(&test).unwrap(),
        "@test\nfn smoke():\n    return\n"
    );
}

#[test]
fn format_stdin_is_an_isolated_utf8_filter_for_language_servers() {
    use std::{io::Write, process::Stdio};
    let project = Project::new("buffer");
    let path = project.0.join("src/main.vl");
    let before = fs::read(&path).unwrap();
    let invoke = |text: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&project.0)
            .args(["fmt", "--stdin", "--lang", "en", "--color", "never"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let formatted = invoke("fn main( ):\n  print( \"💡\" )");
    assert!(formatted.status.success(), "{formatted:?}");
    assert_eq!(
        formatted.stdout,
        "fn main():\n    print(\"💡\")\n".as_bytes()
    );
    assert!(formatted.stderr.is_empty());
    let error = invoke("fn main():\n    let x =\n");
    assert!(!error.status.success() && error.stdout.is_empty());
    assert!(
        String::from_utf8(error.stderr)
            .unwrap()
            .contains("<stdin>:2:")
    );
    assert!(
        !project
            .run(&["fmt", "--stdin", "src/main.vl"])
            .status
            .success()
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}
