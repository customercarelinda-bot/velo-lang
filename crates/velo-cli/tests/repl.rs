use std::io::Write;
use std::process::{Command, Stdio};

fn session(source: &str) -> (String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_velo"))
        .args(["repl", "--color", "never", "--lang", "en"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    (
        String::from_utf8(result.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        String::from_utf8(result.stderr).unwrap(),
    )
}

fn expect(source: &str, stdout: &str) {
    let (out, err) = session(source);
    assert!(err.is_empty(), "{err}");
    assert_eq!(out, stdout);
}

#[test]
fn state_and_initializer_effects_are_not_replayed() {
    expect(
        r#"fn initial() -> Int:
    print("once")
    return 1

var n = initial()
n = n + 1
n
let nums = [10, 20]
nums.push(n)
nums[2]
n + nums[0]
:quit
print("not reached")
"#,
        "once\n2\n2\n12\n",
    );
}

#[test]
fn parallel_and_implicit_bindings_persist_once_in_source_order() {
    expect(
        "var a, b = 1, 2\na, b = b, a\nx = a + b\na, c = x, 4\n_, y = c, 5\na\nb\nx\nc\ny\n",
        "3\n1\n3\n4\n5\n",
    );
}

#[test]
fn pipeline_predicates_can_capture_a_previous_binding() {
    expect(
        "limit = 1\nitems = [3, 1, 2]\nitems |> filter(x => x > limit) |> sorted\nitems\n",
        "[2, 3]\n[3, 1, 2]\n",
    );
}

#[test]
fn inferred_container_and_comprehension_locals_do_not_extra_bind() {
    expect(
        "xs = Vec.new()\nxs.push(12)\nys = [x + 1 for x in xs]\nys[0]\nxs.len()\n",
        "13\n1\n",
    );
}

#[test]
fn named_functions_imports_multiline_groups_and_dedents() {
    expect(
        r#"from std.math import gcd
fn factor(a: Int, b: Int) -> Int:
    return gcd(a, b)
var n = factor(
    24,
    18
)
if n == 6: # ignored )
    while n < 10:
        n = n + 1
else:
    n = 0

f"value: {n}"
"#,
        "value: 10\n",
    );
}

#[test]
fn retained_closure_captures_and_deferred_writes_survive_jit_calls() {
    expect(
        r#"var s = "abc"
let captured = lambda () => s
s = "new"
captured()
defer:
    s = s + "!"

s
captured()
:reset
let s = 42
s
"#,
        "abc\nnew!\nabc\n42\n",
    );
}

#[test]
fn errors_point_to_the_current_input_and_leave_bindings_usable() {
    let (out, err) = session("let x = 9\nx = 2\nlet broken =\nx + 1\n:exit\n");
    assert_eq!(out, "10\n");
    assert!(
        err.contains("<repl>:1:1") && err.contains("let broken =") && err.contains('~'),
        "{err}"
    );
    assert!(err.matches("Help:").count() >= 2, "{err}");
}

#[test]
fn triple_quoted_text_retains_original_indentation_and_eof_commits_block() {
    expect(
        "let txt = \"\"\"first (\n  second\n\nlast\"\"\"\nif true:\n    print(txt)",
        "first (\n  second\n\nlast\n",
    );
}

#[test]
fn cancels_unfinished_group_without_consuming_next_input() {
    expect("let x = (\n:cancel\n(1 +\n  2) * 3\n", "9\n");
}

#[test]
fn empty_container_infers_from_next_line_without_replaying_the_push() {
    expect(
        "let xs = Vec.new()\nxs.push(42)\nxs[0]\nxs.len()\n",
        "42\n1\n",
    );
}

#[test]
fn cancel_discards_the_whole_indented_block() {
    expect("if true:\n    print(1)\n:cancel\n2\n", "2\n");
}

#[test]
fn existing_instance_can_call_a_trait_method_defined_in_a_later_submission() {
    expect(
        r#"class Meter:
    reading: Int

let x = Meter(42)
trait Read:
    fn value(ref self) -> Int

impl Read for Meter:
    fn value(ref self) -> Int:
        return self.reading

x.value()
"#,
        "42\n",
    );
}
