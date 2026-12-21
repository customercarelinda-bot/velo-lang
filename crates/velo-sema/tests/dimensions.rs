use velo_ast::Borrow;
use velo_sema::{Analysis, Placement, Ty};

fn checked(src: &str) -> Analysis {
    let module =
        velo_parser::parse(src).unwrap_or_else(|d| panic!("{}", d.render("dimensions.vl", src)));
    velo_sema::analyze(&module)
}

fn valid(src: &str) -> Analysis {
    let a = checked(src);
    assert!(a.diagnostics.is_empty(), "{src}\n{:?}", a.diagnostics);
    a
}

fn rejects(src: &str, message: &str) {
    let a = checked(src);
    assert!(
        a.diagnostics
            .iter()
            .any(|d| d.message.contains(message) && !d.help.is_empty() && !d.span.is_empty()),
        "{src}\nexpected {message}, got {:?}",
        a.diagnostics
    );
}

#[test]
fn parse_and_preserve_const_kind_and_arithmetic_span() {
    use velo_ast::{ItemKind, TypeKind};
    let src = "struct Buffer[T, const N: usize]:\n    data: Array[T, N * 2]\n";
    let module = velo_parser::parse(src).unwrap();
    let ItemKind::Struct { header, fields } = &module.items[0].kind else {
        panic!()
    };
    assert!(!header.generics[0].is_const);
    assert!(header.generics[1].is_const);
    let TypeKind::Named { args, .. } = &fields[0].ty.kind else {
        panic!()
    };
    assert!(matches!(args[1].kind, TypeKind::Const(_)));
    assert_eq!(&src[args[1].span.clone()], "N * 2");
    assert!(velo_parser::parse("fn bad[const N: Int]():\n    return\n").is_err());
}

#[test]
fn inferred_and_explicit_array_parameters_share_exact_instance() {
    let a = valid(
        r#"
fn count[T, const N: usize](items: Array[T, N]) -> Int:
    return N + items.len()

fn main():
    let xs: FixedVec[Int, 3] = [1, 2, 3]
    count(xs)
    count[Int, 3](xs)
    count([1, 2])
"#,
    );
    assert_eq!(a.instances.len(), 3);
    let f = &a.instances["count[Int, 3]"];
    assert_eq!(f.args, [Ty::Int, Ty::Const(3)]);
    assert_eq!(f.params[0].0, Borrow::Ref);
    assert_eq!(f.params[0].1.to_string(), "Array[Int, 3]");
    assert_eq!(a.instances["main"].locals[0].placement, Placement::Stack);
    assert!(a.instances.contains_key("count[Int, 2]"));
}

#[test]
fn expressions_substitute_before_result_and_layout_checks() {
    let a = valid(
        r#"
struct Grid[T, const R: usize, const C: usize]:
    data: Array[T, R * C]

fn zeros[const N: usize]() -> Grid[Int, N, COLS]:
    return Grid[Int, N, COLS]([0] * (N * COLS))

const COLS: usize = 2 + 1
fn main():
    let grid: Grid[Int, 4, 3] = zeros[COLS + 1]()
"#,
    );
    let grid = &a.layouts["Grid[Int, 4, 3]"];
    assert_eq!(grid.fields[0].1.to_string(), "Array[Int, 12]");
    assert!(a.instances.contains_key("zeros[4]"));
}

const MATRIX: &str = r#"
struct Matrix[T, const R: usize, const C: usize]:
    data: Array[Array[T, C], R]

impl[T, const M: usize, const K: usize] Matrix[T, M, K]:
    fn __mul__[const N: usize](self, rhs: Matrix[T, K, N]) -> Matrix[T, M, N]:
        var out: Array[Array[T, N], M] = [[0] * N] * M
        for i in 0..M:
            for j in 0..N:
                for k in 0..K:
                    out[i][j] = out[i][j] + self.data[i][k] * rhs.data[k][j]
        return Matrix[T, M, N](out)
"#;

#[test]
fn matrix_product_unifies_shared_inner_dimension_and_infers_outer() {
    let a = valid(&format!(
        "{MATRIX}\n{}",
        r#"
fn main():
    let a = Matrix[Int, 2, 3]([[1, 2, 3], [4, 5, 6]])
    let b = Matrix[Int, 3, 1]([[10], [20], [30]])
    let c = a * b
"#
    ));
    let product = &a.instances["main"].locals[2].ty;
    assert_eq!(product.to_string(), "Matrix[Int, 2, 1]");
    assert_eq!(
        a.layouts[&product.to_string()].fields[0].1.to_string(),
        "Array[Array[Int, 1], 2]"
    );
    let mul = a
        .instances
        .values()
        .find(|f| f.symbol.contains("__mul__"))
        .unwrap();
    assert_eq!(
        mul.args,
        [Ty::Int, Ty::Const(2), Ty::Const(3), Ty::Const(1)]
    );
    assert_eq!(&mul.result, product);
}

#[test]
fn matrix_dimension_mismatch_is_rejected_at_operand() {
    let src = format!(
        "{MATRIX}\nfn bad(a: Matrix[Int, 2, 3], b: Matrix[Int, 2, 4]):\n    let c = a * b\n"
    );
    let a = checked(&src);
    assert!(
        a.diagnostics
            .iter()
            .any(|d| &src[d.span.clone()] == "b" && d.message.contains("mismatch")),
        "{:?}",
        a.diagnostics
    );
}

#[test]
fn alias_and_zero_length_and_iteration_are_well_typed() {
    valid(
        r#"
type Row[const N: usize] = Array[Int, N]
fn main():
    var a: Row[0] = []
    let b: Row[4] = [0] * 4
    for n in b:
        print(n)
    let c: Array[Bool, 2] = [true, false]
    let d: Array[Float, 2] = [1.0, 2.0]
"#,
    );
}

#[test]
fn user_fixedvec_can_shadow_builtin() {
    let a = valid(
        "struct FixedVec[T, const N: usize]:\n    data: Array[T, N]\nfn main():\n    let b = FixedVec[Int, 2]([1,2])\n",
    );
    assert_eq!(
        a.instances["main"].locals[0].ty.to_string(),
        "FixedVec[Int, 2]"
    );
}

#[test]
fn const_bounds_do_not_capture_runtime_locals() {
    rejects(
        "fn f(a: Array[Int, 3]):\n    print(a[1 - 2])\n",
        "out of bounds",
    );
    valid("const i: Int = 99\nfn f(a: Array[Int, 3], i: Int):\n    print(a[i])\n");
    rejects(
        "const n: Int = 2\nfn f(n: Int):\n    let a: Array[Int, 2] = [0] * n\n",
        "dimension",
    );
}

#[test]
fn wrong_lengths_and_immutable_assignments_fail() {
    for data in ["[1]", "[1] * 3"] {
        rejects(
            &format!("fn main():\n    let a: Array[Int, 2] = {data}\n"),
            "mismatch",
        );
    }
    rejects("fn f(a: Array[Int, 2]):\n    a[0] = 1\n", "immutable");
    rejects(
        "fn f(a: Array[Int, 2]):\n    print(a[2])\n",
        "out of bounds",
    );
}

#[test]
fn invalid_or_runtime_dimensions_do_not_get_to_codegen() {
    for expr in [
        "-1",
        "2 / 0",
        "1 - 2",
        "n",
        "Int",
        "9223372036854775807 + 1",
    ] {
        rejects(
            &format!("fn f(n: Int):\n    let a: Array[Int, {expr}] = [0]\n"),
            "dimension",
        );
    }
    rejects(
        "fn f(n: Int):\n    let a: Array[Int, 2] = [0] * n\n",
        "dimension",
    );
    rejects("fn f(a: Vec[2]):\n    return\n", "Expected a type");
    rejects(
        "fn f(x: Array[Array[Float, 1024], 1024]):\n    return\n",
        "stack limit",
    );
}

#[test]
fn heap_storage_and_unsupported_elements_are_rejected() {
    rejects(
        "struct Wrapper[T]:\n    x: T\nfn f(a: Vec[Wrapper[Wrapper[Array[Int,2]]]]):\n    return\n",
        "cannot escape",
    );
    rejects(
        "fn f(a: Array[String, 2]):\n    return\n",
        "Unsupported array element",
    );
    rejects(
        "fn f(a: Vec[Array[Int, 2]]):\n    return\n",
        "cannot escape",
    );
    rejects(
        "struct Row:\n    a: Array[Int, 2]\nfn f(a: Map[Int, Row]):\n    return\n",
        "cannot escape",
    );
    rejects(
        "fn f(a: Array[Int, 2]):\n    let read = lambda () => a[0]\n",
        "cannot escape",
    );
}

#[test]
fn individual_expression_argument_does_not_break_indirect_calls() {
    valid(
        "fn plus(x: Int) -> Int:\n    return x+1\nfn main():\n    let fs = [plus, plus]\n    let i = 0\n    let a = fs[0](3)\n    let b = fs[i+1](4)\n",
    );
}
