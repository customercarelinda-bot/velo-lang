fn diagnostics(source: &str) -> Vec<String> {
    let ast = velo_parser::parse(source).expect("valid syntax");
    velo_sema::analyze(&ast)
        .diagnostics
        .into_iter()
        .map(|d| d.message.to_string())
        .collect()
}

#[test]
fn scanner_and_input_work_in_a_script_without_imports() {
    let messages = diagnostics(include_str!("../../../examples/stage27/io.vl"));
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn scanner_alias_and_explicit_imports_keep_their_result_types() {
    let messages = diagnostics(
        r#"from std.prelude import input, input_int, input_float, input_ints, scan as tokens

fn main():
    let prompt: String = input(prompt = "name? ")
    let line: String = input()
    let n: i64 = input_int()
    let p: f64 = input_float()
    let xs: Vec[i64] = input_ints()
    let a: i64 = tokens.i64()
    let pair: (Int, Int) = tokens.i64(2)
    let s: String = tokens.str()
    let f: f64 = tokens.f64()
"#,
    );
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn constant_scanner_count_must_be_positive_and_fit_on_the_stack() {
    for count in ["0", "-1", "32769"] {
        let errors = diagnostics(&format!(
            "from std.prelude import scan\nfn f(n: Int):\n    x = scan.i64({count})"
        ));
        assert!(
            errors.iter().any(|s| s.contains("compile-time count")),
            "{errors:?}"
        );
    }
}

#[test]
fn runtime_batch_size_has_a_vector_result() {
    let messages = diagnostics(
        "fn read(n: Int):\n    let xs: Vec[Int] = scan.i64(n)\n    a, b = scan.i64(n)\n",
    );
    assert!(messages.is_empty(), "{messages:?}");
}
