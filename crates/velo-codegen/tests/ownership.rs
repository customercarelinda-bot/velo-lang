//! 从生成代码中读取实际 ARC 计数，不把调试用的引用计数接口暴露给 Velo 程序。
use velo_ir::{BasicBlock, Bin, Inst, Op, OptLevel, Ret, Term};

const SOURCE: &str = r#"
struct Entry:
    label: String

fn visit(label: String) -> Result[Int, String]:
    let entries = [Entry(label), Entry(label)]
    let aliases: Map[String, String] = Map.new()
    aliases.insert("key", label)
    let capture = lambda () => label
    defer:
        entries.pop()
    for entry in entries:
        if entry.label == capture():
            raise label
    return Ok(0)

fn main():
    let root = "persistent"
    var i = 0
    while i < 8:
        i = i + 1
        try:
            visit(root)?
        catch reason:
            let copy = [reason, root]
            continue
"#;

#[test]
fn only_the_root_reference_survives_the_last_iteration() {
    check_root_count(SOURCE);
}

#[test]
fn futures_own_captures_until_consumed_or_discarded() {
    check_root_count(
        r#"
from std.async import join
from std.test import assert_eq

async fn echo(value: String) -> String:
    return value

async fn nested(value: String) -> String:
    let pending = echo(value)
    let worker = spawn echo(value)
    let direct = await pending
    let concurrent = await worker
    assert_eq(direct, concurrent)
    return direct

fn main():
    let root = "persistent"
    for _ in 0..8:
        let abandoned = echo(root)
        let job = spawn nested(root)
        let output = join(job)
        assert_eq(output, root)
"#,
    );
}

#[test]
fn generators_release_uncalled_suspended_and_exhausted_captures() {
    check_root_count(
        r#"
fn produce(s: String) -> Iterator[String]:
    yield s
    yield s

fn main():
    let root = "persistent"
    for i in 0..4:
        never = produce(root)
        for first in produce(root):
            break
        for item in produce(root):
            let saved = [item]
"#,
    );
}

#[test]
fn vector_unpack_and_string_extrema_do_not_keep_the_input_alive() {
    check_root_count(
        r#"
fn main():
    let root = "persistent"
    for i in 0..4:
        a, _, b = [root, root, root]
        let first = min([root, a, b])
        let last = max(first, b)
"#,
    );
}

#[test]
fn nested_display_borrows_members_for_one_render() {
    check_root_count(
        r#"
let root = "persistent"
for i in 0..8:
    let records = [(root, [root]), (root, [root, root])]
    let text = str(records)
    let interpolated = f"{records} {text}"
"#,
    );
}

#[test]
fn repetition_and_partial_comprehensions_release_on_propagation() {
    check_root_count(
        r#"
fn validate(s: String, i: Int) -> Result[String, String]:
    if i == 2:
        raise s
    return Ok(s)

fn main():
    let root = "persistent"
    for _ in 0..8:
        try:
            let repeated = [root] * 4
            let dup = {s: s for s in repeated}
            let copies = [v for (k, v) in dup if k == root]
            let partial = {root: validate(copies[0], i)? for i in 0..4}
        catch reason:
            let aliases = [reason] * 2
            continue
"#,
    );
}

fn check_root_count(source: &str) {
    // Each program deliberately uses the same interned literal. Concurrent
    // JIT sessions could legitimately hold other references to this root.
    static SESSION: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let analysis = velo_sema::analyze(&velo_parser::parse(source).unwrap());
    let mut program = velo_ir::lower_program(&analysis).unwrap();
    let main = program.functions.get_mut("main").unwrap();
    let next = main.blocks.len();

    // main 只拥有一个引用类型的局部变量。在最后一次释放前，捕获、容器、
    // 错误载荷、模式绑定和迭代局部变量都应已释放对它的引用。
    let end = main
        .blocks
        .iter_mut()
        .find(|b| matches!(b.term, Term::Return(_)))
        .unwrap();
    // Programs with spawn have a final drain after their lexical cleanup.
    // Keep it after the instrumentation and the original release.
    let last_release = end
        .insts
        .iter()
        .rposition(|i| matches!(i.op, Op::Release(_)))
        .unwrap();
    let tail = end.insts.split_off(last_release + 1);
    let release = end.insts.pop().unwrap();
    let Op::Release(root) = release.op else {
        panic!("expected the final release")
    };
    let mut emit = |b: &mut BasicBlock, op| {
        let id = main.next_value;
        main.next_value += 1;
        b.insts.push(Inst { id, op });
        id
    };
    // The ownership transfer check evicts only the pool's own reference.
    // The exact assertion below still catches any leaked application alias.
    emit(
        end,
        Op::Runtime("velo_unique_check".into(), vec![root], Ret::I64),
    );
    let count = emit(
        end,
        Op::Runtime("velo_arc_strong_count".into(), vec![root], Ret::I64),
    );
    let one = emit(end, Op::Const(1));
    let ok = emit(end, Op::Binary(Bin::Eq, count, one));
    end.insts.push(release);
    end.insts.extend(tail);
    let ret = end.term.clone();
    let mut failure = BasicBlock {
        cold: false,
        params: vec![],
        insts: vec![],
        term: ret.clone(),
    };
    let error = b"unbalanced ownership at main exit";
    let code = emit(&mut failure, Op::Const(-1));
    let ptr = emit(&mut failure, Op::Data(error.to_vec()));
    let len = emit(&mut failure, Op::Const(error.len() as i64));
    emit(
        &mut failure,
        Op::Runtime("velo_error_set".into(), vec![code, ptr, len], Ret::I32),
    );
    end.term = Term::Branch(ok, next, vec![], next + 1, vec![]);
    main.blocks.push(BasicBlock {
        cold: false,
        params: vec![],
        insts: vec![],
        term: ret,
    });
    main.blocks.push(failure);
    for level in [OptLevel::O0, OptLevel::O1, OptLevel::O2, OptLevel::O3] {
        let mut optimized = program.clone();
        velo_opt::optimize(&mut optimized, level).unwrap();
        velo_opt::verify(&optimized).unwrap();
        // SAFETY: 仅在原始释放前读取活的字符串，失败消息引用模块内数据。
        unsafe { velo_codegen::run_jit(&optimized) }.unwrap();
    }
}
