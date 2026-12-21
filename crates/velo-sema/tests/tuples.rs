use velo_sema::{Analysis, Ty, analyze};

fn check(source: &str) -> Analysis {
    let ast =
        velo_parser::parse(source).unwrap_or_else(|d| panic!("{}", d.render("tuples.vl", source)));
    analyze(&ast)
}

fn valid(source: &str) -> Analysis {
    let analysis = check(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    analysis
}

fn rejects(source: &str, fragment: &str) {
    let errors = check(source).diagnostics;
    assert!(
        errors.iter().any(|d| d.message.contains(fragment)
            && source.get(d.span.clone()).is_some_and(|s| !s.is_empty())
            && !d.help.is_empty()),
        "{errors:#?}"
    );
}

#[test]
fn implicit_destructuring_creates_distinct_read_only_types() {
    let out = valid("fn main():\n    a, b = 1, true\n");
    let locals = &out.instances["main"].locals;
    assert_eq!(locals.len(), 2);
    assert_eq!(locals[0].ty, Ty::Int);
    assert_eq!(locals[1].ty, Ty::Bool);
    assert!(locals.iter().all(|l| !l.mutable));
}

#[test]
fn swap_resolves_the_original_declarations() {
    let src = "fn main():\n    var u, v = 1, 2\n    u, v = v, u\n";
    let out = valid(src);
    let main = &out.instances["main"];
    assert_eq!(main.locals.len(), 2);
    let pos = src.rfind("u, v").unwrap();
    assert_eq!(main.names[&pos], main.names[&(pos + 10)]);
    assert_eq!(main.names[&(pos + 3)], main.names[&(pos + 7)]);
}

#[test]
fn discard_evaluates_without_declaring_a_local() {
    let out = valid("fn main():\n    _, a, _ = 1, true, 2\n");
    let locals = &out.instances["main"].locals;
    assert_eq!(locals.len(), 1);
    assert_eq!(locals[0].name.text, "a");
}

#[test]
fn tuple_variable_has_an_untagged_product_layout() {
    let out = valid("fn main():\n    let pair: (Int, Bool) = (3, true)\n    let n, ok = pair\n");
    let locals = &out.instances["main"].locals;
    assert_eq!(locals[0].ty.tuple_fields(), Some(&[Ty::Int, Ty::Bool][..]));
    assert_eq!(locals[1].ty, Ty::Int);
    assert_eq!(locals[2].ty, Ty::Bool);
    let layout = &out.layouts[&locals[0].ty.to_string()];
    assert_eq!(layout.fields.len(), 2);
    assert!(layout.variants.is_empty());
}

#[test]
fn generic_return_is_specialized_before_unpacking() {
    let out = valid(
        "fn pair[T](v: T) -> (T, Bool):\n    return v, true\nfn main():\n    x, ok = pair(7)\n",
    );
    assert_eq!(
        out.instances["pair[Int]"].result.tuple_fields(),
        Some(&[Ty::Int, Ty::Bool][..])
    );
}

#[test]
fn local_divmod_shadows_the_prelude() {
    let out = valid(
        "fn divmod(a: Int, b: Int) -> (Int, Bool):\n    return a, a == b\nfn main():\n    q, same = divmod(9, 3)\n",
    );
    assert_eq!(out.instances["main"].locals[1].ty, Ty::Bool);
}

#[test]
fn builtin_divmod_yields_two_integers() {
    let out = valid("fn main():\n    q, r = divmod(17, 5)\n");
    assert!(out.instances["main"].locals.iter().all(|l| l.ty == Ty::Int));
    assert!(out.instances["main"].calls.values().any(|c| c == "$divmod"));
}

#[test]
fn tuple_for_pattern_has_element_types() {
    let out = valid(
        "fn main():\n    let items = [(1, true), (2, false)]\n    for (k, v) in items:\n        if v:\n            print(k)\n",
    );
    let locals = &out.instances["main"].locals;
    assert_eq!(locals[1].ty, Ty::Int);
    assert_eq!(locals[2].ty, Ty::Bool);
}

#[test]
fn mixed_binding_directs_literal_inference_from_the_old_target() {
    let out = valid("fn main():\n    var x: UInt = 0\n    x, y = 5, true\n");
    let locals = &out.instances["main"].locals;
    assert_eq!(locals[0].ty, Ty::UInt);
    assert_eq!(locals[1].ty, Ty::Bool);
    assert!(!locals[1].mutable);
}

#[test]
fn all_rhs_names_are_resolved_before_declaring_left_names() {
    let src = "fn main():\n    x, y = 1, x\n";
    let errors = check(src).diagnostics;
    assert!(
        errors
            .iter()
            .any(|d| d.span.start == src.rfind('x').unwrap()),
        "{errors:#?}"
    );
}

#[test]
fn cannot_unpack_scalar() {
    rejects("fn main():\n    a, b = 3\n", "Cannot unpack");
}

#[test]
fn cannot_silently_drop_extra_return_values() {
    rejects("fn main():\n    a, b = 1, 2, 3\n", "Cannot unpack");
}

#[test]
fn immutable_targets_stay_immutable() {
    rejects(
        "fn main():\n    a, b = 1, 2\n    a, b = b, a\n",
        "immutable",
    );
}

#[test]
fn storing_then_unpacking_does_not_thaw_a_borrowed_vector() {
    rejects(
        "fn read(ref xs: Vec[Int]):\n    let pair = (xs, 0)\n    ys, _ = pair\n    ys.push(1)\n",
        "immutable",
    );
}

#[test]
fn simultaneous_vector_swap_preserves_distinct_owners() {
    valid(
        "fn main():\n    var a, b = [1], [2]\n    a, b = b, a\n    let view = a[:]\n    b.push(3)\n    print(view[0])\n",
    );
}

#[test]
fn swapping_different_types_is_rejected_at_the_rhs() {
    rejects(
        "fn main():\n    var a, b = 1, true\n    a, b = b, a\n",
        "Type mismatch",
    );
}

#[test]
fn one_target_cannot_be_declared_twice() {
    let src = "fn main():\n    a, a = 1, 2\n";
    let errors = check(src).diagnostics;
    assert!(
        errors
            .iter()
            .any(|d| d.span.start == src.rfind('a').unwrap()),
        "{errors:#?}"
    );
}

#[test]
fn tuple_result_checks_each_component() {
    rejects(
        "fn pair() -> (Int, Bool):\n    return 1, 2\n",
        "Type mismatch",
    );
}
