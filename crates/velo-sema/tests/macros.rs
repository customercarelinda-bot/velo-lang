use velo_ast::{Diagnostic, Module, Span, map_spans};
use velo_sema::{Analysis, ConstValue, analyze, macros};

fn parse(src: &str) -> Module {
    velo_parser::parse(src).unwrap_or_else(|d| panic!("{}", d.render("macro.vl", src)))
}
fn expand(src: &str) -> (Module, Vec<(Span, Span)>) {
    let mut module = parse(src);
    let mut next = src.len() + 1;
    let mut positions = vec![];
    let errors = macros::expand_at(&mut module, &mut next, &mut positions);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(module.macros.is_empty());
    assert!(
        positions
            .iter()
            .all(|(a, b)| a.start >= src.len() && a.end < next && src.get(b.clone()).is_some())
    );
    (module, positions)
}
fn valid(src: &str) -> Analysis {
    let (module, _) = expand(src);
    let a = analyze(&module);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    a
}
fn rejects(src: &str, fragment: &str) -> Diagnostic {
    let mut module = parse(src);
    let errors = macros::expand(&mut module);
    let d = errors
        .into_iter()
        .find(|d| d.message.contains(fragment))
        .expect("missing macro diagnostic");
    assert!(!d.help.is_empty());
    assert!(src.get(d.span.clone()).is_some_and(|s| !s.is_empty()));
    d
}

#[test]
fn const_grafts_respect_expression_boundaries() {
    let a = valid(
        "macro square(x) = x * x\nmacro sub(a,b) => a - b\nconst X: Int = sub!(b: 1, a: square(2 + 3))\n",
    );
    assert_eq!(a.constants["X"], ConstValue::Int(24));
}
#[test]
fn repeated_calls_have_distinct_bindings() {
    let a = valid(
        "macro swap(x,y):\n    let temp = x\n    x = y\n    y = temp\nfn main():\n    var temp, b = 1,2\n    swap!(temp,b)\n    swap!(b,temp)\n",
    );
    let locals = &a.instances["main"].locals;
    assert_eq!(locals.len(), 4);
    assert_ne!(locals[2].name.span.start, locals[3].name.span.start);
    assert_ne!(locals[2].name.text, locals[3].name.text);
    assert_ne!(locals[2].name.text, locals[0].name.text);
}
#[test]
fn substituting_an_expression_twice_creates_two_call_sites() {
    let a = valid(
        "macro twice(x) = x + x\nfn value() -> Int:\n    return 2\nfn f() -> Int:\n    return twice!(twice!(value()))\n",
    );
    assert_eq!(
        a.instances["f"]
            .calls
            .values()
            .filter(|id| *id == "value")
            .count(),
        4
    );
}
#[test]
fn macro_prelude_names_ignore_call_site_shadowing() {
    let a = valid(
        r#"macro show(x) = println(sum([x, gcd(x, 6)]))
fn main():
    let sum = 0
    let gcd = 1
    let println = 2
    show!(12)
"#,
    );
    let calls = &a.instances["main"].calls;
    assert!(calls.values().any(|id| id == "$sum"));
    assert!(calls.values().any(|id| id == "std.math.gcd"));
    assert!(calls.values().any(|id| id.starts_with("std.io.print[")));
}

#[test]
fn user_print_function_takes_priority_over_variadic_prelude_output() {
    let a = valid(
        r#"macro add(x, y) = print(x, y)
fn print(a: Int, b: Int) -> Int:
    return a + b
println(print(17, 25), add!(18, 24))
"#,
    );
    let calls = &a.instances["main"].calls;
    assert_eq!(calls.values().filter(|id| *id == "print").count(), 2);
    assert!(calls.values().any(|id| id == "$print"));
}

#[test]
fn free_names_bind_at_definition_not_at_invocation() {
    let a = valid(
        "const LIMIT:Int = 42\nmacro answer() = LIMIT\nfn f(LIMIT: Bool) -> Int:\n    return answer!()\n",
    );
    assert!(a.instances["f"].globals.values().any(|n| n == "LIMIT"));
    let (m, _) =
        expand("macro bad() = hidden\nfn main():\n    let hidden = 9\n    print(bad!())\n");
    assert!(
        analyze(&m)
            .diagnostics
            .iter()
            .any(|d| d.message.contains("Undefined name hidden"))
    );
}
#[test]
fn explicit_bang_selects_macro_over_ordinary_function() {
    let a = valid(
        "macro choose(x) = x + 1\nfn choose(x: Bool) -> Bool:\n    return x\nfn main():\n    a = choose(true)\n    b = choose!(1)\n",
    );
    assert_eq!(
        a.instances["main"]
            .calls
            .values()
            .filter(|id| *id == "choose")
            .count(),
        1
    );
}
#[test]
fn caller_local_function_shadows_bare_macro() {
    valid(
        "macro identity(x) = x + 1\nfn main():\n    fn identity(x: Bool) -> Bool:\n        return x\n    print(identity(false))\n    print(identity!(10))\n",
    );
}
#[test]
fn patterns_and_lambdas_do_not_capture_arguments() {
    valid(
        "macro filled(x) = [x for i in 0..3]\nmacro closure(x) = lambda (i: Int) => x\nfn main():\n    let i = true\n    let a:Vec[Bool]=filled!(i)\n    let f:fn(Int)->Bool=closure!(i)\n    print(f(0))\n",
    );
}
#[test]
fn shadowing_a_formal_stops_substitution_in_its_scope_only() {
    valid(
        "macro show(x):\n    if true:\n        let x = true\n        let inner:Bool = x\n    let after:Int = x\nfn main():\n    show!(3)\n",
    );
}
#[test]
fn methods_defaults_and_return_tuples_expand() {
    valid(
        "macro four() = 2 * 2\nmacro pair(x) = x,x\nstruct Count:\n    x:Int\nimpl Count:\n    fn pair(self,n:Int = four()) -> (Int, Int):\n        return pair!(n)\n",
    );
}
#[test]
fn diagnostics_map_back_to_the_argument_including_multibyte_text() {
    let src = "macro incr(x) = x + 1\nfn main():\n    print(\"中文\")\n    print(incr!(missing))\n";
    let (mut m, origins) = expand(src);
    let d = &analyze(&m)
        .diagnostics
        .into_iter()
        .find(|d| d.message.contains("missing"))
        .unwrap();
    let (_, origin) = origins
        .iter()
        .find(|(to, _)| to.start == d.span.start)
        .unwrap();
    assert_eq!(&src[origin.clone()], "missing");
    for item in &mut m.items {
        let outer = item.span.clone();
        map_spans(item, |s| {
            assert!(outer.start <= s.start && s.end <= outer.end)
        });
    }
}
#[test]
fn unused_items_keep_original_spans() {
    let src = "macro id(x) = x\nfn f() -> Int:\n    return 0\nfn main():\n    print(id!(1))\n";
    let raw = parse(src);
    let (m, _) = expand(src);
    assert_eq!(m.items[0], raw.items[0]);
    assert_ne!(m.items[1].span, raw.items[1].span);
}
#[test]
fn macro_definitions_cannot_collide() {
    rejects("macro x() = 1\nmacro x() = 2\n", "Duplicate macro");
}
#[test]
fn unknown_macro_name_at_the_call_site() {
    rejects("fn main():\n    does_not_exist!()\n", "Unknown macro");
}
#[test]
fn invalid_labels_and_arity_are_rejected() {
    rejects("macro id(x) = x\nfn main():\n    id!()\n", "expects 1");
    rejects(
        "macro id(x) = x\nfn main():\n    id!(y: 1)\n",
        "Invalid or duplicate",
    );
    rejects(
        "macro sum(x,y) = x+y\nfn main():\n    sum!(x:1,x:2)\n",
        "Invalid or duplicate",
    );
}
#[test]
fn recursive_macro_reports_chain_and_outer_call() {
    let src = "macro a(x) = b!(x)\nmacro b(x) = a!(x)\nfn main():\n    a!(42)\n";
    let d = rejects(src, "a -> b -> a");
    assert_eq!(&src[d.span], "a!(42)");
}
#[test]
fn block_macro_does_not_act_like_a_value() {
    rejects(
        "macro show(x):\n    print(x)\nfn main():\n    let v = show!(1)\n",
        "Block macro",
    );
}

#[test]
fn deep_acyclic_expansion_stops_at_a_diagnostic() {
    let mut source = String::new();
    for i in 0..40 {
        source.push_str(&format!("macro m{i}() = m{}!()\n", i + 1));
    }
    source.push_str("macro m40() = 42\nfn main():\n    print(m0!())\n");
    rejects(&source, "too deep");
}

#[test]
fn a_bare_assignment_inside_a_macro_cannot_mutate_a_call_site_local() {
    let a = valid(
        "macro emit(x):\n    temp = x\n    print(temp)\nfn main():\n    let temp = false\n    emit!(2)\n    print(temp)\n",
    );
    assert_eq!(a.instances["main"].locals.len(), 2);
}

#[test]
fn captured_arguments_respect_the_callers_mutability() {
    let (module, _) =
        expand("macro inc(x):\n    x = x + 1\nfn main():\n    let n = 0\n    inc!(n)\n");
    assert!(
        analyze(&module)
            .diagnostics
            .iter()
            .any(|d| d.message.contains("immutable"))
    );
}

#[test]
fn public_analyzer_prunes_before_expanding_and_preserves_the_original_module() {
    let src = r#"@cfg(feature = "simd")
macro step(x) = x + 2
@cfg(not(feature = "simd"))
macro step(x) = x + 1
const ANSWER: Int = step!(40)
"#;
    let module = parse(src);
    let options = velo_ast::CfgOptions {
        features: ["simd".to_owned()].into(),
        ..Default::default()
    };
    let a = velo_sema::analyze_with_cfg(&module, &options);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    assert_eq!(a.constants["ANSWER"], ConstValue::Int(42));
    let b = analyze(&module);
    assert!(b.diagnostics.is_empty(), "{:?}", b.diagnostics);
    assert_eq!(b.constants["ANSWER"], ConstValue::Int(41));
    assert_eq!(module.macros.len(), 2);
}

#[test]
fn public_analyzer_reports_definition_errors_at_the_user_call_site() {
    let source =
        "macro twice(x) = unknown(x) + x\nfn main():\n    let unknown = 1\n    print(twice!(2))\n";
    let errors = analyze(&parse(source)).diagnostics;
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("Undefined name unknown")),
        "{errors:?}"
    );
    for d in errors {
        assert!(!d.message.contains("$def$"), "{d:?}");
        assert_eq!(&source[d.span], "twice!(2)");
    }
}
