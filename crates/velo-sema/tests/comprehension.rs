use velo_sema::{Analysis, analyze};

fn check(source: &str) -> Analysis {
    let module = velo_parser::parse(source).unwrap_or_else(|d| panic!("{source}\n{d:#?}"));
    analyze(&module)
}

fn local_type(source: &str, name: &str) -> String {
    let result = check(source);
    assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
    result.instances["main"]
        .locals
        .iter()
        .find(|local| local.name.text == name)
        .unwrap()
        .ty
        .to_string()
}

fn reject(source: &str, message: &str, location: &str) {
    let result = check(source);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.message.contains(message)
                && !d.help.is_empty()
                && source.get(d.span.clone()) == Some(location)),
        "{source}\n{:#?}",
        result.diagnostics
    );
}

#[test]
fn subsequent_push_constrains_the_empty_inner_vector() {
    let src = "fn main():\n    let rows = [[] for _ in 0..=4]\n    rows[0].push(42)";
    assert_eq!(local_type(src, "rows"), "Vec[Vec[Int]]");
}

#[test]
fn repeated_or_collected_reference_escapes_with_the_result() {
    for expr in ["[row] * 3", "[row for _ in 0..3]"] {
        let result = check(&format!(
            "fn make() -> Vec[Vec[Int]]:\n    let row = [1]\n    return {expr}"
        ));
        assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
        assert_eq!(
            result.instances["make"].locals[0].placement,
            velo_sema::Placement::Escapes
        );
    }
}

#[test]
fn empty_initializers_use_contextual_types() {
    let src = "fn main():\n    let xs: Vec[Vec[String]] = [[] for _ in 0..0]\n    let d: Map[Int, String] = {}";
    assert_eq!(local_type(src, "xs"), "Vec[Vec[String]]");
    assert_eq!(local_type(src, "d"), "Map[Int, String]");
}

#[test]
fn dictionary_unpacking_types_flow_through_a_filter() {
    let src = r#"fn main():
    let items = [("x", 1), ("y", 2)]
    let d = {k: v + 1 for (k, v) in items if v > 0}"#;
    assert_eq!(local_type(src, "d"), "Map[String, Int]");
}

#[test]
fn source_map_exposes_key_value_pairs_with_and_without_destructuring() {
    let src = r#"fn main():
    let source = {"x": 1, "y": 2}
    let inverted = {v: k for (k, v) in source}
    let pairs = [pair for pair in source]"#;
    assert_eq!(local_type(src, "inverted"), "Map[Int, String]");
    assert_eq!(local_type(src, "pairs"), "Vec[(String, Int)]");
}

#[test]
fn map_iteration_rejects_invalidation_through_an_alias() {
    reject(
        "fn main():\n    let d = {1: 2}\n    let alias = d\n    for (k, v) in d:\n        alias.insert(v, k)",
        "Cannot mutate a map during iteration",
        "alias",
    );
}

#[test]
fn iterated_reference_elements_preserve_the_input_borrow() {
    for src in [
        "fn f(rows: Vec[Vec[Int]]):\n    for row in rows:\n        row.push(1)",
        "fn f(rows: Vec[Vec[Int]]):\n    for row in rows[:]:\n        row.push(1)",
        "fn f(rows: Map[Int, Vec[Int]]):\n    for (k, row) in rows:\n        row.push(k)",
        "fn f(rows: Vec[Vec[Int]]):\n    let xs = [row.push(1) for row in rows]",
        "fn f(rows: Vec[Vec[Int]]):\n    let xs = [row for row in rows]\n    for row in xs:\n        row.push(1)",
    ] {
        reject(src, "immutable binding", "row");
    }
}

#[test]
fn newly_allocated_lists_cannot_launder_shared_element_borrows() {
    for expr in ["[row for row in rows]", "[rows[0]] * 2", "[rows[0]]"] {
        reject(
            &format!("fn f(rows: Vec[Vec[Int]]):\n    let xs = {expr}\n    xs[0].push(1)"),
            "immutable binding",
            "xs[0]",
        );
    }
    let src = "fn f(rows: Vec[Vec[Int]]):\n    let xs = [row for row in rows]\n    xs.push([2])\n    let lengths = [row.len() for row in rows]\n    lengths.push(1)";
    let out = check(src);
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
}

#[test]
fn iterable_resolves_before_the_pattern_shadows_outer_names() {
    let src = "fn main():\n    let x = [1, 2]\n    let xs = [x * 2 for x in x]\n    print(x.len())";
    assert_eq!(local_type(src, "xs"), "Vec[Int]");
}

#[test]
fn loop_binding_does_not_escape_the_comprehension() {
    reject(
        "fn main():\n    let ys = [x for x in 0..4]\n    print(x)",
        "Undefined name",
        "x",
    );
}

#[test]
fn filter_must_be_boolean() {
    reject(
        "fn main():\n    let xs = [x for x in 0..4 if x]",
        "Type mismatch",
        "x",
    );
}

#[test]
fn repetition_and_range_bounds_require_integers() {
    for rhs in [
        "[0] * true",
        "[x for x in true..3]",
        "[x for x in 0..=true]",
    ] {
        reject(
            &format!("fn main():\n    let xs = {rhs}"),
            "Type mismatch",
            "true",
        );
    }
}

#[test]
fn dictionary_keys_and_values_are_homogeneous() {
    for rhs in ["{1: 2, false: 3}", "{1: 2, 4: false}"] {
        reject(
            &format!("fn main():\n    let d = {rhs}"),
            "Type mismatch",
            "false",
        );
    }
}

#[test]
fn unhashable_keys_are_rejected_even_for_temporary_maps() {
    reject(
        "fn main():\n    print({1.5: 2}.len())",
        "does not implement Hash",
        "{1.5: 2}",
    );
}

#[test]
fn range_values_require_an_iteration_site() {
    reject("fn main():\n    let r = 0..4", "Range requires", "0..4");
}
