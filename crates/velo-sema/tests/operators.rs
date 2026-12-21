use velo_sema::{Analysis, Ty};
fn analyze(s: &str) -> Analysis {
    let ast = velo_parser::parse(s).unwrap_or_else(|d| panic!("{}", d.render("operators.vl", s)));
    velo_sema::analyze(&ast)
}

#[test]
fn magic_signatures_checked_even_when_unused() {
    for bad in [
        "__add__(self) -> Int",
        "__index_set__(self, i: Int, x: Int) -> Int",
        "__eq__(self, rhs: Foo) -> Int",
        "__str__(self) -> Int",
        "__neg__(a: Int) -> Int",
    ] {
        let source =
            format!("struct Foo:\n    n: Int\nimpl Foo:\n    fn {bad}:\n        return 1\n");
        let a = analyze(&source);
        assert!(
            a.diagnostics.iter().any(|d| d.message.contains("signature")
                && !d.span.is_empty()
                && !d.help.is_empty()),
            "{bad}: {:?}",
            a.diagnostics
        );
    }
}

#[test]
fn operator_result_never_forces_receiver_type() {
    let a = analyze(
        r#"struct Distance:
    n: Int
impl Distance:
    fn __sub__(self, rhs: Distance) -> Int:
        return self.n - rhs.n
    fn __neg__(self) -> Int:
        return -self.n
fn main():
    let d = Distance(7)
    let n: Int = d - Distance(3)
    let m: Int = -d
"#,
    );
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    assert!(
        a.instances["main"]
            .locals
            .iter()
            .skip(1)
            .all(|l| l.ty == Ty::Int)
    );
    assert_eq!(
        a.instances["main"]
            .plans
            .values()
            .filter(|p| p.operator)
            .count(),
        2
    );
}

#[test]
fn setter_only_does_not_read_the_index_or_bypass_immutable_bindings() {
    let code = r#"struct Buffer:
    n: Int
impl Buffer:
    fn __index_set__(mut self, i: Int, x: Int):
        self.n = i + x
fn main():
    var x = Buffer(0)
    x[1] = 3
"#;
    let a = analyze(code);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let bad = analyze(&code.replace("var x", "let x"));
    assert!(
        bad.diagnostics
            .iter()
            .any(|d| d.message.contains("immutable"))
    );
}

#[test]
fn invalid_or_misplaced_hints_rejected() {
    for text in [
        "@inline(sometimes)\nfn f():\n    return\n",
        "@likely\nfn f():\n    return\n",
        "fn f():\n    @unlikely\n    return\n",
        "fn f():\n    @likely\n    @unlikely\n    if true:\n        return\n",
        "@cold\nstruct A:\n    n: Int\n",
    ] {
        assert!(velo_parser::parse(text).is_err(), "{text}");
    }
}
