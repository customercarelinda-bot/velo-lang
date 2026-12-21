use velo_ast::Borrow::{Ref, RefMut, Value};
use velo_sema::{Analysis, Ty, analyze};

fn check(src: &str) -> Analysis {
    let module =
        velo_parser::parse(src).unwrap_or_else(|d| panic!("{}", d.render("bindings.vl", src)));
    analyze(&module)
}
fn valid(src: &str) -> Analysis {
    let a = check(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    a
}
fn rejects(src: &str, part: &str) {
    let a = check(src);
    assert!(
        a.diagnostics.iter().any(|d| d.message.contains(part)
            && !d.help.is_empty()
            && !src[d.span.clone()].is_empty()),
        "{:?}",
        a.diagnostics
    );
}

const EXAMPLE: &str = include_str!("../../../examples/stage11/functions.vl");

#[test]
fn std_collection_parameters_are_read_only() {
    let prefix = "from std.collections import Set, Deque, PriorityQueue\n";
    for (ty, method) in [
        ("Set", "add"),
        ("Deque", "push_back"),
        ("PriorityQueue", "push"),
    ] {
        rejects(
            &format!("{prefix}fn f(xs: {ty}[Int]):\n    xs.{method}(1)\n"),
            "immutable",
        );
    }
}

#[test]
fn returning_a_capture_propagates_escape_without_allocating_a_closure() {
    let a = valid(
        "fn f() -> Vec[Int]:\n    values = [1]\n    fn borrow() -> Vec[Int]:\n        return values\n    return borrow()\n",
    );
    assert_eq!(
        a.instances["f"].locals[0].placement,
        velo_sema::Placement::Escapes
    );
}

#[test]
fn monomorphized_containers_borrow_even_with_a_bare_type_parameter() {
    let a =
        valid("fn inspect[T](x: T):\n    return\nfn main():\n    inspect([42])\n    inspect(42)\n");
    assert_eq!(a.instances["inspect[Vec[Int]]"].params[0].0, Ref);
    assert_eq!(a.instances["inspect[Int]"].params[0].0, Value);
}

#[test]
fn captures_and_implicit_mut_arguments_cannot_overlap() {
    rejects(
        "fn main():\n    var n = 1\n    fn replace(mut x: Int):\n        x = n\n    replace(n)\n",
        "Conflicting capture",
    );
}

#[test]
fn bare_trait_receiver_allows_mutating_implementation() {
    valid(
        "struct Count:\n    x: Int\ntrait Bump:\n    fn bump(self)\nimpl Bump for Count:\n    fn bump(self):\n        self.x = self.x + 1\nfn main():\n    var c = Count(2)\n    c.bump()\n",
    );
}

#[test]
fn first_assignment_infers_but_never_rebinds() {
    let a = valid("fn main():\n    x = 42\n    if true:\n        let x = false\n    print(x)\n");
    let x = &a.instances["main"].locals[0];
    assert_eq!(x.ty, Ty::Int);
    assert!(!x.mutable);
    rejects("fn main():\n    x = 42\n    x = 1\n", "immutable");
}
#[test]
fn bindings_stay_in_their_lexical_block() {
    rejects(
        "fn main():\n    if true:\n        x = 1\n    print(x)\n",
        "x",
    );
    rejects("fn main():\n    x = x + 1\n", "x");
}
#[test]
fn implicit_borrows_are_visible_on_the_concrete_signature() {
    let a = valid(
        "struct A:\n    x: Int\nfn f(a: A, b: Vec[Int], c: Map[Int,Int], d: Int):\n    return\n",
    );
    assert_eq!(
        a.instances["f"]
            .params
            .iter()
            .map(|p| p.0)
            .collect::<Vec<_>>(),
        vec![Ref, Ref, Ref, Value]
    );
}
#[test]
fn readonly_parameter_rejects_both_direct_and_aliased_writes() {
    for write in [
        "x.push(2)",
        "var y = x\n    y[0] = 2",
        "let y = x\n    y.push(2)",
    ] {
        rejects(&format!("fn f(x: Vec[Int]):\n    {write}\n"), "immutable");
    }
    rejects(
        "struct S:\n    x: Int\nfn f(a:S):\n    a.x = 1\n",
        "immutable",
    );
}
#[test]
fn mutable_parameter_requires_a_writable_place() {
    let prefix = "fn bump(mut x: Int):\n    x = x + 1\nfn main():\n";
    valid(&format!("{prefix}    var v = 1\n    bump(v)\n"));
    rejects(
        &format!("{prefix}    let v = 1\n    bump(v)\n"),
        "immutable",
    );
    rejects(&format!("{prefix}    bump(0)\n"), "immutable");
}
#[test]
fn implicit_exclusive_aliasing_is_checked() {
    rejects(
        "fn f(mut a: Vec[Int], b: Vec[Int]):\n    return\nfn main():\n    var v = [0]\n    f(v,v)\n",
        "Conflicting",
    );
}
#[test]
fn receiver_inference_propagates_through_calls() {
    let a = valid(EXAMPLE);
    for (method, mode) in [("add", RefMut), ("next", RefMut), ("read", Ref)] {
        let m = a
            .instances
            .values()
            .find(|f| f.receiver && f.symbol.ends_with(method))
            .unwrap();
        assert_eq!(m.params[0].0, mode);
    }
    rejects(
        "struct S:\n    x: Int\nimpl S:\n    fn bad(ref self):\n        self.x = 2\n",
        "immutable",
    );
}
#[test]
fn named_call_keeps_evaluation_order_and_folds_constants() {
    let a = valid(EXAMPLE);
    let main = &a.instances["main"];
    assert!(main.plans.values().any(|p| p.slots == [1, 0, 2]));
    assert!(
        main.plans
            .values()
            .any(|p| p.defaults == [(1, velo_sema::ConstValue::Int(2))])
    );
}
#[test]
fn wrong_arguments_fail_at_the_call() {
    let f = "fn f(x:Int, y:Bool=false):\n    return\nfn main():\n";
    for (args, msg) in [
        ("1, x: 2", "Duplicate"),
        ("q: 2", "Unknown"),
        ("y: true", "arguments"),
        ("x: true", "Type mismatch"),
        ("x: 1, true", "Positional"),
    ] {
        rejects(&format!("{f}    f({args})\n"), msg);
    }
}
#[test]
fn invalid_defaults_fail_even_with_no_calls() {
    let a = check("fn bad(x: Int = false):\n    return\n");
    assert!(!a.diagnostics.is_empty());
    rejects("fn bad(x:Int=1, y:Int):\n    return\n", "Required");
    rejects("fn bad(mut x: Int=1):\n    return\n", "default");
}
#[test]
fn static_captures_only_pass_used_declarations() {
    let a = valid(EXAMPLE);
    let tick = a
        .instances
        .values()
        .find(|f| f.symbol.ends_with("_tick"))
        .unwrap();
    assert_eq!(tick.params, [(RefMut, Ty::Int)]);
    assert_eq!(tick.locals[0].name.text, "calls");
    let sum = a
        .instances
        .values()
        .find(|f| f.symbol.ends_with("_sum"))
        .unwrap();
    assert_eq!(
        sum.params,
        [(Value, Ty::Int), (Value, Ty::Int), (Ref, Ty::Int)]
    );
    assert_eq!(sum.locals[2].name.text, "base");
    assert!(
        sum.plans
            .values()
            .any(|p| p.captures == [sum.locals[2].name.span.start])
    );
}
#[test]
fn shadowed_outer_variable_is_not_captured() {
    let a = valid(
        "fn main():\n    x = 1\n    fn get(x:Bool) -> Bool:\n        return x\n    print(get(true))\n",
    );
    let f = a
        .instances
        .values()
        .find(|f| f.symbol.ends_with("_get"))
        .unwrap();
    assert_eq!(f.params, [(Value, Ty::Bool)]);
}
#[test]
fn local_function_does_not_inherit_control_flow_or_mutability() {
    rejects(
        "fn main():\n    loop:\n        fn f():\n            break\n        break\n",
        "break",
    );
    rejects(
        "fn main():\n    x = 1\n    fn f():\n        x = 2\n",
        "immutable",
    );
}
#[test]
fn local_scope_cannot_leak() {
    rejects(
        "fn main():\n    if true:\n        fn inner():\n            return\n    inner()\n",
        "inner",
    );
}
