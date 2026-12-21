use super::*;

#[test]
fn scanner_fixed_counts_infer_a_scalar_or_a_tuple() {
    let analysis = valid(
        r#"from std.io import FastScanner, FastWriter
const N: Int = 4
fn main():
    sc = FastScanner.stdin()
    out = FastWriter.stdout()
    a, b, c, d = sc.next_i64(N)
    x = sc.next_i64()
    y = sc.next_i64(1)
    pair = sc.next_i64(count: 2)
    out.writeln_i64(a + b + c + d + x + y)
    out.flush()"#,
    );
    for name in ["a", "b", "c", "d", "x", "y"] {
        assert_eq!(variable(&analysis, "main", name).ty, Ty::Int);
    }
    assert_eq!(
        variable(&analysis, "main", "pair").ty,
        Ty::tuple(vec![Ty::Int; 2])
    );
}

#[test]
fn scanner_fixed_counts_reject_dynamic_values_and_invalid_arity() {
    for n in ["0", "-1", "32769", "n"] {
        rejects(
            &format!(
                "from std.io import FastScanner\nconst n: Int = 4\nfn bad(n: Int):\n    s = FastScanner.stdin()\n    x = s.next_i64({n})"
            ),
            "compile-time count",
        );
    }
    rejects(
        "from std.io import FastScanner\nfn main():\n    s = FastScanner.stdin()\n    a, b = s.next_i64(3)",
        "Cannot unpack",
    );
}

#[test]
fn simd_signatures_infer_lane_and_buffer_types() {
    let a = valid(
        r#"from std.simd import f64x4
fn total[const N: usize](x: Array[Float, N]) -> Float:
    return f64x4.load_aligned(x, index: 0).reduce_sum()
fn main():
    var v = [1.0, 2.0, 3.0, 4.0]
    var a: Array[Float, 4] = [0] * 4
    let one = f64x4.splat(1.0)
    let x = f64x4.load(v) * one
    let y = x.fma(one, x) + x
    y.store_aligned(a)
    print(total(a))"#,
    );
    assert_eq!(variable(&a, "main", "x").ty.to_string(), "std.simd.f64x4");
    assert_eq!(variable(&a, "main", "y").placement, Placement::Stack);
}

#[test]
fn simd_rejects_confused_storage_and_forged_intrinsics() {
    for input in ["[1,2,3,4]", "[\"a\", \"b\"]", "42", "true"] {
        rejects(
            &format!("from std.simd import f64x4\nfn main():\n    let x = f64x4.load({input})"),
            "SIMD buffer",
        );
    }
    rejects(
        "from std.simd import f64x4\nfn bad(a: Vec[Int]):\n    f64x4.splat(1.0).store(a)",
        "SIMD buffer",
    );
    rejects(
        "from std.simd import i32x8, f32x8\nfn main():\n    let x = i32x8.splat(1) + f32x8.splat(1.0)",
        "mismatch",
    );
    rejects(
        "struct Fake:\n    n: Int\nimpl Fake:\n    @intrinsic\n    pub fn splat(x: Int) -> Self",
        "restricted",
    );
    rejects(
        "from std.simd import f64x4\nfn main():\n    let x = f64x4([1,2,3,4])",
        "private",
    );
}

#[test]
fn simd_buffer_constraints_survive_generic_specialization() {
    let read = "from std.simd import f64x4\nfn read[T](xs: Vec[T]) -> Float:\n    return f64x4.load(xs).reduce_sum()";
    valid(&format!(
        "{read}\nfn main():\n    print(read([1.0,2.0,3.0,4.0]))"
    ));
    rejects(
        &format!("{read}\nfn main():\n    print(read([1,2,3,4]))"),
        "SIMD buffer",
    );
    rejects(
        "from std.simd import f64x4\nfn read_only(xs: Vec[Float]):\n    f64x4.splat(5.0).store(xs)",
        "immutable binding",
    );
    rejects(
        "from std.simd import f64x4\nfn main():\n    let x = [f64x4.splat(1.0)]",
        "Stack array cannot escape",
    );
}

fn analyze_text(source: &str) -> Analysis {
    let module = velo_parser::parse(source).unwrap_or_else(|d| panic!("syntax: {d:?} in {source}"));
    analyze(&module)
}

#[test]
fn qualified_std_sources_and_private_ffi_are_checked_from_the_library_api() {
    let a = valid("fn main():\n    print(std.math.gcd(18, 12))");
    assert!(a.instances.contains_key("std.math.gcd"));
    assert!(!a.instances.contains_key("std.io.read_line"));
    rejects(
        "@extern(\"velo_std_tcp_recv_bytes\")\nfn forged(n: Int) -> String",
        "external bindings",
    );
    rejects(
        "@test\nfn invalid(x: Int):\n    print(x)",
        "entry signature",
    );
    rejects(
        "import std.math\nfn main():\n    print(math.mul_mod(3,4,5))",
        "private",
    );
}

#[test]
fn standard_handles_never_use_user_record_layouts() {
    rejects(
        "import std.io\nstruct FastScanner:\n    value: Int\nfn main():\n    let x=io.FastScanner.from_string(\"12\")\n    print(x.value)",
        "Unknown field",
    );
    rejects("fn unknown(value: Json):\n    return", "Undefined name");
    let a = valid(
        "import std.json\npub struct Json:\n    x: Int\nfn main():\n    let x = json.object()\n    let y = x\n    print(x is y)",
    );
    assert_eq!(
        variable(&a, "main", "x").ty,
        Ty::Named("std.json.Json".into(), vec![])
    );
    assert_eq!(a.layouts["Json"].fields.len(), 1);
    assert!(a.layouts["std.json.Json"].fields.is_empty());
}

#[test]
fn table_decoders_reject_handles_and_non_records_at_the_user_call() {
    for (module, call) in [
        ("csv", "csv.read_as[Row](\"rows.csv\")"),
        ("excel", "excel.read_sheet_as[Row](\"rows.xlsx\", \"Data\")"),
    ] {
        let source = format!(
            "import std.{module}\nstruct Row:\n    skills: Vec[Int]\nfn main():\n    data = {call}\n"
        );
        let a = analyze_text(&source);
        let error = a
            .diagnostics
            .iter()
            .find(|d| d.message.contains("Row.skills"))
            .unwrap_or_else(|| panic!("{:?}", a.diagnostics));
        assert_eq!(source.get(error.span.clone()), Some(call));
        for language in [Language::Chinese, Language::English] {
            let message = language.select(&error.message);
            assert!(message.contains("Row.skills") && message.contains("Vec[Int]"));
        }
    }
    rejects(
        "import std.csv\nfn main():\n    rows = csv.read_as[String](\"a.csv\")",
        "Expected a data struct",
    );
    rejects(
        "from std.img import Image\nimport std.csv\nstruct Sprite:\n    icon: Image\nfn main():\n    rows = csv.read_as[Sprite](\"a.csv\")",
        "Unsupported table field",
    );
}

#[test]
fn data_file_handles_do_not_collide_with_local_records() {
    let a = valid(
        r#"import std.csv
import std.img
import std.pdf
struct Image:
    id: Int
struct Table:
    id: Int
struct PdfDoc:
    id: Int
fn main():
    art = img.Image.new(1, 1, 0)
    data = csv.read("a.csv")
    doc = pdf.PdfDoc.new()
    print(data.len())"#,
    );
    for (local, name) in [
        ("art", "std.img.Image"),
        ("data", "std.csv.Table"),
        ("doc", "std.pdf.PdfDoc"),
    ] {
        assert_eq!(
            variable(&a, "main", local).ty,
            Ty::Named(name.into(), vec![])
        );
        assert!(a.layouts[name].fields.is_empty());
    }
}

#[test]
fn strings_and_comments_do_not_import_modules() {
    let a = valid("fn main():\n    # std.json\n    print(\"std.regex\")");
    assert_eq!(a.instances.len(), 1);
    valid("import std.str\nfn main():\n    let value: str = \" hi \"\n    print(value.trim())");
    rejects("fn f(x: std.str):\n    return", "type");
}

fn valid(source: &str) -> Analysis {
    let a = analyze_text(source);
    assert!(a.diagnostics.is_empty(), "{source}\n{:#?}", a.diagnostics);
    a
}

fn rejects(source: &str, message: &str) {
    let a = analyze_text(source);
    assert!(
        a.diagnostics
            .iter()
            .any(|d| d.message.to_lowercase().contains(&message.to_lowercase())),
        "expected {message} in {source}\n{:#?}",
        a.diagnostics
    );
    for d in a.diagnostics {
        assert!(!d.help.is_empty() && source.get(d.span).is_some());
    }
}

fn variable<'a>(a: &'a Analysis, func: &str, var: &str) -> &'a Local {
    a.instances[func]
        .locals
        .iter()
        .find(|l| l.name.text == var)
        .unwrap()
}

#[test]
fn later_operations_constrain_empty_containers() {
    let a = valid(
        "fn main():\n    let arr = Vec.new()\n    arr.push(42)\n    let map = Map.new()\n    map.insert(\"pi\", 3.14)\n",
    );
    assert_eq!(variable(&a, "main", "arr").ty, named("Vec", vec![Ty::Int]));
    assert_eq!(
        variable(&a, "main", "map").ty,
        named("Map", vec![Ty::String, Ty::Float])
    );
    assert_eq!(variable(&a, "main", "arr").placement, Placement::Stack);
    assert!(
        a.instances["main"]
            .calls
            .values()
            .any(|target| target == "Vec.new[Int]")
    );
}

#[test]
fn aliases_and_expected_result_propagate_backwards() {
    let a = valid("fn f() -> Vec[u64]:\n    let a = []\n    let b = a\n    return b\n");
    for n in ["a", "b"] {
        assert_eq!(variable(&a, "f", n).ty, named("Vec", vec![Ty::UInt]));
        assert_eq!(variable(&a, "f", n).placement, Placement::Escapes);
    }
}

#[test]
fn mismatch_points_to_bad_argument_after_multibyte_text() {
    let src = "fn main():\n    let a = Vec.new()\n    a.push(42)\n    a.push(\"错\")\n";
    let a = analyze_text(src);
    assert_eq!(a.diagnostics.len(), 1);
    let d = &a.diagnostics[0];
    assert_eq!(&src[d.span.clone()], "\"错\"");
    assert!(d.message.contains("expected Int, found String"));
}

#[test]
fn numeric_limits_and_context() {
    valid(
        "fn f() -> i64:\n    let hi: u64 = 18_446_744_073_709_551_615\n    return -9223372036854775808",
    );
    rejects("fn f():\n    let x = 9223372036854775808", "out of range");
    rejects("fn f():\n    let x: f64 = 3", "mismatch");
}

#[test]
fn cannot_guess_element_type() {
    for init in ["none", "[]", "Vec.new()", "Map.new()"] {
        rejects(&format!("fn f():\n    let x = {init}"), "cannot infer");
    }
}

#[test]
fn occurs_check_rejects_self_embedding() {
    rejects(
        "fn f():\n    let xs = Vec.new()\n    xs.push(xs)",
        "mismatch",
    );
}

#[test]
fn lexical_shadowing_and_initializer_order() {
    valid(
        "const X: Int = 2\nfn f(a: Int) -> Int:\n    var x = X\n    if true:\n        let x = x + a\n        print(x)\n    x = 9\n    return x",
    );
    rejects("fn f():\n    let x = x", "undefined");
    rejects(
        "fn f():\n    if true:\n        let hidden = true\n    print(hidden)",
        "undefined",
    );
    rejects("fn f(x: Int):\n    let x = false", "duplicate");
}

#[test]
fn cannot_reassign_let_or_constants() {
    rejects("fn f():\n    let a = 1\n    a = 2", "immutable");
    rejects("const A: i64 = 1\nfn f():\n    A = 3", "immutable");
    rejects("fn f():\n    let xs = [1]\n    xs[0] = 9", "immutable");
    valid("fn f():\n    var xs = [1]\n    xs[0] = 9");
}

#[test]
fn borrow_modes_and_conflicts() {
    let decl = "fn replace(ref var a: Int, ref b: Int):\n    a = b\nfn main():\n    var x = 1\n    let y = 2\n";
    valid(&format!("{decl}    replace(ref var x, ref y)"));
    rejects(
        &format!("{decl}    replace(ref var x, ref x)"),
        "conflicting",
    );
    rejects(&format!("{decl}    replace(x, ref y)"), "borrow mode");
    rejects("fn f(ref v: Vec[Int]):\n    v.push(2)", "immutable");
}

#[test]
fn contextual_lambda_and_indirect_index_call() {
    valid(
        "fn use(f: fn(Int) -> Int) -> Int:\n    return f(3)\nfn double(n: Int) -> Int:\n    return n * 2\nfn main():\n    let a = use(lambda (n) => n + 1)\n    let fs = [double]\n    let i = 0\n    let b: Int = fs[i](a)",
    );
}

#[test]
fn type_aliases_expand_but_cycles_fail() {
    valid("type List[T] = Vec[T]\nfn f() -> List[str]:\n    return Vec.new[String]()");
    rejects("type A = B\ntype B = A", "cyclic");
}

#[test]
fn inferred_and_explicit_instances_are_canonical_and_deduplicated() {
    let a = valid(
        "fn id[T](x: T) -> T:\n    return x\nfn main():\n    let x = id(1)\n    let y = id[i64](x)\n    let z = id(\"msg\")",
    );
    assert_eq!(a.instances.len(), 3);
    assert_eq!(a.instances["id[Int]"].params, [(Borrow::Value, Ty::Int)]);
    assert_eq!(a.instances["id[String]"].result, Ty::String);
    assert_eq!(
        a.instances["id[Int]"].expressions.values().next(),
        Some(&Ty::Int)
    );
    assert!(
        a.instances
            .values()
            .flat_map(|inst| inst.expressions.values())
            .all(Ty::concrete)
    );
}

#[test]
fn nested_calls_recheck_generic_bodies() {
    let a = valid(
        "fn pair[T](x: T) -> Vec[T]:\n    return [x, x]\nfn nested[T](x: T) -> Vec[Vec[T]]:\n    return pair(pair(x))\nfn main():\n    let x = nested(1)",
    );
    assert_eq!(
        a.instances["pair[Vec[Int]]"].result.to_string(),
        "Vec[Vec[Int]]"
    );
    assert!(a.instances.contains_key("pair[Int]"));
}

#[test]
fn recursive_instances_terminate_and_polymorphic_growth_is_diagnosed() {
    let a =
        valid("fn recur[T](x: T) -> T:\n    return recur(x)\nfn f() -> Int:\n    return recur(1)");
    assert_eq!(a.instances.len(), 2);
    rejects(
        "fn grow[T](x: T):\n    grow([x])\nfn f():\n    grow(0)",
        "excessive generic",
    );
}

#[test]
fn generic_layouts_contain_concrete_field_and_variant_types() {
    let a = valid(
        "struct Box[T]:\n    value: T\nenum Maybe[T]:\n    Yes(T)\n    No\nfn main():\n    let b = Box(3)\n    let m = Maybe.Yes(b)\n    let n: Maybe[str] = Maybe.No",
    );
    assert_eq!(a.layouts["Box[Int]"].fields, [("value".into(), Ty::Int)]);
    assert_eq!(
        a.layouts["Maybe[Box[Int]]"].variants["Yes"][0].to_string(),
        "Box[Int]"
    );
    assert!(a.layouts.contains_key("Maybe[String]"));
}

#[test]
fn value_cycle_needs_indirection() {
    rejects("struct Node:\n    next: Option[Node]", "infinite size");
    valid("class Node:\n    next: Option[Node]\nstruct Tree:\n    children: Vec[Tree]");
}

#[test]
fn invalid_generic_definitions_fail_without_instantiation() {
    rejects("fn wrong[T](x: T) -> T:\n    return 1", "mismatch");
    rejects(
        "fn wrong[T](x: T):\n    print(x)",
        "does not implement Display",
    );
    rejects("fn f(xs: Vec[Int, Bool]):\n    return", "type arguments");
    rejects(
        "fn f(x: Map[Float, Int]):\n    return",
        "does not implement Hash",
    );
}

#[test]
fn trait_requires_matching_receiver_result_and_methods() {
    let header =
        "struct A:\n    x: Int\ntrait Show:\n    fn show(ref self) -> Int\nimpl Show for A:\n";
    rejects(
        &format!("{header}    fn other(ref self) -> Int:\n        return 0"),
        "missing method",
    );
    rejects(
        &format!("{header}    fn show(self) -> Int:\n        return 0"),
        "signature",
    );
    rejects(
        &format!("{header}    fn show(ref self) -> Bool:\n        return true"),
        "signature",
    );
}

#[test]
fn generic_trait_method_binds_concrete_implementation() {
    let a = valid(include_str!("../../../examples/semantics.vl"));
    let function = &a.instances["label[Sample[Int]]"];
    let selected = function.calls.values().next().unwrap();
    assert!(selected.contains("Describe") && a.instances.contains_key(selected));
    assert_eq!(a.instances[selected].params[0].1.to_string(), "Sample[Int]");
    assert_eq!(a.instances[selected].result, Ty::String);
    assert!(a.layouts.contains_key("Map[String, Float]"));
}

#[test]
fn generic_method_parameters_and_associated_function() {
    let a = valid(
        "struct Cell[T]:\n    data: T\nimpl[T] Cell[T]:\n    fn make(x: T) -> Self:\n        return Cell(x)\n    fn other[U](ref self, x: U) -> U:\n        return x\nfn main():\n    let c = Cell.make(1)\n    let ok = c.other(true)",
    );
    assert_eq!(variable(&a, "main", "c").ty.to_string(), "Cell[Int]");
    assert_eq!(variable(&a, "main", "ok").ty, Ty::Bool);
    assert!(a.instances.contains_key("Cell[T].other[Int, Bool]"));
}

#[test]
fn ref_mut_self_requires_var_and_resolves_fields() {
    let prefix = "class Counter:\n    count: Int\nimpl Counter:\n    fn bump(ref var self):\n        self.count = self.count + 1\nfn main():\n";
    valid(&format!("{prefix}    var c = Counter(0)\n    c.bump()"));
    rejects(
        &format!("{prefix}    let c = Counter(0)\n    c.bump()"),
        "immutable",
    );
}

#[test]
fn overlapping_trait_impls_are_rejected() {
    rejects(
        "struct Cell[T]:\n    v: T\ntrait Get:\n    fn get(self) -> Int\nimpl[T] Get for Cell[T]:\n    fn get(self) -> Int:\n        return 1\nimpl Get for Cell[Int]:\n    fn get(self) -> Int:\n        return self.v",
        "overlapping",
    );
}

#[test]
fn unimplemented_bound_is_rejected_at_call() {
    rejects(
        "trait Speak:\n    fn speak(self) -> str\nfn speak[T](t: T) -> str where T: Speak:\n    return t.speak()\nfn main():\n    let s = speak(2)",
        "does not implement Speak",
    );
}

#[test]
fn async_results_and_context() {
    let head = "async fn fetch() -> Int:\n    return 7\n";
    valid(&format!(
        "{head}async fn task() -> Int:\n    let handle = spawn fetch()\n    return await handle"
    ));
    rejects(
        &format!("{head}fn bad():\n    let x = await fetch()"),
        "await requires",
    );
    rejects("async fn bad():\n    let x = await 1", "async operand");
    rejects(
        &format!(
            "{head}async fn bad():\n    let f = fetch()\n    let x = await f\n    let y = await f"
        ),
        "moved",
    );
}

#[test]
fn paths_loop_controls_and_error_propagation() {
    rejects(
        "fn f(b: Bool) -> Int:\n    if b:\n        return 1",
        "not all paths",
    );
    for jump in ["break", "continue"] {
        rejects(&format!("fn f():\n    {jump}"), "loop");
    }
    valid(
        "fn f(b: Bool) -> Int:\n    loop:\n        if b:\n            return 1\n        continue",
    );
    valid("fn f(x: Result[Int, str]) -> Result[Bool, str]:\n    let n = x?\n    return Ok(n > 0)");
    rejects("fn f(x: Option[Int]) -> Int:\n    return x?", "propagation");
}

#[test]
fn escape_is_conservative_for_returns_and_captures() {
    let a = valid(
        "class Node:\n    v: Int\nfn f() -> fn() -> Int:\n    let local = Node(1)\n    let captured = Node(2)\n    return lambda () => captured.v",
    );
    assert_eq!(variable(&a, "f", "captured").placement, Placement::Escapes);
    assert_eq!(variable(&a, "f", "local").placement, Placement::Stack);
}

#[test]
fn frontend_example_is_well_typed() {
    valid(include_str!("../../../examples/frontend.vl"));
}

#[test]
fn specialization_keeps_the_trait_chosen_in_the_generic_body() {
    let a = valid(
        r#"trait Read:
    fn read(ref self) -> Int
struct Key:
    n: Int
impl Read for Key:
    fn read(ref self) -> Int:
        return self.n
impl Key:
    fn read(ref self) -> Bool:
        return true
fn get[T](x: T) -> Int where T: Read:
    return x.read()
fn main():
    let ok: Bool = Key(7).read()
    let number: Int = get(Key(5))"#,
    );
    let body = &a.instances["get[Key]"];
    assert_eq!(body.substitutions["T"], named("Key", vec![]));
    assert!(body.calls.values().any(|s| s == "<Key as Read>.read"));
    assert_eq!(a.instances["main"].calls.len(), 4);
}

#[test]
fn type_arguments_of_implemented_trait_obey_its_bounds() {
    rejects(
        "trait Show[T] where T: Display:\n    fn show(ref self) -> T\nstruct Cell:\n    n: Int\nimpl Show[Cell] for Cell:\n    fn show(ref self) -> Cell:\n        return self",
        "does not implement Display",
    );
}

#[test]
fn async_consumption_is_path_sensitive_in_match() {
    valid(
        "async fn f(p: Future[Int], flag: Bool) -> Int:\n    match flag:\n        case true:\n            return await p\n        case false:\n            print(false)\n    return await p",
    );
}

#[test]
fn spawn_checks_inputs_and_completion_type() {
    rejects(
        "class PrivateData:\n    n: Int\nasync fn worker(x: PrivateData) -> Int:\n    return x.n\nfn main():\n    let t = spawn worker(PrivateData(1))",
        "does not implement Send",
    );
    rejects(
        "class PrivateData:\n    n: Int\nasync fn worker() -> PrivateData:\n    return PrivateData(1)\nfn main():\n    let t = spawn worker()",
        "does not implement Send",
    );
}

#[test]
fn a_scalar_read_does_not_make_its_container_escape() {
    let a = valid("fn f():\n    let xs = [7]\n    print(xs[0])");
    assert_eq!(variable(&a, "f", "xs").placement, Placement::Stack);
}
