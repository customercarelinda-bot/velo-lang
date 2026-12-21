use velo_sema::{Analysis, analyze};

fn check(source: &str) -> Analysis {
    let module =
        velo_parser::parse(source).unwrap_or_else(|d| panic!("{}", d.render("test.vl", source)));
    analyze(&module)
}

fn rejects(source: &str, expected: &str) {
    let a = check(source);
    assert!(
        a.diagnostics
            .iter()
            .any(|d| d.message.contains(expected) && !d.help.is_empty() && !d.span.is_empty()),
        "expected {expected} in {source}, got {:?}",
        a.diagnostics
    );
}

const GUARD: &str = "struct Resource:\n    id: Int\nimpl Resource:\n    fn __drop__(mut self):\n        print(self.id)\n";

#[test]
fn validates_destructor_signature_before_codegen() {
    for signature in [
        "fn __drop__()",
        "fn __drop__(self)",
        "fn __drop__(mut self, id: Int)",
        "fn __drop__[T](mut self)",
        "fn __drop__(mut self) -> Int",
        "async fn __drop__(mut self)",
    ] {
        let source =
            format!("struct G:\n    id: Int\nimpl G:\n    {signature}:\n        print(1)\n");
        rejects(&source, "Invalid __drop__ signature");
    }
}

#[test]
fn cannot_destroy_or_resurrect_self_manually() {
    rejects(
        &format!("{GUARD}fn main():\n    var x = Resource(1)\n    x.__drop__()\n"),
        "Cannot call __drop__ directly",
    );
    rejects(
        &format!("{GUARD}        self = Resource(3)\n"),
        "Cannot replace self",
    );
    rejects(
        &format!("{GUARD}fn steal(mut borrowed: Resource):\n    let x = move borrowed\n"),
        "Cannot move out of a borrow",
    );
}

#[test]
fn rejects_use_after_move_and_live_deferred_use() {
    rejects(
        &format!(
            "{GUARD}fn main():\n    let x = Resource(1)\n    let y = move x\n    print(x.id)\n"
        ),
        "Use of a moved value",
    );
    rejects(
        &format!(
            "{GUARD}fn main():\n    let x = Resource(1)\n    defer:\n        print(x.id)\n    let y = move x\n"
        ),
        "Cannot move a value used by defer",
    );
    let a = check(&format!(
        "{GUARD}fn main():\n    let x = Resource(1)\n    if true:\n        defer:\n            print(x.id)\n    let y = move x\n"
    ));
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
}

#[test]
fn moves_follow_loop_back_edges_and_throw_edges() {
    for tail in ["\n        print(y.id)", "\n        continue"] {
        rejects(
            &format!(
                "{GUARD}fn main():\n    let x = Resource(1)\n    loop:\n        let y = move x{tail}\n"
            ),
            "Cannot repeatedly move an outer resource",
        );
    }
    rejects(
        &format!(
            "{GUARD}fn main():\n    let x = Resource(1)\n    loop:\n        if true:\n            let y = move x\n            break\n    print(x.id)\n"
        ),
        "Use of a moved value",
    );
    rejects(
        &format!(
            "{GUARD}fn main():\n    let x = Resource(1)\n    try:\n        if true:\n            let y = move x\n            raise \"done\"\n    catch e:\n        print(x.id)\n"
        ),
        "Use of a moved value",
    );
    let a = check(&format!(
        "{GUARD}fn main():\n    var x = Resource(1)\n    for i in 0..3:\n        let y = move x\n        x = Resource(i)\n    print(x.id)\n"
    ));
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
}

#[test]
fn private_generic_destructor_is_instantiated_for_each_concrete_type() {
    let a = check(
        r#"struct Handle[T]:
    data: T

impl[T] Handle[T]:
    fn __drop__(mut self):
        print("done")

fn main():
    let first = Handle(1)
    let second = Handle("two")
"#,
    );
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let entries: Vec<_> = a
        .layouts
        .values()
        .filter_map(|l| {
            let symbol = l.destructor.as_deref()?;
            let callback = &a.instances[symbol];
            assert_eq!(callback.params[0].1, l.ty);
            Some(symbol)
        })
        .collect();
    assert_eq!(entries.len(), 2);
    assert_ne!(entries[0], entries[1]);
}
