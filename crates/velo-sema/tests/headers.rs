use velo_ast::{Diagnostic, ItemKind, Module};
use velo_sema::{Analysis, ConstValue as V, headers::link};

fn merge(header: &str, src: &str) -> Module {
    let mut m = velo_parser::parse_header(header)
        .unwrap_or_else(|d| panic!("{}", d.render("a.vlh", header)));
    let parsed = velo_parser::parse_at(src, header.len() + 1);
    assert!(
        parsed.diagnostics.is_empty(),
        "{src}: {:?}",
        parsed.diagnostics
    );
    m.items.extend(parsed.module.items);
    m.span.end = parsed.module.span.end;
    m
}
fn valid(header: &str, src: &str) -> Analysis {
    let mut m = merge(header, src);
    let ds = link(&mut m);
    assert!(ds.is_empty(), "{ds:?}");
    let a = velo_sema::analyze(&m);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    a
}
fn rejects(ds: &[Diagnostic], message: &str) {
    assert!(
        ds.iter()
            .any(|d| d.message.contains(message) && !d.span.is_empty() && !d.help.is_empty()),
        "{ds:?}"
    );
}

#[test]
fn links_prototypes_of_all_nominal_kinds() {
    valid(
        "struct S[T]\nclass C\nenum E\ntrait Show\nfn take(x:S[Int]) -> Int\n",
        "struct S[U]:\n    x: U\nclass C:\n    s: S[Int]\nenum E:\n    A\n    B\ntrait Show:\n    fn show(self) -> String\nfn take(x:S[i64]) -> i64:\n    return x.x\n",
    );
}

#[test]
fn backward_definition_matches_and_header_controls_defaults() {
    let mut m = merge(
        "@inline\npub fn step(x:Int, y:Int=2+3) -> Int\n",
        "fn step(x:i64, y:Int) -> Int:\n    return x + y\nfn main():\n    print(step(2))\n",
    );
    m.items.reverse();
    assert_eq!(link(&mut m).len(), 0);
    assert_eq!(m.items.len(), 2);
    let def = &m.items[1];
    assert!(def.public && def.attrs.inline);
    assert!(matches!(&def.kind,ItemKind::Function(f) if f.signature.params[1].default.is_some()));
    let a = velo_sema::analyze(&m);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    assert!(a.instances["step"].inline);
    assert!(
        a.instances["main"]
            .plans
            .values()
            .any(|p| p.defaults == [(1, V::Int(5))])
    );
}

#[test]
fn links_impl_methods_with_generic_owners() {
    let a = valid(
        "struct Box[T]\nimpl[T] Box[T]:\n    @inline\n    pub fn read(self) -> T\n",
        "struct Box[U]:\n    x: U\nimpl[V] Box[V]:\n    fn read(self) -> V:\n        return self.x\nfn main():\n    print(Box(4).read())\n",
    );
    assert!(a.instances.values().any(|i| i.receiver && i.inline));
}

#[test]
fn missing_methods_and_functions_are_reported_together() {
    let mut m = merge(
        "struct S\nimpl S:\n    fn test(self)\nfn plain()\n",
        "struct S:\n    x: Int\n",
    );
    let ds = link(&mut m);
    assert_eq!(ds.len(), 2);
    rejects(&ds, "Missing implementation for test");
    rejects(&ds, "Missing implementation for plain");
}
#[test]
fn duplicate_different_headers_or_implementations_fail() {
    rejects(
        &link(&mut merge("fn f()\nfn f()\n", "fn f():\n    return\n")),
        "Duplicate forward",
    );
    rejects(
        &link(&mut merge(
            "fn f()\n",
            "fn f():\n    return\nfn f():\n    return\n",
        )),
        "Duplicate implementation",
    );
}
#[test]
fn signatures_check_borrow_async_labels_defaults_and_types() {
    for def in [
        "fn f(x:Int, y:Int=2) -> Int:",
        "fn f(ref var x:Int, y:Int=2) -> Int:",
        "fn f(mut z:Int, y:Int=2) -> Int:",
        "fn f(mut x:Int, y:Float) -> Int:",
        "fn f(mut x:Int) -> Int:",
        "fn f(mut x:Int, y:Int=3) -> Int:",
        "fn f(mut x:Int, y:Int) -> Float:",
        "async fn f(mut x:Int, y:Int) -> Int:",
    ] {
        let mut m = merge(
            "fn f(mut x:Int, y:Int=2) -> Int\n",
            &format!("{def}\n    return x\n"),
        );
        rejects(&link(&mut m), "signature mismatch");
    }
}

#[test]
fn implementation_cannot_export_a_private_prototype_or_add_defaults() {
    for implementation in ["pub fn f(x:Int):\n    return", "fn f(x:Int=1):\n    return"] {
        rejects(
            &link(&mut merge("fn f(x:Int)", implementation)),
            "signature mismatch",
        );
    }
    let a = valid("pub fn f(x:Int=1+2)", "pub fn f(x:i64=1 + 2):\n    return");
    assert!(a.instances.contains_key("f"));
}
#[test]
fn type_prototype_checks_category_arity_and_bounds() {
    for (proto, def) in [
        ("enum S", "struct S:\n    x: Int"),
        ("trait S", "class S:\n    x: Int"),
        ("struct S[T]", "struct S:\n    x: Int"),
        ("struct S[T] where T: Eq", "struct S[T]:\n    x: T"),
        ("fn S()", "struct S:\n    x: Int"),
    ] {
        rejects(&link(&mut merge(proto, def)), "signature mismatch");
    }
}
#[test]
fn generic_function_permits_renaming_but_enforces_bounds_and_position() {
    valid(
        "fn pick[T](x:T) -> T where T: Eq",
        "fn pick[V](x:V) -> V where V: Eq:\n    return x",
    );
    for (proto, def) in [
        (
            "fn f[T](x:T) -> T where T: Eq",
            "fn f[T](x:T) -> T:\n    return x",
        ),
        (
            "fn f[T,U](x:T,y:U) -> T",
            "fn f[A,B](x:A,y:B) -> B:\n    return y",
        ),
    ] {
        rejects(&link(&mut merge(proto, def)), "signature mismatch");
    }
}
#[test]
fn evaluates_and_checks_comptime_specializations_used_only_as_constants() {
    let a = valid(
        "comptime fn twice[T](x:T) -> T:\n    return x+x\n",
        "const A:Int=twice(21)\nconst B:String=twice[String](\"Hi\")\n",
    );
    assert_eq!(a.constants["A"], V::Int(42));
    assert_eq!(a.constants["B"], V::String("HiHi".into()));
    assert!(a.instances.contains_key("twice[Int]"));
    assert!(a.instances.contains_key("twice[String]"));
}
#[test]
fn comptime_inheritance_named_arguments_and_defaults() {
    let a = valid(
        "comptime fn scale(x:Int,y:Int=2) -> Int\n",
        "fn scale(x:Int,y:Int) -> Int:\n    return x*y\nconst A:Int=scale(21)\nconst B:Int=scale(y:6,x:7)\n",
    );
    assert_eq!(a.constants["A"], V::Int(42));
    assert_eq!(a.constants["B"], V::Int(42));
}
#[test]
fn comptime_recursion_scopes_and_global_lookup() {
    let a = valid(
        "@comptime\nfn fact(n:Int) -> Int:\n    if n==0:\n        return BASE\n    let lower = n-1\n    return n * fact(lower)\n",
        "const R:Int=fact(5)\nconst n:Int=1\nconst BASE:Int=n\n",
    );
    assert_eq!(a.constants["R"], V::Int(120));
}
#[test]
fn comptime_rejects_runtime_call_wrong_types_and_traps() {
    for (body, expr, part) in [
        ("return 1 / x", "f(0)", "Division by zero"),
        ("return x", "f(false)", "type mismatch"),
        ("return x", "f()", "Invalid comptime"),
        ("return x", "f(other:1)", "Invalid comptime"),
        ("return plain(x)", "f(1)", "not a constant"),
    ] {
        let m = merge(
            &format!("comptime fn f(x:Int) -> Int:\n    {body}\n"),
            &format!("fn plain(x:Int) -> Int:\n    return x\nconst A:Int={expr}\n"),
        );
        rejects(&velo_sema::analyze(&m).diagnostics, part);
    }
}
#[test]
fn comptime_short_circuit_skips_traps_but_checks_signature() {
    let a = valid(
        "comptime fn positive(x:Int) -> Bool:\n    return 1/x > 0\n",
        "const A:Bool=true or positive(0)\n",
    );
    assert_eq!(a.constants["A"], V::Bool(true));
}

#[test]
fn non_terminating_comptime_recursion_reports_depth() {
    let m = merge(
        "comptime fn rec(x:Int) -> Int:\n    return rec(x)\n",
        "const A:Int=rec(1)\n",
    );
    rejects(&velo_sema::analyze(&m).diagnostics, "depth exceeded");
}

#[test]
fn typed_templates_enforce_where_bounds_and_argument_consistency() {
    let m = merge(
        "comptime fn pick[T](x:T,y:T) -> T where T: Hash:\n    return x\n",
        "const K:Float=pick(3.0,3.0)\n",
    );
    rejects(&velo_sema::analyze(&m).diagnostics, "does not implement");
    let m = merge(
        "comptime fn pick[T](x:T,y:T) -> T:\n    return x\n",
        "const K:Int=pick(1,false)\n",
    );
    rejects(&velo_sema::analyze(&m).diagnostics, "type mismatch");
}
