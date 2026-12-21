//! 用同一批 Velo 源文件验证内存中的原生代码和静态链接后的独立程序。
//! JIT 在测试进程的子进程内运行，捕获真实标准输出，也隔离不可恢复的运行时陷阱。
use std::{
    fs,
    path::Path,
    process::{Command, Output},
    sync::Mutex,
};
use velo_ir::{OptLevel, Program};

fn compile(name: &str, source: &str, level: OptLevel) -> Program {
    let ast = velo_parser::parse(source).unwrap_or_else(|d| panic!("{}", d.render(name, source)));
    let analysis = velo_sema::analyze(&ast);
    let mut program =
        velo_ir::lower_program(&analysis).unwrap_or_else(|d| panic!("{}", d.render(name, source)));
    velo_opt::verify(&program).unwrap_or_else(|error| panic!("invalid SSA in {name}: {error}"));
    velo_opt::optimize(&mut program, level).unwrap();
    velo_opt::verify(&program)
        .unwrap_or_else(|error| panic!("invalid optimized SSA in {name}: {error}"));
    program
}

fn stdout(result: Output) -> String {
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .replace("\r\n", "\n")
}

fn exercise(name: &str, source: &str, level: OptLevel, expected: &str) {
    const CHILD: &str = "VELO_CODEGEN_JIT_TEST";
    const BEGIN: &str = "[[begin Velo output]]\n";
    const END: &str = "[[end Velo output]]";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        let program = compile(name, source, level);
        print!("{BEGIN}");
        // SAFETY: IR 由语义检查成功的受控示例生成，验证器检查了每条边和全部 SSA 引用。
        unsafe { velo_codegen::run_jit(&program) }.unwrap();
        println!("{END}");
        return;
    }
    let host = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, name)
        .output()
        .unwrap();
    let log = stdout(host);
    let jit = log
        .split_once(BEGIN)
        .and_then(|(_, tail)| tail.split_once(END))
        .map(|(value, _)| value)
        .unwrap_or_else(|| panic!("JIT child did not complete: {log}"));
    assert_eq!(jit, expected, "JIT: {name}");

    // 避免测试线程同时拉起一批原生链接器。
    static LINK: Mutex<()> = Mutex::new(());
    let _guard = LINK.lock().unwrap_or_else(|e| e.into_inner());
    let program = compile(name, source, level);
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(root).unwrap();
    let binary = root.join(format!(
        "velo {name} {}{}",
        std::process::id(),
        std::env::consts::EXE_SUFFIX
    ));
    let object = velo_codegen::build_aot(&program, level, &binary).unwrap();
    assert_eq!(
        object.extension().unwrap(),
        if cfg!(target_env = "msvc") {
            "obj"
        } else {
            "o"
        }
    );
    let data = fs::read(&object).unwrap();
    use object::{Object, ObjectSymbol};
    let file = object::File::parse(data.as_slice()).unwrap();
    assert!(
        file.symbols().any(|symbol| symbol.is_definition()
            && matches!(symbol.name(), Ok("velo_main" | "_velo_main")))
    );
    // 删除目标文件再启动，排除依赖额外解释器或按需加载此目标文件的情况。
    fs::remove_file(object).unwrap();
    let app = Command::new(&binary).current_dir(root).output().unwrap();
    fs::remove_file(&binary).unwrap();
    assert_eq!(stdout(app), jit, "AOT: {name}");
}

#[test]
fn soa_vectors_have_value_semantics_in_jit_and_aot() {
    exercise(
        "soa_vectors_have_value_semantics_in_jit_and_aot",
        r#"from std.collections import Vec, Deque
import std.iter

struct Point:
    x: Int
    y: Int

@soa
struct Enemy:
    active: Bool
    pos: Point
    hp: Int
    tag: String

fn heal(mut e: Enemy):
    e.hp = e.hp + 1

@soa
struct Body:
    x: Float
    velocity: Float

@inline(never)
fn advance(mut bodies: Vec[Body], n: Int):
    for i in 0..n:
        bodies[i].x = bodies[i].x + bodies[i].velocity

fn main():
    var a: Vec[Enemy] = Vec.new()
    for i in 0..35:
        a.push(Enemy(true, Point(i, 2 * i), i, "hit"))
    a[3].pos.x = a[3].pos.y + 100
    heal(a[3])
    a[3].tag = "fresh"
    let snapshot = a[3]
    a[3] = Enemy(false, Point(2, 1), 7, "gone")
    print(snapshot.pos.x)
    print(snapshot.hp)
    print(snapshot.tag)
    print(a[3].active)
    print(a[3].tag)
    let view = a[2:6]
    print(view[1].hp)
    match a.get(34):
        case Some(enemy):
            print(enemy.pos.y)
        case none:
            print("bad")
    match a.get(-1):
        case Some(enemy):
            print("bad")
        case none:
            print("missing")
    match a.pop():
        case Some(last):
            print(last.hp)
        case none:
            print("empty")
    a.reverse()
    print(a[0].hp)
    print(a.len())
    let copy = [e.hp for e in a]
    print(copy[0])
    let group = [snapshot] * 3
    print(group[2].tag)
    let other = [snapshot, snapshot]
    print(other[1].pos.x)
    let q = Deque[Enemy].new()
    q.push_back(snapshot)
    let cursor = iter.from_vec(q.to_vec())
    for item in cursor:
        print(item.tag)
    var bodies = [Body(1.0, 0.5)] * 36
    bodies[0].velocity = -0.75
    advance(bodies, 35)
    print(bodies[0].x)
    print(bodies[31].x)
    print(bodies[34].x)
    print(bodies[35].x == 1.0)
"#,
        OptLevel::O3,
        "106\n4\nfresh\nfalse\ngone\n7\n68\nmissing\n34\n33\n34\n33\nfresh\n106\nfresh\n0.25\n1.5\n1.5\ntrue\n",
    );
}

macro_rules! case {
    ($test:ident,$file:literal,$level:ident,$output:literal) => {
        #[test]
        fn $test() {
            exercise(
                stringify!($test),
                include_str!(concat!("../../../examples/stage6/", $file, ".vl")),
                OptLevel::$level,
                $output,
            );
        }
    };
}

case!(fib_o0, "fibonacci", O0, "0\n1\n6765\n");

#[test]
fn async_task_can_take_an_unaliased_vector() {
    exercise(
        "async_task_can_take_an_unaliased_vector",
        r#"from std.async import join

async fn total(values: Vec[Int]) -> Int:
    return sum(values)

async fn relay(a: Future[Int], b: Task[Int]) -> Int:
    return await a + await b

fn main():
    let values = [4, 8, 30]
    let job = spawn total(move values)
    print(join(job))
    print(join(spawn total([1, 2, 3])))
    let left = total([12])
    let right = spawn total([30])
    print(join(spawn relay(left, right)))
"#,
        OptLevel::O3,
        "42\n6\n42\n",
    );
}

#[test]
fn async_arguments_are_eager_but_future_bodies_are_lazy() {
    exercise(
        "async_arguments_are_eager_but_future_bodies_are_lazy",
        r#"from std.async import join

fn argument(value: String) -> String:
    print(f"argument {value}")
    return value

async fn job(value: String) -> String:
    defer:
        print(f"cleanup {value}")
    print(f"body {value}")
    return value

async fn run() -> String:
    let ignored = job(argument("abandoned"))
    let pending = job(argument("first"))
    print("before await")
    let first = await pending
    let worker = spawn job("second")
    let second = await worker
    return first + second

fn main():
    let task = spawn run()
    print(join(task))
"#,
        OptLevel::O3,
        "argument abandoned\nargument first\nbefore await\nbody first\ncleanup first\nbody second\ncleanup second\nfirstsecond\n",
    );
}

#[test]
fn structural_display_uses_real_sequence_and_tuple_values() {
    exercise(
        "structural_display_uses_real_sequence_and_tuple_values",
        r#"fn values() -> Vec[Int]:
    print("once")
    return [3, 1, 4]

let empty: Vec[Int] = []
print(empty)
values() |> println
let matrix = [[true, false], [], [true]]
print(f"matrix = {matrix}")
print(str([("蓝", 2.5), ("黄", -1.5)]))
print((['a', 'b'], (true, false)))
let xs = [10, 20, 30]
print(xs[1:])
let table: Array[Int, 2] = [4, 2]
print(table)
"#,
        OptLevel::O3,
        "[]\nonce\n[3, 1, 4]\nmatrix = [[true, false], [], [true]]\n[(蓝, 2.5), (黄, -1.5)]\n([a, b], (true, false))\n[20, 30]\n[4, 2]\n",
    );
}

#[test]
fn fixed_array_value_semantics_and_const_dimensions() {
    exercise(
        "fixed_array_value_semantics_and_const_dimensions",
        include_str!("../../../examples/stage13/arrays.vl"),
        OptLevel::O3,
        "12\n78\n378\n12\n312\n",
    );
}

#[test]
fn comptime_prime_table_and_struct() {
    exercise(
        "comptime_prime_table_and_struct",
        include_str!("../../../examples/stage13/ctfe.vl"),
        OptLevel::O0,
        "true\nfalse\n54\n6081\n108\n",
    );
}

#[test]
fn comptime_nested_tables_and_local_copy() {
    exercise(
        "comptime_nested_tables_and_local_copy",
        r#"const TABLE: Array[Array[Int,2],2] = comptime:
    var a = [[0, 1], [2, 3]]
    a[0][1] = 5
    return a
fn main():
    var copy = TABLE
    copy[0][1] = 7
    print(TABLE[0][1])
    print(copy[0][1])
    print(TABLE[1][1])
"#,
        OptLevel::O3,
        "5\n7\n3\n",
    );
}

#[test]
fn raii_exits_o0() {
    exercise(
        "raii_exits_o0",
        include_str!("../../../examples/stage13/raii.vl"),
        OptLevel::O0,
        "2\n3\nleaving work\n5\n4\n42\n6\nleaving work\n5\n4\n7\nfailed\n101\n1\n",
    );
}

#[test]
fn raii_aliases_fields_and_reassignment_o3() {
    exercise(
        "raii_aliases_fields_and_reassignment_o3",
        r#"struct Ticket[T]:
    id: Int
    payload: T

impl[T] Ticket[T]:
    fn __drop__(mut self):
        self.id = self.id + 1
        print(self.id)

class Pair:
    left: Ticket[Int]
    right: Ticket[String]

impl Pair:
    fn __drop__(mut self):
        print(self.right.payload)

fn main():
    let first = Ticket(0, 42)
    let pair = Pair(move first, Ticket(1, "pair"))
    var next = Ticket(2, 8)
    next = Ticket(3, 9)
    if true:
        let shared = pair
        let inner = move next
        print(inner.payload)
    print("outside")
    Ticket(4, "temporary")
"#,
        OptLevel::O3,
        "3\n9\n4\noutside\n5\npair\n2\n1\n",
    );
}

#[test]
fn raii_const_generic_record_in_moved_vec() {
    exercise(
        "raii_const_generic_record_in_moved_vec",
        r#"struct Buffer[const N: usize]:
    data: Array[Int, N]

impl[const N: usize] Buffer[N]:
    fn __drop__(mut self):
        print(self.data[N - 1])

struct Ticket:
    id: Int

impl Ticket:
    fn __drop__(mut self):
        print(self.id)

fn main():
    let buffer = Buffer[2]([11, 22])
    let holders = [Ticket(33)]
    if true:
        let embedded = [Buffer[2]([40, 44])]
        let transferred = move embedded
        let batch = move holders
        print(buffer.data[0])
    print("after")
"#,
        OptLevel::O3,
        "11\n33\n44\nafter\n22\n",
    );
}

#[test]
fn raii_transfers_closure_and_loop_o3() {
    exercise(
        "raii_transfers_closure_and_loop_o3",
        r#"struct Resource:
    id: Int

impl Resource:
    fn close(mut self):
        print(self.id)
    fn __drop__(mut self):
        self.close()

fn main():
    var x = Resource(1)
    for i in 0..3:
        let previous = move x
        x = Resource(i + 2)
    if true:
        let f = move lambda (n: Int) => x.id + n
        print(f(10))
    print("closed")
"#,
        OptLevel::O3,
        "1\n2\n3\n14\n4\nclosed\n",
    );
}

#[test]
fn raii_early_return_and_conditional_transfer_o3() {
    exercise(
        "raii_early_return_and_conditional_transfer_o3",
        r#"struct Guard:
    id: Int

impl Guard:
    fn __drop__(mut self):
        print(self.id)

fn inspect(value: Guard):
    print(value.id + 10)

fn run(take: Bool):
    let a = Guard(1)
    let b = Guard(2)
    if take:
        let first = move a
        inspect(first)
        return
    try:
        let c = Guard(3)
        raise "error"
    catch e:
        print(e)
    inspect(a)

fn main():
    run(true)
    run(false)
"#,
        OptLevel::O3,
        "11\n1\n2\n3\nerror\n11\n2\n1\n",
    );
}

#[test]
fn arguments_and_local_recursion() {
    exercise(
        "arguments_and_local_recursion",
        include_str!("../../../examples/stage11/functions.vl"),
        OptLevel::O0,
        "21\n3\n11\n2\n",
    );
}

#[test]
fn generic_parent_transitive_captures_and_shadowing() {
    exercise(
        "generic_parent_transitive_captures_and_shadowing",
        r#"fn outer[T](init: T) -> T:
    fn inner() -> T:
        return init
    return inner()

fn main():
    var n = 3
    fn add(by: Int = 1):
        n = n + by
    fn twice():
        add()
        add()
    if true:
        let n = 100
        twice()
        print(n)
    print(outer(n))
    print(outer("hello"))
"#,
        OptLevel::O3,
        "100\n5\nhello\n",
    );
}

#[test]
fn recursive_context_and_late_element_type() {
    exercise(
        "recursive_context_and_late_element_type",
        r#"fn main():
    values = []
    fn outer(n: Int) -> Int:
        fn step(m: Int) -> Int:
            return outer(m)
        if n == 0:
            return values.len()
        return step(n - 1)
    values.push(1)
    values.push(2)
    print(outer(3))
    let bias = 40
    fn add(x: Int) -> Int:
        return bias + x
    let f = lambda (v: Int) => add(v)
    print(f(2))
"#,
        OptLevel::O3,
        "2\n42\n",
    );
}

#[test]
fn parallel_assignment_and_multi_result_calls() {
    exercise(
        "parallel_assignment_and_multi_result_calls",
        include_str!("../../../examples/stage11/tuples.vl"),
        OptLevel::O3,
        "3\n10\n3\n1\n5\nright\nleft\n6\n20\n",
    );
}

#[test]
fn tuple_returns_across_nested_calls_patterns_and_indices() {
    exercise(
        "tuple_returns_across_nested_calls_patterns_and_indices",
        r#"fn fib_pair(n: Int) -> (Int, Int):
    if n == 0:
        return 0, 1
    a, b = fib_pair(n - 1)
    return b, a + b

struct Point:
    n: Int

fn bump(mut point: Point) -> Int:
    point.n = point.n + 1
    return point.n

fn main():
    var original = Point(4)
    let saved = (original, bump(original))
    before, after = saved
    print(before.n)
    print(after)
    let bias = 3
    fn shift(x: Int, y: Int = 2) -> (Int, Int):
        return x + bias, y
    x, y = shift(x: 7)
    print(x + y)
    let divide = divmod
    q, r = divide(23, 7)
    print(q - r)
    var xs = [3, 5]
    xs[0], xs[1] = xs[1], xs[0]
    print(xs[0] - xs[1])
    let pair = (fib_pair(6), "ok")
    match pair:
        case ((8, n), label):
            print(label)
            print(n)
        case _:
            print("bad")
"#,
        OptLevel::O2,
        "4\n5\n12\n1\n2\nok\n13\n",
    );
}

#[test]
fn stage11_comprehensions() {
    exercise(
        "stage11_comprehensions",
        include_str!("../../../examples/stage11/comprehensions.vl"),
        OptLevel::O3,
        "5\n16\n42\n0\n2\n3\n14\n",
    );
}

#[test]
fn stage11_map_iteration() {
    exercise(
        "stage11_map_iteration",
        r#"fn main():
    let entries = {"alpha": 10, "beta": 20, "gamma": 30}
    let reverse = {v: k for (k, v) in entries if v >= 20}
    match reverse[20]:
        case Some(name):
            print(name)
        case none:
            print("missing")
    let pairs = [pair for pair in entries]
    var sum = 0
    for (k, v) in entries:
        sum = sum + v
    for (k, v) in pairs:
        sum = sum + v
    print(sum)"#,
        OptLevel::O3,
        "beta\n120\n",
    );
}

#[test]
fn stage11_range_boundaries_and_reference_repetition() {
    exercise(
        "stage11_range_boundaries_and_reference_repetition",
        r#"fn main():
    let hi = 9223372036854775807
    print([i for i in hi..=hi].len())
    print([i for i in hi..-1].len())
    for i in hi..=hi:
        continue
    let row = [7]
    let aliases = [row] * 3
    aliases[0].push(9)
    print(aliases[2][1])
    print(([row] * -1).len())
    let data = [0, 2, 3, 0, 4]
    let out = [12 / d for d in data[1:4] if d != 0]
    print(out[1])"#,
        OptLevel::O2,
        "1\n0\n9\n0\n4\n",
    );
}

case!(fib_o2, "fibonacci", O2, "0\n1\n6765\n");
case!(fib_o3, "fibonacci", O3, "0\n1\n6765\n");
case!(insertion_sort, "sort", O2, "-2\n0\n3\n5\n5\n9\n");
case!(struct_copy_and_method_call, "methods", O3, "42\n40\n");
case!(generic_containers, "generics", O2, "42\nnative\nVelo\n");
case!(
    exception_and_cleanup,
    "exceptions",
    O2,
    "leave\n42\nleave\ndivision by zero\ndone\n"
);
case!(escaping_closure_captures, "closures", O2, "42\n15\n");
case!(enum_match, "match", O2, "1\n2\n3\n4\n");
case!(loop_defer, "defer", O3, "1\ninner\n2\ninner\n3\nend\n");
case!(string_to_float_map, "map", O3, "2\n3.5\nmissing\n");
case!(class_dispatch, "dispatch", O2, "42\n6\n");
case!(function_values, "functional", O2, "item:25\n42\n");
case!(stateful_closures, "history", O3, "a\nb\nc\nd\n");
case!(
    propagation_while_evaluating_arguments,
    "cleanup",
    O2,
    "leaving\nstop\nfirst done\nempty\noriginal\n"
);
case!(
    nested_struct_copy_and_borrow,
    "records",
    O3,
    "edited\n4\n21\nsource\n10\nA\n"
);

#[test]
fn matrix_stack_return_and_static_dispatch() {
    exercise(
        "matrix_stack_return_and_static_dispatch",
        include_str!("../../../examples/stage13/matrix.vl"),
        OptLevel::O3,
        "58\n64\n139\n154\n0\n",
    );
}

#[test]
fn operators_on_records_and_classes() {
    exercise(
        "operators_on_records_and_classes",
        include_str!("../../../examples/stage13/operators.vl"),
        OptLevel::O3,
        "Number(17)\nNumber(11)\nNumber(42)\nNumber(4)\nNumber(2)\nNumber(-3)\nfalse\ntrue\ntrue\n11\n22\n",
    );
}

#[test]
fn fixed_floats_and_overloaded_parallel_writes() {
    exercise(
        "fixed_floats_and_overloaded_parallel_writes",
        r#"const ZERO: Array[Float, 2] = [0] * 2
struct Row[T, const N: usize]:
    data: Array[T, N]
impl[T, const N: usize] Row[T, N]:
    fn __index__(self, i: Int) -> T:
        return self.data[i]
    fn __index_set__(mut self, i: Int, x: T):
        self.data[i] = x

fn main():
    var r = Row[Float, 2]([0] * 2)
    r[1] = 2.5
    r[0] = r[1] + 1.0
    r[0], r[1] = r[1], r[0]
    print(r[0] == 2.5)
    print(r[1] == 3.5)
    print(ZERO[1] == 0.0)
"#,
        OptLevel::O3,
        "true\ntrue\ntrue\n",
    );
}

#[test]
fn callable_field_and_string_conversion_resolve_once() {
    exercise(
        "callable_field_and_string_conversion_resolve_once",
        r#"struct Scale:
    factor: Int
impl Scale:
    fn __call__(self, n: Int) -> Scale:
        return Scale(self.factor * n)
    fn __str__(self) -> String:
        return f"factor={self.factor}"

class Settings:
    scale: Scale
fn settings() -> Settings:
    print("settings")
    return Settings(Scale(6))
fn main():
    print(str(settings().scale(7)))
    print(f"{Scale(5)(4)}")
"#,
        OptLevel::O2,
        "settings\nfactor=42\nfactor=20\n",
    );
}

#[test]
fn same_matrix_impl_specializes_to_float() {
    let matrix = include_str!("../../../examples/stage13/matrix.vl")
        .split_once("fn main()")
        .unwrap()
        .0;
    let source = format!(
        "{matrix}{}",
        r#"fn main():
    let a = Matrix[Float, 1, 2]([[1.5, 2.0]])
    let b = Matrix[Float, 2, 1]([[4.0], [5.0]])
    let product = a * b
    print(product.data[0][0] == 16.0)
"#
    );
    exercise(
        "same_matrix_impl_specializes_to_float",
        &source,
        OptLevel::O3,
        "true\n",
    );
}

#[test]
fn noarc_lexical_exits() {
    exercise(
        "noarc_lexical_exits",
        r#"@noarc module
struct Guard:
    id: Int
impl Guard:
    fn __drop__(mut self):
        print(self.id)

fn step(fail: Bool) -> Result[Int, String]:
    region a:
        let work = a.alloc([42])
        let first = Guard(10)
        let owner = move first
        let second = Guard(20)
        defer:
            print(work[0])
        if fail:
            raise "failed"
        return Ok(work[0])

fn main():
    for i in 0..3:
        region a:
            let scratch = a.alloc([i])
            let guard = Guard(scratch[0])
            if i == 0:
                continue
            break
    try:
        print(step(false)?)
        print(step(true)?)
    catch message:
        print(message)
"#,
        OptLevel::O3,
        "0\n1\n42\n20\n10\n42\n42\n20\n10\nfailed\n",
    );
}

#[test]
fn noarc_transfer_and_mutable_reborrow() {
    exercise(
        "noarc_transfer_and_mutable_reborrow",
        r#"struct Ticket:
    id: Int
impl Ticket:
    @noarc fn __drop__(mut self):
        print(self.id)

fn reclaim(move t: Ticket):
    print(t.id + 10)

@noarc fn transfer(move ticket: Ticket):
    var n = ticket.id
    let loan = ref mut n
    loan = loan + 1
    let value = ref n
    print(value)
    reclaim(move ticket)

fn main():
    let handle = Ticket(41)
    transfer(move handle)
"#,
        OptLevel::O2,
        "42\n51\n41\n",
    );
}

#[test]
fn noarc_embedded_fields_move_before_temporary_cleanup() {
    exercise(
        "noarc_embedded_fields_move_before_temporary_cleanup",
        r#"@noarc module
struct Inner:
    data: Vec[Int]
struct Outer:
    inner: Inner

fn main():
    var record = Outer(Inner([20, 22]))
    print(record.inner.data[0] + record.inner.data[1])
    record.inner = Inner([11])
    print(record.inner.data[0])
"#,
        OptLevel::O3,
        "42\n11\n",
    );
}

#[test]
fn noarc_record_region_inside_arc_function() {
    exercise(
        "noarc_record_region_inside_arc_function",
        r#"struct Atom:
    n: Int
struct Pair:
    left: ref[r] Atom
    right: ref[r] Atom
@noarc fn result(p: Pair) -> Int:
    return p.left.n + p.right.n
fn main():
    let ordinary = [7, 8]
    region ast:
        let x = ast.alloc(Atom(20))
        let y = ast.alloc(Atom(22))
        let tree = ast.alloc(Pair(x, y))
        print(result(tree))
        let all = ast.alloc(Vec[Atom].new())
        all.push(x)
        all.push(y)
        print(all[1].n)
    print(ordinary[0])
"#,
        OptLevel::O3,
        "42\n22\n7\n",
    );
}

#[test]
fn noarc_heap_reassignment_and_borrowing() {
    exercise(
        "noarc_heap_reassignment_and_borrowing",
        r#"@noarc module
fn view(owner: ref[r] Vec[Int]) -> ref[r] Vec[Int]:
    return ref owner
fn main():
    var data = [2, 3]
    let old = view(ref data)
    print(old[1])
    let values = [8, 9]
    data = move values
    data[0] = 40
    print(data[0] + 2)
"#,
        OptLevel::O3,
        "3\n42\n",
    );
}

#[test]
fn noarc_slices_and_owned_string_results() {
    exercise(
        "noarc_slices_and_owned_string_results",
        r#"@noarc module
fn main():
    let v = [7, 10, 20, 30]
    let a = v[1:]
    let b = a[1:]
    let name = "sum"
    let copy = str(name)
    let s = copy + ": " + str(b[0] + b[1])
    print(s)
    print(f"{name} {s[5:]}")
"#,
        OptLevel::O3,
        "sum: 50\nsum 50\n",
    );
}

#[test]
fn noarc_mutating_nested_handles_never_replaces_their_owners() {
    exercise(
        "noarc_mutating_nested_handles_never_replaces_their_owners",
        r#"@noarc module
struct Inner:
    data: Vec[Int]
impl Inner:
    fn bump(mut self):
        self.data[0] = self.data[0] + 1
struct Outer:
    inner: Inner
fn main():
    var record = Outer(Inner([40]))
    record.inner.bump()
    record.inner.bump()
    print(record.inner.data[0])
"#,
        OptLevel::O3,
        "42\n",
    );
}

#[test]
fn noarc_exclusive_region_field() {
    exercise(
        "noarc_exclusive_region_field",
        r#"@noarc module
class Node:
    id: Int
class Link:
    node: ref mut[g] Node
fn main():
    region g:
        var root = g.alloc(Node(41))
        var link = g.alloc(Link(root))
        link.node.id = link.node.id + 1
        print(link.node.id)
"#,
        OptLevel::O3,
        "42\n",
    );
}

#[test]
fn noarc_mutable_result_aliases_the_input() {
    exercise(
        "noarc_mutable_result_aliases_the_input",
        r#"@noarc module
fn edit(x: ref mut[a] Vec[Int]) -> ref mut[a] Vec[Int]:
    return ref mut x

fn main():
    var xs = [41]
    let loan: ref mut Vec[Int] = edit(ref mut xs)
    loan[0] = loan[0] + 1
    print(xs[0])
"#,
        OptLevel::O3,
        "42\n",
    );
}
