use velo_ast::Borrow;
use velo_sema::{Analysis, Ty, analyze};

fn check(src: &str) -> Analysis {
    let m = velo_parser::parse(src).unwrap_or_else(|d| panic!("{src}\n{d:?}"));
    analyze(&m)
}
fn ok(src: &str) -> Analysis {
    let result = check(src);
    assert!(
        result.diagnostics.is_empty(),
        "{src}\n{:?}",
        result.diagnostics
    );
    result
}
fn reject(src: &str, text: &str) {
    let a = check(src);
    let d = a
        .diagnostics
        .iter()
        .find(|d| d.message.contains(text))
        .unwrap_or_else(|| panic!("expected {text} in {src}\n{:?}", a.diagnostics));
    assert!(d.message.contains(" / ") && d.help.contains(" / "), "{d:?}");
    assert!(
        src.get(d.span.clone()).is_some_and(|s| !s.is_empty()),
        "{d:?}"
    );
}

#[test]
fn extern_abi_keeps_width_and_host_types() {
    let a = ok(r#"
extern "C" fn scale(a: f32, b: i32, c: u16, d: usize) -> f32
fn main():
    unsafe:
        let x: Float = scale(3.0, -7, 64, 10)
"#);
    let f = &a.instances["scale"];
    assert_eq!(f.external.as_deref(), Some("$c:scale"));
    assert_eq!(
        f.c_abi.as_ref().unwrap(),
        &["f32", "i32", "u16", "i64", "f32"]
    );
    assert_eq!(f.params[0].1, Ty::Float);
    assert_eq!(f.params[1].1, Ty::Int);
    assert_eq!(f.params[2].1, Ty::UInt);
    assert!(a.instances["main"].c_abi.is_none());
}

#[test]
fn all_scalar_widths_are_preserved_in_declaration_order() {
    let a = ok(r#"
@repr(C)
struct Fields:
    a: i8
    b: u8
    c: i16
    d: u16
    e: i32
    f: u32
    g: Int
    h: UInt
    i: f32
    j: Float
    k: Char
    l: Bool
    m: isize
    n: usize
"#);
    let d = &a.layouts["Fields"];
    assert!(d.repr_c);
    assert_eq!(
        d.c_fields,
        [
            "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "f32", "f64", "char", "bool",
            "i64", "i64"
        ]
    );
}

#[test]
fn structs_and_fieldless_enums_preserve_layout_and_borrow_modes() {
    let a = ok(r#"
@repr(C) enum Mode:
    Zed
    Alpha
@repr(C)
struct Point:
    x: f64
    y: f32
@repr(C)
struct State:
    point: Point
    mode: Mode
extern "C" fn translate(src: Point, ref delta: Point, mut dst: State) -> void
fn main():
    let pt = Point(5.0, 3.5)
    var dst = State(pt, Mode.Alpha)
    unsafe:
        translate(pt, ref pt, dst)
"#);
    assert_eq!(a.layouts["Mode"].c_variants, ["Zed", "Alpha"]);
    assert_eq!(a.layouts["State"].c_fields, ["Point", "Mode"]);
    let f = &a.instances["translate"];
    assert_eq!(
        f.c_abi.as_ref().unwrap(),
        &["Point", "Point", "State", "Unit"]
    );
    assert_eq!(f.params[0].0, Borrow::Value);
    assert_eq!(f.params[1].0, Borrow::Ref);
    assert_eq!(f.params[2].0, Borrow::RefMut);
}

#[test]
fn unsafe_does_not_leak_into_following_statements_or_deferred_functions() {
    for body in [
        "    abs(-3)",
        "    unsafe:\n        abs(-3)\n    abs(1)",
        "    unsafe:\n        let f = lambda (x: Int) => abs(x)",
        "    unsafe:\n        fn wrap(x: Int) -> Int:\n            return abs(x)\n        wrap(1)",
    ] {
        reject(
            &format!("extern \"C\" fn abs(x: i32) -> i32\nfn main():\n{body}\n"),
            "requires an unsafe block",
        );
    }
    ok(
        "extern \"C\" fn abs(x: i32) -> i32\nfn wrap(x: Int) -> Int:\n    unsafe:\n        return abs(x)\n",
    );
}

#[test]
fn function_values_cannot_launder_unsafe_calls() {
    for statement in ["let a = abs", "let fs = [abs]", "invoke(abs)"] {
        reject(
            &format!(
                "extern \"C\" fn abs(x: i32) -> i32\nfn invoke(f: fn(Int) -> Int):\n    f(5)\nfn main():\n    unsafe:\n        {statement}"
            ),
            "Unsafe function cannot be used as a value",
        );
    }
}

#[test]
fn c_layout_rejects_managed_data_payloads_generics_and_destructors() {
    for ty in [
        "String",
        "Vec[Int]",
        "fn(Int) -> Int",
        "Value",
        "ref[arena] Value",
    ] {
        reject(
            &format!("struct Value:\n    x: Int\n@repr(C)\nstruct Data:\n    data: {ty}"),
            "Invalid @repr(C) field",
        );
    }
    reject("@repr(C)\nenum Message:\n    Text(String)", "fieldless");
    reject(
        "@repr(C)\nstruct Generic[T]:\n    value: T",
        "Invalid @repr(C) type",
    );
    reject(
        "@repr(C)\nstruct Token:\n    tag: i32\nimpl Token:\n    fn __drop__(mut self):\n        return",
        "Invalid @repr(C) type",
    );
}

#[test]
fn c_declarations_reject_nonportable_abi() {
    for ty in [
        "String",
        "Vec[Int]",
        "Plain",
        "ref Int",
        "fn(Int) -> Int",
        "Unit",
        "Int = 1",
    ] {
        reject(
            &format!("struct Plain:\n    x: Int\nextern \"C\" fn load(data: {ty})"),
            "Invalid C ABI parameter",
        );
    }
    for ty in ["String", "Vec[Int]", "ref Int", "fn() -> Int"] {
        reject(
            &format!("extern \"C\" fn load() -> {ty}"),
            "Invalid C ABI result",
        );
    }
    reject("extern \"C\" fn load[T](x: T)", "Invalid extern");
    reject("extern \"C\" fn main()", "Invalid extern");
    reject(
        "@extern(\"velo_std_hidden\")\nfn hidden()",
        "External bindings",
    );
}

#[test]
fn repr_c_header_flags_survive_definition_pairing() {
    let src =
        "@repr(C) struct Point\nstruct Point:\n    x: i32\nextern \"C\" fn translate(p: Point)\n";
    let merged = analyze(&velo_parser::parse_header(src).unwrap());
    assert!(merged.diagnostics.is_empty(), "{:?}", merged.diagnostics);
    assert_eq!(merged.layouts["Point"].c_fields, ["i32"]);
}

#[test]
fn raw_handles_remain_opaque_and_string_arguments_are_borrowed_by_c() {
    let a = ok(r#"
from std.ffi import CStr, CString, Ptr, DynLib
extern "C" fn find(s: CStr, n: i32) -> Ptr
extern "C" fn count(s: CString) -> usize
fn main():
    let s = CString.new("abc")
    let v = s.as_c_str()
    let z = Ptr.null()
    unsafe:
        let lib = DynLib.open("native")
        let symbol = lib.symbol("find")
        let result = find(v, 98)
        let found = CStr.from_ptr(result)
        let n = count(s)
"#);
    assert_eq!(
        a.instances["find"].c_abi.as_ref().unwrap(),
        &["std.ffi.CStr", "i32", "std.ffi.Ptr"]
    );
    assert_eq!(
        a.instances["count"].c_abi.as_ref().unwrap(),
        &["std.ffi.CString", "i64"]
    );
}

#[test]
fn dynamic_lookup_and_foreign_dereference_are_also_unsafe() {
    for expr in [
        "std.ffi.DynLib.open(\"native\")",
        "lib.symbol(\"f\")",
        "std.ffi.Ptr.from_address(5)",
        "std.ffi.CStr.from_ptr(std.ffi.Ptr.null())",
    ] {
        reject(
            &format!("fn test_ffi(lib: std.ffi.DynLib):\n    {expr}"),
            "requires an unsafe block",
        );
    }
    reject(
        "from std.ffi import DynLib as Library\nfn f():\n    Library.open(\"none\")",
        "requires an unsafe block",
    );
    reject(
        "extern \"C\" fn f() -> std.ffi.CStr",
        "Invalid C ABI result",
    );
    reject(
        "extern \"C\" fn f(lib: std.ffi.DynLib)",
        "Invalid C ABI parameter",
    );
    reject(
        "@repr(C) struct A:\n    ptr: std.ffi.Ptr",
        "Invalid @repr(C) field",
    );
}

#[test]
fn package_paths_import_aliases_and_shadowing_resolve_before_unsafe_checks() {
    let source = "pub extern \"C\" fn native_abs(x: i32) -> i32\n";
    for (statement, expected) in [
        ("math.native_abs(-2)", Some("requires an unsafe block")),
        ("magnitude(3)", Some("requires an unsafe block")),
        (
            "let f = math.native_abs",
            Some("Unsafe function cannot be used as a value"),
        ),
        ("unsafe:\n        magnitude(-5)", None),
        (
            "let magnitude = lambda (x: Int) => x\n    magnitude(2)",
            None,
        ),
    ] {
        let root = format!(
            "mod math\nfrom math import native_abs as magnitude\nfn main():\n    {statement}\n"
        );
        let module = velo_parser::parse(&format!("{root}{source}")).unwrap();
        let analysis =
            velo_sema::analyze_package(&module, &[(0, String::new()), (root.len(), "math".into())]);
        match expected {
            None => assert!(
                analysis.diagnostics.is_empty(),
                "{:?}",
                analysis.diagnostics
            ),
            Some(text) => assert!(
                analysis
                    .diagnostics
                    .iter()
                    .any(|d| d.message.contains(text) && d.span.start < root.len()),
                "{:?}",
                analysis.diagnostics
            ),
        }
    }
}
