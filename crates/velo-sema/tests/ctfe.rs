use velo_sema::{Analysis, ConstValue as V};

fn analyze(src: &str) -> Analysis {
    let module = velo_parser::parse(src).unwrap_or_else(|d| panic!("{}", d.render("ctfe.vl", src)));
    velo_sema::analyze(&module)
}
fn valid(src: &str) -> Analysis {
    let a = analyze(src);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    a
}
fn rejects(src: &str, message: &str) {
    let a = analyze(src);
    assert!(
        a.diagnostics
            .iter()
            .any(|d| d.message.contains(message) && !d.help.is_empty() && !d.span.is_empty()),
        "{:?}",
        a.diagnostics
    );
}

#[test]
fn sieve_in_constant_initializer() {
    let a = valid(include_str!("../../../examples/stage13/ctfe.vl"));
    let V::Array(_, entries) = &a.constants["PRIME"] else {
        panic!()
    };
    assert_eq!(entries.len(), 256);
    for (n, value) in entries.iter().enumerate() {
        assert_eq!(value, &V::Bool(n >= 2 && (2..n).all(|d| n % d != 0)), "{n}");
    }
    let V::Struct(_, fields) = &a.constants["SUMMARY"] else {
        panic!()
    };
    assert_eq!(fields.as_slice(), [V::Int(54), V::Int(6081)]);
    assert!(
        a.instances["main"]
            .plans
            .values()
            .any(|plan| plan.folded == Some(V::Int(108)))
    );
}

#[test]
fn comptime_loop_honors_return_break_continue_and_shadowing() {
    let a = valid(
        r#"comptime fn sum(n:Int) -> Int:
    var total = 0
    for i in 0..=n:
        if i == 3:
            continue
        if i == 6:
            break
        total = total + i
        if total > 1:
            let total = 100
            continue
    loop:
        if total == 12:
            return total
        break
    return -1
const S: Int = sum(9)
"#,
    );
    assert_eq!(a.constants["S"], V::Int(12));
}
#[test]
fn array_aliases_copy_on_write_across_nested_struct_members() {
    let a = valid(
        r#"struct Pair:
    rows: Array[Array[Float, 2], 2]
const X: Float = comptime:
    let original = Pair([[0.5, 1.0], [3.0, 4.0]])
    var other = original
    other.rows[1][0] = other.rows[0][0] * 7.0
    return original.rows[1][0] + other.rows[1][0]
"#,
    );
    assert_eq!(a.constants["X"], V::Float(6.5));
}
#[test]
fn standalone_and_nested_blocks_have_independent_bindings() {
    let a = valid(
        r#"comptime:
    var v = 42
    v = v + 1
fn main():
    comptime:
        var v = 9
        v = v * v
    var n = comptime:
        let x = comptime:
            return 3
        return x * 2
    print(n)
"#,
    );
    assert!(a.constants.is_empty());
    assert!(
        a.instances["main"]
            .plans
            .values()
            .any(|p| p.folded == Some(V::Int(6)))
    );
}
#[test]
fn compile_time_function_specializes_on_a_constant_dimension() {
    let a = valid(
        r#"comptime fn squares[const N: usize]() -> Array[Int,N]:
    var a: Array[Int,N] = [0] * N
    for i in 0..N:
        a[i] = i * i
    return a
const A: Array[Int, 8] = squares[8]()
const B: Int = A[7]
"#,
    );
    assert_eq!(a.constants["B"], V::Int(49));
}
#[test]
fn memory_budget_precedes_allocating_repeated_values() {
    rejects(
        "const X:Int = comptime:\n    var data = [0] * 1000000000\n    return data[0]\n",
        "memory budget",
    );
    rejects(
        "comptime:\n    let empty: Array[Int, 0] = []\n    let rows = [empty] * 4096\n    let huge = [rows] * 4096\n",
        "memory budget",
    );
}

#[test]
fn cannot_evaluate_a_resource_destructor_at_compile_time() {
    rejects(
        r#"struct Guard:
    id: Int
impl Guard:
    fn __drop__(mut self):
        print(self.id)
const X: Int = comptime:
    let resource = Guard(42)
    return resource.id
"#,
        "Runtime destructor",
    );
}
#[test]
fn no_expression_in_loop_still_consumes_steps() {
    rejects(
        "comptime:\n    loop:\n        continue\n",
        "budget exceeded",
    );
}
#[test]
fn detects_invalid_constant_computations() {
    for (src, expected) in [
        ("const A:Array[Int,2]=[1,2,3]\n", "array length"),
        ("const A:Array[Int,2]=[1,true]\n", "type mismatch"),
        (
            "const A:Array[Int,2]=[1,2]\nconst B:Int=A[2]\n",
            "out of bounds",
        ),
        (
            "const X:Int = comptime:\n    var a = [1] * 4\n    a[-1] = 1\n    return 1\n",
            "out of bounds",
        ),
        ("comptime:\n    let a = 1\n    a = 2\n", "immutable"),
        (
            "fn f(x:Int)->Int:\n    return comptime:\n        return x\n",
            "Runtime binding",
        ),
        (
            "const x:Int=3\nfn f(x:Int)->Int:\n    return comptime:\n        return x\n",
            "Runtime binding",
        ),
        ("comptime:\n    let bad = 7 / 0\n", "Division by zero"),
        ("comptime:\n    break\n", "Loop control"),
        ("const N:Int=comptime:\n    return N\n", "Cyclic"),
    ] {
        rejects(src, expected);
    }
}
