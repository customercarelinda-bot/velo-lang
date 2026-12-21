//! Test the actual script files through the CLI and an independently linked binary.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

const VELO: &str = env!("CARGO_BIN_EXE_velo");

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(base).unwrap();
        let dir = base
            .canonicalize()
            .unwrap()
            .join(format!("stage27 {} {name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn cli(&self, args: &[&str]) -> Command {
        let mut command = Command::new(VELO);
        command.current_dir(&self.0).args(args);
        command
    }
    fn source(&self, name: &str) {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/stage27")
            .join(format!("{name}.vl"));
        fs::copy(file, self.0.join("main.vl")).unwrap();
    }
    fn native(&self) -> Command {
        let result = self
            .cli(&["build", "main.vl", "-O3", "-o", "result"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let bin = self
            .0
            .join(format!("result{}", std::env::consts::EXE_SUFFIX));
        let mut command = Command::new(bin);
        command.current_dir(&self.0);
        command
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn execute(mut command: Command, input: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn both(name: &str, input: &str, expected: &str) {
    let temp = Scratch::new(name);
    temp.source(name);
    for mode in ["jit", "aot"] {
        let command = if mode == "jit" {
            temp.cli(&["run", "main.vl"])
        } else {
            temp.native()
        };
        let out = execute(command, input);
        assert!(out.status.success(), "{name} {mode}: {out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n"),
            expected,
            "{name} {mode}"
        );
    }
}

#[test]
fn two_line_addition() {
    both("add", "17 25\n", "42\n");
}
#[test]
fn runtime_batch_reads_only_the_requested_tokens() {
    both("batch", "2 12 30\n3 4 5 6 tail\n", "42\n15 tail\n");
}
#[test]
fn lines_tokens_prompts_and_batched_reads() {
    both(
        "io",
        "Ada Lovelace\r\nHello world\r\n41 1.25\n  10\t -2 34\n36 2.75 kg 1 2 3\ndone\n",
        "Name? Ada Lovelace\nHello world\n42\n2.5\n42\n42 kg\n2.75\ndone\n",
    );
}
#[test]
fn pipeline_closures_and_copies() {
    both(
        "pipeline",
        "",
        "[1, 4, 8]\n20\n[4, -3, 8, 0, 1]\n[1, 0, 8, -3, 4]\n",
    );
}
#[test]
fn numbers_and_mutation() {
    both(
        "numbers",
        "",
        "4 16 -1 9\n-3 25 17\n1024 8 6 24\n5.75 1.5 6\nalpha b\n-1 9\n9 2\n[]\n0 0\n\n",
    );
}
#[test]
fn pairs_ranges_and_unpacking() {
    both(
        "iteration",
        "",
        "0 10\n1 12\n2 14\n1 a\n2 b\n10 0\n1\nhello velo\n",
    );
}
#[test]
fn explicit_entry_and_shadowing() {
    both(
        "compat",
        "",
        "42\n14 local\n2 5\n[3, 6, 7]\n[(0, 7), (1, 9)] [(2, 8), (4, 6)]\n",
    );
}
#[test]
fn real_range_and_graph_queries() {
    both("algo", "", "29\n14\ntrue\n");
}
#[test]
fn files_strings_containers_and_cleanup() {
    both("basics", "", "24\n");
}
#[test]
fn lazy_tasks() {
    both("async", "", "created\nsum = 42\n");
}
#[test]
fn generator_does_not_run_ahead_and_cleans_up() {
    both(
        "generator",
        "",
        "created\nearly0\ncleanup early\nall0\nall1\nall2\ncleanup all\ndone\n",
    );
}
#[test]
fn exact_unpacking_arity_is_checked_before_use() {
    let temp = Scratch::new("arity");
    temp.source("add");
    let binary = temp.native();
    for (input, reason) in [
        ("1\n", "unpacking length mismatch"),
        ("1 2 3\n", "unpacking length mismatch"),
        ("\n", "unpacking length mismatch"),
        ("", "unexpected end of input"),
        ("1 two\n", "invalid integer at position 2"),
        ("1 9223372036854775808\n", "invalid integer at position 2"),
    ] {
        for cmd in [
            temp.cli(&["run", "main.vl"]),
            Command::new(binary.get_program()),
        ] {
            let output = execute(cmd, input);
            assert!(!output.status.success());
            assert!(output.stdout.is_empty(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(reason),
                "{output:?}"
            );
        }
    }
}
#[test]
fn nonpositive_runtime_batch_is_rejected_before_reading() {
    let temp = Scratch::new("nonpositive");
    temp.source("batch");
    let binary = temp.native();
    for input in ["0\n", "-2\n"] {
        for cmd in [
            temp.cli(&["run", "main.vl"]),
            Command::new(binary.get_program()),
        ] {
            let output = execute(cmd, input);
            assert!(!output.status.success() && output.stdout.is_empty());
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("positive count"),
                "{output:?}"
            );
        }
    }
}
#[test]
fn invalid_prelude_calls_do_not_reach_codegen() {
    let temp = Scratch::new("negative");
    for src in [
        "len(5)",
        "min()",
        "sum([true])",
        "abs([1])",
        "max(1, false)",
        "range(1, 2, 3, 4)",
        "swap(1, 2)",
        "scan.i64(0)",
        "filter([1], x => x + 1)",
        "println(0)\nfn main():\n    return",
    ] {
        fs::write(temp.0.join("main.vl"), format!("{src}\n")).unwrap();
        let result = temp.cli(&["check", "main.vl"]).output().unwrap();
        assert!(!result.status.success(), "accepted {src}");
        assert!(
            !String::from_utf8_lossy(&result.stderr).contains("panicked"),
            "{src}: {result:?}"
        );
    }
}
