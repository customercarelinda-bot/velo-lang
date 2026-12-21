//! 从真实源码经过解析和公开分析入口，检查跨阶段容易丢失的约束。

use velo_sema::{Analysis, Ty, analyze, analyze_package};

fn check(source: &str) -> Analysis {
    analyze(&velo_parser::parse(source).unwrap())
}

fn package(root: &str, child: &str) -> Analysis {
    let mut source = format!("mod pkg\n{root}\n");
    let modules = [(0, String::new()), (source.len(), "pkg".into())];
    source.push_str(child);
    analyze_package(&velo_parser::parse(&source).unwrap(), &modules)
}

fn valid(analysis: Analysis) -> Analysis {
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    analysis
}

fn reject(source: &str) {
    let diagnostics = check(source).diagnostics;
    assert!(
        !diagnostics.is_empty(),
        "unexpected acceptance of\n{source}"
    );
    for d in diagnostics {
        assert!(
            source.get(d.span.clone()).is_some(),
            "invalid byte span {d:?}"
        );
        assert!(d.message.contains(" / ") && d.help.contains(" / "), "{d:?}");
    }
}

#[test]
fn shadowing_starts_after_the_initializer_and_ends_at_block_exit() {
    let out = valid(package(
        r#"from pkg import fetch as obtain
fn read() -> Int:
    let obtain = obtain(1)
    if true:
        let obtain = obtain + 1
        return obtain"#,
        "pub fn fetch[T](n: T) -> T:\n    return n",
    ));
    let read = &out.instances["read"];
    assert!(read.calls.values().any(|id| id == "pkg.fetch[Int]"));
    assert_eq!(
        read.locals
            .iter()
            .filter(|l| l.name.text == "obtain")
            .count(),
        2
    );

    let source = "fn read(flag: Bool) -> Int:\n    if flag:\n        let x = 1\n    return x";
    let errors = check(source).diagnostics;
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].span.start, source.rfind('x').unwrap());
}

#[test]
fn public_type_does_not_expose_private_fields_or_its_constructor() {
    for expr in ["c.value", "Cell(5).value"] {
        let root = format!("from pkg import Cell\nfn read(c: Cell) -> Int:\n    return {expr}");
        let result = package(&root, "pub struct Cell:\n    value: Int");
        let expected = if expr == "c.value" {
            "Private field"
        } else {
            "Constructor contains private fields"
        };
        assert!(
            result
                .diagnostics
                .iter()
                .any(|e| e.message.contains(expected)),
            "{:?}",
            result.diagnostics
        );
    }
}

#[test]
fn trait_visibility_controls_implementation_method_visibility() {
    let root = "from pkg import Cell\nfn read(c: Cell) -> Int:\n    return c.get()";
    let child = r#"pub struct Cell:
    value: Int
trait Getter:
    fn get(ref self) -> Int
impl Getter for Cell:
    pub fn get(ref self) -> Int:
        return self.value"#;
    let hidden = package(root, child);
    assert!(
        !hidden.diagnostics.is_empty(),
        "a private trait leaked its method"
    );
    valid(package(
        root,
        &child
            .replace("trait Getter", "pub trait Getter")
            .replace("pub fn get", "fn get"),
    ));
}

#[test]
fn missing_or_hidden_module_calls_point_to_the_member_name() {
    for member in ["unknown", "secret"] {
        let root = format!("fn read() -> Int:\n    return pkg.{member}()");
        let out = package(&root, "fn secret() -> Int:\n    return 0");
        let expected = "mod pkg\n".len() + root.find(member).unwrap();
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.span == (expected..expected + member.len()))
        );
    }
}

#[test]
fn user_type_names_do_not_supply_builtin_type_arguments() {
    for (name, function) in [
        ("Vec", "fn f(a: Vec) -> Int:\n    return a[0]"),
        ("Map", "fn f(a: Map):\n    let item = a[0]"),
        ("Slice", "fn f(a: Slice) -> Int:\n    return a[0]"),
        (
            "Iterator",
            "fn f(a: Iterator):\n    for x in a:\n        print(x)",
        ),
        (
            "Future",
            "async fn f(a: Future) -> Int:\n    return await a",
        ),
        ("Task", "async fn f(a: Task) -> Int:\n    return await a"),
        ("Option", "fn f(a: Option) -> Option:\n    return a?"),
        ("Result", "fn f(a: Result) -> Result:\n    return a?"),
    ] {
        reject(&format!("struct {name}:\n    n: Int\n{function}"));
    }
}

#[test]
fn transitive_instantiation_deduplicates_aliases_and_function_values() {
    let result = valid(check(
        r#"fn id[T](x: T) -> T:
    return x
fn relay[T](x: T) -> T:
    return id(x)
fn use():
    let a = relay(1)
    let b = relay[i64](2)
    let c = relay("s")
    let fn_id: fn(Int) -> Int = id
    print(fn_id(3))"#,
    ));
    assert_eq!(result.instances.len(), 5);
    for ty in [Ty::Int, Ty::String] {
        let symbol = format!("id[{ty}]");
        let relay = &result.instances[&format!("relay[{ty}]")];
        assert!(relay.calls.values().any(|target| *target == symbol));
        assert_eq!(result.instances[&symbol].result, ty);
    }
}

#[test]
fn use_of_a_vector_backpropagates_into_a_generic_structure_layout() {
    let out = valid(check(
        r#"struct Cell[T]:
    value: T
fn read() -> Int:
    let answers = Vec.new()
    let c = Cell(answers)
    answers.push(42)
    return c.value[0]"#,
    ));
    let vector = Ty::Named("Vec".into(), vec![Ty::Int]);
    assert_eq!(
        out.layouts["Cell[Vec[Int]]"].fields,
        [("value".into(), vector)]
    );
    assert!(out.instances["read"].expressions.values().all(Ty::concrete));
    reject("fn read():\n    let answers = Vec.new()");
}

#[test]
fn expected_result_and_lambda_unify_with_the_same_type_parameter() {
    let out = valid(check(
        r#"fn apply[T](f: fn(T) -> T, x: T) -> T:
    return f(x)
fn read() -> Int:
    return apply(lambda (n) => n + 1, 41)"#,
    ));
    assert_eq!(out.instances["apply[Int]"].result, Ty::Int);
    reject("fn read():\n    let f: fn(Int) -> Int = lambda (n) => \"wrong\"");
}

#[test]
fn integer_literal_uses_an_unsigned_operand_on_either_side() {
    valid(check(
        "fn within(size: UInt) -> Bool:\n    return 0 < size and size < 10",
    ));
    reject("fn within(size: UInt, n: Int) -> Bool:\n    return n < size");
}

#[test]
fn generic_trait_call_binds_a_concrete_method_and_receiver() {
    let out = valid(check(
        r#"trait Getter[T]:
    fn get(ref self) -> T
struct Cell[T]:
    value: T
impl[T] Getter[T] for Cell[T]:
    fn get(ref self) -> T:
        return self.value
fn read[C](ref c: C) -> Int where C: Getter[Int]:
    return c.get()
fn use() -> Int:
    let c = Cell(5)
    return read(ref c)"#,
    ));
    let read = &out.instances["read[Cell[Int]]"];
    let target = read.calls.values().next().unwrap();
    let method = &out.instances[target];
    assert_eq!(method.params[0].1, Ty::Named("Cell".into(), vec![Ty::Int]));
    assert_eq!(method.result, Ty::Int);
}

#[test]
fn two_matching_traits_are_ambiguous_until_an_inherent_method_exists() {
    let source = r#"struct Cell:
    value: Int
trait Getter:
    fn get(ref self) -> Int
trait Reader:
    fn get(ref self) -> Int
impl Getter for Cell:
    fn get(ref self) -> Int:
        return self.value
impl Reader for Cell:
    fn get(ref self) -> Int:
        return 0
fn read(c: Cell) -> Int:
    return c.get()"#;
    let errors = check(source).diagnostics;
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("Ambiguous method"))
    );
    let inherent = "\nimpl Cell:\n    fn get(ref self) -> Int:\n        return 1";
    let out = valid(check(&format!("{source}{inherent}")));
    assert!(
        out.instances["read"]
            .calls
            .values()
            .any(|c| c == "Cell.get")
    );
}

#[test]
fn a_mutable_receiver_and_exclusive_arguments_need_writable_storage() {
    let code = r#"struct Counter:
    value: Int
impl Counter:
    fn inc(ref var self):
        self.value = self.value + 1
fn read():
    let c = Counter(1)
    c.inc()"#;
    reject(code);
    valid(check(&code.replace("let c", "var c")));
    reject(
        "fn add(ref var a: Int, ref b: Int):\n    a = a + b\nfn read():\n    var n = 1\n    add(ref var n, ref n)",
    );
}

#[test]
fn guard_is_not_an_unconditional_case_for_a_nested_pattern() {
    let code = r#"fn inspect(n: Option[Bool]) -> Int:
    match n:
        case Some(true):
            return 1
        case Some(false):
            return 0
        case none:
            return -1"#;
    valid(check(code));
    reject(&code.replace("case Some(true):", "case Some(true) if false:"));
}

#[test]
fn propagated_error_makes_the_catch_fallthrough_reachable() {
    let code = r#"fn read(value: Result[Int, String]) -> Int:
    try:
        return value?
    catch err:
        return 0"#;
    valid(check(code));
    reject(&code.replace("return 0", "print(err)"));
}

#[test]
fn reinitialization_must_not_read_the_moved_value_on_the_right() {
    let code =
        "fn read() -> Int:\n    var n = 5\n    let old = move n\n    n = 4\n    return old + n";
    valid(check(code));
    reject(&code.replace("n = 4", "n = n + 1"));
}

#[test]
fn moving_a_future_into_a_binding_consumes_the_original() {
    let code = r#"async fn work() -> Int:
    return 1
async fn read() -> Int:
    let a = work()
    let b = a
    return await b"#;
    valid(check(code));
    reject(&code.replace("return await b", "let x = await a\n    return await b"));
}

#[test]
fn a_returning_branch_cannot_move_a_future_on_the_fallthrough_path() {
    let code = r#"async fn work() -> Int:
    return 1
async fn read(flag: Bool) -> Int:
    let pending = work()
    if flag:
        return await pending
    return await pending"#;
    valid(check(code));
    reject(&code.replace(
        "if flag:\n        return await",
        "if flag:\n        let used = await",
    ));
}

#[test]
fn mutable_slice_binding_does_not_allow_mutating_its_elements() {
    reject("fn read():\n    var items = [0, 1]\n    var part = items[:]\n    part[0] = 2");
}

#[test]
fn vector_can_grow_only_after_the_last_use_of_its_slice() {
    let code = r#"fn read() -> Int:
    var items = [0, 1]
    let part = items[:]
    let first = part[0]
    items.push(2)
    return first"#;
    valid(check(code));
    reject(&code.replace("return first", "return part[0]"));
}

#[test]
fn reassigning_a_slice_releases_the_original_owner() {
    let code = r#"fn read() -> Int:
    var a = [1]
    var b = [2]
    var part = a[:]
    part = b[:]
    a.push(3)
    return part[0]"#;
    valid(check(code));
    reject(&code.replace("a.push(3)", "b.push(3)"));
}
