//! 从实际源码检查块参数、单态化符号、对象布局和所有权，不依赖机器码快照。
use velo_ir::{Op, OptLevel, Program, Term, lower_program, record_layout};
use velo_opt::{optimize, verify};
use velo_sema::{Analysis, Ty};

fn analyze(source: &str) -> Analysis {
    let ast = velo_parser::parse(source).unwrap();
    let result = velo_sema::analyze(&ast);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    result
}
fn lower(source: &str) -> Program {
    let p = lower_program(&analyze(source)).unwrap();
    verify(&p).unwrap();
    for level in [OptLevel::O2, OptLevel::O3] {
        let mut optimized = p.clone();
        optimize(&mut optimized, level).unwrap();
        verify(&optimized).unwrap();
    }
    p
}
fn ops(p: &Program) -> impl Iterator<Item = &Op> {
    p.functions
        .values()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .map(|i| &i.op)
}

#[test]
fn raii_uses_static_cleanup_and_a_fallback_for_shared_handles() {
    let p = lower(include_str!("../../../examples/stage13/raii.vl"));
    assert!(ops(&p).any(|op| matches!(op, Op::FuncAddr(id) if id == "Guard.__drop__")));
    assert!(
        ops(&p).any(|op| matches!(op, Op::Runtime(id, ..) if id == "velo_record_new_with_drop"))
    );
    for function in ["main", "acquire", "work"] {
        let blocks = &p.functions[function].blocks;
        assert!(blocks.iter().flat_map(|b| &b.insts).any(|i| {
            matches!(&i.op, Op::Call(id, args) if id == "Guard.__drop__" && args.len() == 1)
        }));
    }
}

#[test]
fn plain_records_do_not_pay_for_raii() {
    let p = lower("struct Point:\n    x: Int\nfn main():\n    let p = Point(3)\n    print(p.x)\n");
    assert!(!ops(&p).any(|op| matches!(op, Op::Runtime(name, ..) if name.contains("drop"))));
}

#[test]
fn header_inline_hint_raises_the_leaf_budget_but_preserves_o0() {
    let mut src = String::from("fn scale(x:Int) -> Int:\n    return x");
    src.push_str(&" + x".repeat(16));
    src.push_str("\nfn main():\n    print(scale(2))\n");
    let mut m = velo_parser::parse_header("@inline\nfn scale(x:Int) -> Int\n").unwrap();
    let parsed = velo_parser::parse_at(&src, m.span.end + 1);
    assert!(parsed.diagnostics.is_empty());
    m.items.extend(parsed.module.items);
    assert!(velo_sema::headers::link(&mut m).is_empty());
    let mut p = lower_program(&velo_sema::analyze(&m)).unwrap();
    let called = |p: &Program| ops(p).any(|op| matches!(op,Op::Call(id,_) if id=="scale"));
    optimize(&mut p, OptLevel::O0).unwrap();
    assert!(called(&p));
    let mut plain = lower(&src);
    optimize(&mut plain, OptLevel::O2).unwrap();
    assert!(called(&plain));
    optimize(&mut p, OptLevel::O2).unwrap();
    verify(&p).unwrap();
    assert!(!called(&p));
}

#[test]
fn compile_time_prime_table_lowers_to_immutable_native_words_at_o0() {
    let p = lower(include_str!("../../../examples/stage13/ctfe.vl"));
    assert!(!p.functions.contains_key("stats"));
    assert!(ops(&p).any(|op| matches!(op, Op::Const(108))));
    let bytes = ops(&p)
        .find_map(|op| match op {
            Op::Data(data) if data.len() == 256 * 8 => Some(data),
            _ => None,
        })
        .expect("no static prime table");
    for (n, word) in bytes.chunks_exact(8).enumerate() {
        let prime = n >= 2 && (2..n).all(|d| n % d != 0);
        assert_eq!(i64::from_ne_bytes(word.try_into().unwrap()), prime as i64);
    }
}

#[test]
fn constant_expressions_fold_without_capturing_same_named_runtime_locals() {
    let p = lower(
        "const N:Int=20\ncomptime fn twice(x:Int)->Int:\n    return x+x\nfn main():\n    print(twice(N+1))\n",
    );
    assert!(ops(&p).any(|op| matches!(op, Op::Const(42))));
    assert!(!p.functions.contains_key("twice"));
    let p = lower(
        "const N:Int=20\ncomptime fn twice(x:Int)->Int:\n    return x+x\nfn main():\n    var N=12\n    print(twice(N+1))\n",
    );
    assert!(p.functions.contains_key("twice"));
}

#[test]
fn comptime_literal_call_lowers_to_a_constant_before_optimization() {
    let mut p = lower(
        "comptime fn twice[T](x:T) -> T:\n    return x+x\nfn main():\n    print(twice(21))\n",
    );
    optimize(&mut p, OptLevel::O0).unwrap();
    assert!(ops(&p).any(|op| matches!(op, Op::Const(42))));
    assert!(!p.functions.contains_key("twice[Int]"));
    let dynamic = lower(
        "comptime fn twice[T](x:T) -> T:\n    return x+x\nfn main():\n    var x=21\n    print(twice(x))\n",
    );
    assert!(dynamic.functions.contains_key("twice[Int]"));
}

#[test]
fn optional_comptime_folding_preserves_destructor_side_effects() {
    let p = lower(
        r#"struct Guard:
    id: Int
impl Guard:
    fn __drop__(mut self):
        print(self.id)
comptime fn use_guard(i: Int) -> Int:
    let resource = Guard(i)
    return resource.id
fn main():
    print(use_guard(42))
"#,
    );
    assert!(p.functions.contains_key("use_guard"));
    assert!(ops(&p).any(|op| matches!(op,Op::Call(id,_) if id.ends_with(".__drop__"))));
}

#[test]
fn comptime_never_discards_side_effects_or_executes_a_trap_early() {
    let p = lower(
        "comptime fn write(x:Int) -> Int:\n    print(x)\n    return x\ncomptime fn inv(x:Int) -> Int:\n    return 1 / x\nfn main():\n    print(write(1))\n    if false:\n        print(inv(0))\n",
    );
    assert!(p.functions.contains_key("write"));
    assert!(p.functions.contains_key("inv"));
}

#[test]
fn lifted_functions_call_static_symbols_with_no_closure_objects() {
    let p = lower(
        "fn main():\n    seed = 7\n    fn plus(x: Int = 2) -> Int:\n        return seed + x\n    print(plus())\n",
    );
    assert!(
        ops(&p).any(|op| matches!(op,Op::Call(id,args) if id.ends_with("_plus") && args.len()==2))
    );
    assert!(!ops(&p).any(|op| matches!(
        op,
        Op::Indirect(..) | Op::FuncAddr(_) | Op::Stack { .. } | Op::Retain(_) | Op::Release(_)
    )));
}

#[test]
fn forwarding_borrowed_containers_has_no_arc_or_copy() {
    let p = lower(
        "fn size(x: Vec[Int]) -> Int:\n    return x.len()\nfn forward(x: Vec[Int]) -> Int:\n    return size(x)\nfn main():\n    print(forward([42]))\n",
    );
    let calls: Vec<_> = p.functions["forward"]
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter().map(|i| &i.op))
        .collect();
    assert!(
        calls
            .iter()
            .any(|op| matches!(op,Op::Call(id,args) if id=="size" && args==&[0]))
    );
    assert!(
        !calls
            .iter()
            .any(|op| matches!(op, Op::Retain(_) | Op::Release(_) | Op::Stack { .. }))
    );
}

#[test]
fn inline_fields_and_tail_padding_are_part_of_the_layout() {
    let a = analyze(include_str!("../../../examples/stage6/records.vl"));
    let layout = |n: &str| record_layout(&a, &Ty::Named(n.to_string(), vec![])).unwrap();
    let e = layout("Entry");
    assert_eq!((e.size, e.align), (24, 8));
    assert_eq!(
        [e.offsets["flag"], e.offsets["count"], e.offsets["label"]],
        [0, 8, 16]
    );
    assert_eq!(e.references, [16]);
    let table = layout("Table");
    assert_eq!((table.size, table.align), (40, 8));
    assert_eq!(
        [
            table.offsets["valid"],
            table.offsets["entry"],
            table.offsets["marker"]
        ],
        [0, 8, 32]
    );
    assert_eq!(table.references, [24]);
}

#[test]
fn loop_carried_values_reach_block_parameters() {
    let p = lower(include_str!("../../../examples/stage6/sort.vl"));
    let blocks = &p.functions["main"].blocks;
    assert!(blocks.iter().enumerate().any(|(n, b)| matches!(&b.term,
        Term::Jump(to,args) if *to<n && !args.is_empty() && blocks[*to].params.len()==args.len())));
    assert!(ops(&p).any(|op| matches!(op,Op::Runtime(n,_,_) if n=="velo_words_set")));
}

#[test]
fn swapping_two_scalars_only_reverses_ssa_uses() {
    let p = lower("fn main():\n    var a, b = 7, 9\n    a, b = b, a\n    print(a - b)\n");
    let entry = &p.functions["main"].blocks[0];
    let [a, b, sub, ..] = entry.insts.as_slice() else {
        panic!("missing subtraction")
    };
    assert!(matches!(a.op, Op::Const(7)));
    assert!(matches!(b.op, Op::Const(9)));
    assert!(matches!(sub.op, Op::Binary(velo_ir::Bin::Sub, l, r) if l == b.id && r == a.id));
    assert!(!ops(&p).any(|op| matches!(
        op,
        Op::Stack { .. } | Op::Store(..) | Op::Load(..) | Op::Retain(_) | Op::Release(_)
    )));
}

#[test]
fn directly_unpacked_multi_return_avoids_tuple_allocation() {
    let p = lower(
        "fn split(x: Int) -> (Int, Int, Bool):\n    return x / 2, x % 2, x > 0\nfn main():\n    a, b, ok = split(9)\n    if ok:\n        print(a + b)\n",
    );
    assert!(p.functions.contains_key("split$unpack"));
    assert!(!ops(&p).any(|op| matches!(op, Op::Runtime(n, ..) if n == "velo_record_new")));
}

#[test]
fn swapping_owned_records_needs_no_copies_or_arc_operations() {
    let p = lower(
        "struct Pair:\n    n: Int\nfn main():\n    var a, b = Pair(1), Pair(2)\n    a, b = b, a\n",
    );
    assert_eq!(
        ops(&p)
            .filter(|op| matches!(op, Op::Runtime(n, ..) if n == "velo_record_new"))
            .count(),
        2
    );
    assert_eq!(ops(&p).filter(|op| matches!(op, Op::Retain(_))).count(), 0);
    let allocated: Vec<_> = p.functions["main"]
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(&i.op, Op::Runtime(n, ..) if n == "velo_record_new"))
        .map(|i| i.id)
        .collect();
    let released: Vec<_> = ops(&p)
        .filter_map(|op| match op {
            Op::Release(id) => Some(*id),
            _ => None,
        })
        .collect();
    // Locals are cleaned up in reverse order, b then a. Their values changed hands.
    assert_eq!(allocated, released);
}

#[test]
fn divmod_consumes_its_operands_once_and_uses_native_arithmetic() {
    let p = lower(
        "fn n() -> Int:\n    return 13\nfn main():\n    a, b = divmod(n(), 5)\n    print(a + b)\n",
    );
    assert_eq!(
        ops(&p)
            .filter(|op| matches!(op, Op::Call(n, _) if n == "n"))
            .count(),
        1
    );
    assert!(ops(&p).any(|op| matches!(op, Op::Binary(velo_ir::Bin::Div, ..))));
    assert!(ops(&p).any(|op| matches!(op, Op::Binary(velo_ir::Bin::Rem, ..))));
    assert!(!ops(&p).any(|op| matches!(op, Op::Runtime(n, ..) if n == "velo_record_new")));
}

#[test]
fn monomorphized_container_calls_reach_both_concrete_bodies() {
    let p = lower(include_str!("../../../examples/stage6/generics.vl"));
    for target in ["pair[Int]", "pair[String]"] {
        assert!(p.functions.contains_key(target), "{:?}", p.functions.keys());
        assert!(ops(&p).any(|op| matches!(op,Op::Call(n,_) if n==target)));
    }
    assert!(!p.functions.contains_key("pair"));
}

#[test]
fn virtuals_are_addressable_and_struct_methods_are_direct() {
    let p = lower(include_str!("../../../examples/stage6/dispatch.vl"));
    assert!(ops(&p).any(|op| matches!(op,Op::Indirect(_,args) if args.len()==2)));
    assert!(ops(&p).any(|op| matches!(op,Op::FuncAddr(n) if n.contains("scaled"))));
    let p = lower(include_str!("../../../examples/stage6/methods.vl"));
    assert!(ops(&p).any(|op| matches!(op, Op::Call(id, _) if id.contains("make"))));
    assert!(!ops(&p).any(|op| matches!(op, Op::Indirect(..))));
}

#[test]
fn closures_take_a_hidden_environment_and_hold_references() {
    let p = lower(include_str!("../../../examples/stage6/functional.vl"));
    let (_, f) = p
        .functions
        .iter()
        .find(|(n, _)| n.starts_with("tag$lambda"))
        .unwrap();
    assert_eq!(f.blocks[0].params.len(), 2);
    assert!(ops(&p).any(|op| matches!(op, Op::Retain(_))));
    assert!(ops(&p).any(|op| matches!(op, Op::Release(_))));
    assert!(ops(&p).any(|op| matches!(op,Op::Indirect(_,args) if args.len()==2)));
}

#[test]
fn lowering_follows_the_entrypoint_and_refuses_erroneous_input() {
    let p = lower("async fn unused() -> Int:\n    return 7\nfn main():\n    print(1)\n");
    assert_eq!(p.functions.len(), 1);
    let m = velo_parser::parse("fn main():\n    let x: Bool = 4\n").unwrap();
    let a = velo_sema::analyze(&m);
    let d = lower_program(&a).unwrap_err();
    assert_eq!(d.span, a.diagnostics[0].span);
    assert!(lower_program(&analyze("fn other():\n    print(1)\n")).is_err());
}

#[test]
fn deferred_calls_run_on_both_normal_and_error_exits() {
    let p = lower(include_str!("../../../examples/stage6/exceptions.vl"));
    let f = &p.functions["divide"];
    let mut exits = 0;
    for b in &f.blocks {
        if matches!(b.term, Term::Return(_)) {
            exits += 1;
            assert!(
                b.insts
                    .iter()
                    .any(|i| matches!(&i.op,Op::Runtime(n,_,_) if n=="velo_print_word"))
            );
        }
    }
    assert_eq!(exits, 2);
}

#[test]
fn rectangular_multiply_uses_contiguous_payload_and_a_caller_slot() {
    let src = include_str!("../../../examples/stage13/matrix.vl");
    let a = analyze(src);
    let layout = record_layout(&a, &a.layouts["Matrix[Int, 2, 3]"].ty).unwrap();
    assert_eq!(
        (layout.size, layout.align, layout.offsets["data"]),
        (48, 8, 0)
    );
    assert!(layout.references.is_empty());
    let p = lower(src);
    assert!(
        ops(&p).any(|op| matches!(op,Op::Call(id,xs) if id.contains(".__mul__") && xs.len()==3))
    );
    assert!(ops(&p).any(|op| matches!(op, Op::Stack { size: 48, align: 8 })));
    assert!(!ops(&p).any(
        |op| matches!(op,Op::Runtime(id,..) if id.contains("record_new")||id.contains("words_"))
    ));
    assert!(!ops(&p).any(|op| matches!(op, Op::Retain(_) | Op::Release(_) | Op::Indirect(..))));
}

#[test]
fn inline_operator_snapshot_reduces_to_one_add() {
    let mut p = lower(
        r#"struct Metres:
    n: Int
impl Metres:
    @inline(always)
    fn __add__(self, rhs: Metres) -> Metres:
        return Metres(self.n + rhs.n)
fn sum(a: Int, b: Int) -> Int:
    return (Metres(a) + Metres(b)).n
fn main():
    print(sum(4, 5))
"#,
    );
    let before = &p.functions["sum"].blocks[0].insts;
    assert!(
        before
            .iter()
            .any(|i| matches!(&i.op,Op::Call(id,_) if id=="Metres.__add__"))
    );
    optimize(&mut p, OptLevel::O3).unwrap();
    verify(&p).unwrap();
    let ops = p.functions["sum"]
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .map(|i| &i.op)
        .collect::<Vec<_>>();
    assert!(
        matches!(&ops[..], [Op::Binary(velo_ir::Bin::Add, 0, 1)]),
        "{ops:?}"
    );
}

#[test]
fn branch_temperature_survives_cfg_changes_and_never_blocks_inlining() {
    let mut p = lower(
        r#"@inline(always)
fn abs(n: Int) -> Int:
    @likely
    if n >= 0:
        return n
    return -n
@inline(never)
fn keep(x: Int) -> Int:
    return x + 1
@cold
fn rare(x: Int) -> Int:
    return x - 1
fn f(x: Int) -> Int:
    @unlikely
    if x == 0:
        return rare(x)
    return keep(abs(x))
fn main():
    print(f(-4))
"#,
    );
    let Term::Branch(_, yes, _, no, _) = p.functions["abs"].blocks[0].term else {
        panic!()
    };
    assert!(!p.functions["abs"].blocks[yes].cold);
    assert!(p.functions["abs"].blocks[no].cold);
    assert!(p.functions["rare"].hints.cold);
    optimize(&mut p, OptLevel::O2).unwrap();
    verify(&p).unwrap();
    let f = &p.functions["f"];
    assert_eq!(f.blocks.iter().filter(|b| b.cold).count(), 2);
    let calls = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| match &i.op {
            Op::Call(id, _) => Some(id.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!calls.contains(&"abs") && calls.contains(&"rare") && calls.contains(&"keep"));
}

#[test]
fn immutable_local_comptime_table_needs_no_runtime_initialization_loop() {
    let p = lower(
        r#"fn main():
    let table: Array[Int, 32] = comptime:
        var data: Array[Int, 32] = [0] * 32
        for i in 0..32:
            data[i] = i * i
        return data
    print(table[10])
"#,
    );
    assert!(
        ops(&p)
            .any(|op| matches!(op,Op::Data(d) if d.len()==256 && d[80..88]==100i64.to_ne_bytes()))
    );
    assert!(!ops(&p).any(|op| matches!(
        op,
        Op::Stack { .. } | Op::Store(..) | Op::Binary(velo_ir::Bin::Lt, ..)
    )));
}
