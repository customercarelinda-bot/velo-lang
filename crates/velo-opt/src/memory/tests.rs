use super::*;
use crate::testing::{block, check_pass, main, run};
use Op::*;
use Term::*;
use Width::*;

fn parse_program(text: &str) -> Program {
    let rt = |name: &str, args| Runtime(name.into(), args, Ret::I64);
    main(vec![
        block(
            &[],
            [
                (0, Data(text.as_bytes().to_vec())),
                (1, Const(text.len() as i64)),
                (2, rt("velo_str_new", vec![0, 1])),
                (3, Const(1)),
                (4, Retain(2)),
                (5, rt("velo_str_slice", vec![2, 3, 1])),
            ],
            Branch(5, 1, vec![], 4, vec![]),
        ),
        block(
            &[],
            [
                (6, Release(2)),
                (7, rt("velo_std_str_parse_int", vec![5])),
                (8, Release(5)),
                (9, Load(7, 16, I64)),
                (10, Binary(Bin::Eq, 9, 3)),
            ],
            Branch(10, 2, vec![], 3, vec![]),
        ),
        block(
            &[],
            [(11, Load(7, 24, I64)), (12, Release(7)), (13, Release(2))],
            Return(11),
        ),
        block(
            &[],
            [
                (14, Load(7, 24, I64)),
                (15, Retain(14)),
                (16, Release(7)),
                (17, rt("velo_str_len", vec![14])),
                (18, Release(14)),
                (19, Release(2)),
            ],
            Return(17),
        ),
        block(&[], [], Unreachable),
    ])
}

#[test]
fn parse_immediate_result_avoids_slice_and_record_without_losing_errors() {
    for text in ["x -98 ", "x+456", "x99z", "x9223372036854775808", "x"] {
        let mut p = parse_program(text);
        let expected = run(&p);
        transform(&mut p, arc);
        transform(&mut p, crate::cfg::dce);
        transform(&mut p, scalar_parse);
        let calls: Vec<_> = p.functions["main"]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| {
                if let Runtime(name, ..) = &i.op {
                    Some(name.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert!(calls.contains(&"velo_str_try_parse_i64"));
        assert!(!calls.contains(&"velo_str_slice"));
        assert_eq!(run(&p), expected);
    }
}

#[test]
fn integer_parse_with_another_slice_user_keeps_the_slice() {
    for input in ["v42", "vbad"] {
        let mut p = parse_program(input);
        // Model one additional string use before a direct parse. The
        // parse may return on the stack even when its input cannot fuse.
        let f = p.functions.get_mut("main").unwrap();
        let id = f.next_value;
        f.next_value += 1;
        f.blocks[1].insts.insert(
            1,
            Inst {
                id,
                op: Runtime("velo_str_len".into(), vec![5], Ret::I64),
            },
        );
        let expected = run(&p);
        transform(&mut p, scalar_parse);
        let calls = |name: &str| {
            p.functions["main"]
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| matches!(&i.op, Runtime(n,..) if n == name))
        };
        assert!(calls("velo_str_slice"));
        assert!(calls("velo_str_try_parse_i64"));
        assert_eq!(run(&p), expected);
    }
}

#[test]
fn a_map_copies_a_short_stack_key_even_if_the_slot_is_reused() {
    let mut p = source(
        "fn answer() -> Int:\n    let table: Map[String, Int] = Map.new()\n    for i in 0..4:\n        line = \"abcd\"\n        key = line[:2]\n        table.insert(key, i)\n    match table.get(\"ab\"):\n        case Some(value):\n            return value\n        case none:\n            return -1",
    );
    transform(&mut p, short_keys);
    assert!(ops(&p).any(|op| matches!(op,Runtime(n,..) if n=="velo_str_inline_slice")));
    assert_eq!(run(&p), 3);
}

#[test]
fn a_key_also_stored_as_a_value_keeps_its_arc_handle() {
    let mut p = source(
        "fn answer() -> Int:\n    let table: Map[String, String] = Map.new()\n    key = \"xyz\"[:2]\n    table.insert(key, key)\n    return table.len()",
    );
    transform(&mut p, short_keys);
    assert!(!ops(&p).any(|op| matches!(op,Runtime(n,..) if n=="velo_str_inline_slice")));
    assert_eq!(run(&p), 1);
}

#[test]
fn integer_result_observed_elsewhere_keeps_owning_record() {
    let mut p = parse_program("v15");
    let f = p.functions.get_mut("main").unwrap();
    let id = f.next_value;
    f.next_value += 1;
    f.blocks[2].insts.insert(
        0,
        Inst {
            id,
            op: Runtime("velo_arc_strong_count".into(), vec![7], Ret::I64),
        },
    );
    f.blocks[2].term = Return(id);
    let original = p.functions["main"].blocks.clone();
    transform(&mut p, scalar_parse);
    assert_eq!(p.functions["main"].blocks, original);
    assert_eq!(run(&p), 1);
}

/// 两条控制流都要更新 x，y 可以在支配它的块里直接复用。
#[test]
fn sroa_inserts_only_live_fields() {
    for cond in [0, 1] {
        let before = vec![
            block(
                &[],
                [
                    (0, Const(cond)),
                    (1, Stack { size: 16, align: 8 }),
                    (2, Const(2)),
                    (3, Store(1, 8, 2, I64)),
                ],
                Branch(0, 1, vec![], 2, vec![]),
            ),
            block(
                &[],
                [(4, Const(5)), (5, Store(1, 0, 4, I64))],
                Jump(3, vec![]),
            ),
            block(
                &[],
                [(6, Const(10)), (7, Store(1, 0, 6, I64))],
                Jump(3, vec![]),
            ),
            block(
                &[],
                [
                    (8, Load(1, 0, I64)),
                    (9, Load(1, 8, I64)),
                    (10, Binary(Bin::Add, 8, 9)),
                ],
                Return(10),
            ),
        ];
        let expected = vec![
            block(
                &[],
                [(0, Const(cond)), (2, Const(2)), (3, Const(0))],
                Branch(0, 1, vec![], 2, vec![]),
            ),
            block(&[], [(4, Const(5)), (5, Const(0))], Jump(3, vec![4])),
            block(&[], [(6, Const(10)), (7, Const(0))], Jump(3, vec![6])),
            block(&[11], [(10, Binary(Bin::Add, 11, 2))], Return(10)),
        ];
        check_pass(sroa, before, expected, if cond == 0 { 12 } else { 7 });
    }
}

#[test]
fn sroa_loop_header_gets_induction_phi() {
    let before = vec![
        block(
            &[],
            [
                (0, Stack { size: 8, align: 8 }),
                (1, Const(0)),
                (2, Store(0, 0, 1, I64)),
                (3, Const(13)),
                (4, Const(1)),
            ],
            Jump(1, vec![]),
        ),
        block(
            &[],
            [(5, Load(0, 0, I64)), (6, Binary(Bin::Lt, 5, 3))],
            Branch(6, 2, vec![], 3, vec![]),
        ),
        block(
            &[],
            [(7, Binary(Bin::Add, 5, 4)), (8, Store(0, 0, 7, I64))],
            Jump(1, vec![]),
        ),
        block(&[], [(9, Load(0, 0, I64))], Return(9)),
    ];
    let after = vec![
        block(
            &[],
            [(1, Const(0)), (2, Const(0)), (3, Const(13)), (4, Const(1))],
            Jump(1, vec![1]),
        ),
        block(
            &[10],
            [(6, Binary(Bin::Lt, 10, 3))],
            Branch(6, 2, vec![], 3, vec![]),
        ),
        block(
            &[],
            [(7, Binary(Bin::Add, 10, 4)), (8, Const(0))],
            Jump(1, vec![7]),
        ),
        block(&[], [], Return(10)),
    ];
    check_pass(sroa, before, after, 13);
}

#[test]
fn sroa_zero_extends_small_fields() {
    for (width, mask) in [(U8, 255), (U32, 4294967295)] {
        check_pass(
            sroa,
            vec![block(
                &[],
                [
                    (0, Stack { size: 8, align: 8 }),
                    (1, Const(-1)),
                    (2, Store(0, 0, 1, width)),
                    (3, Load(0, 0, width)),
                ],
                Return(3),
            )],
            vec![block(
                &[],
                [
                    (1, Const(-1)),
                    (4, Const(mask)),
                    (5, Binary(Bin::And, 1, 4)),
                    (2, Const(0)),
                ],
                Return(5),
            )],
            mask,
        );
    }
}

#[test]
fn sroa_preserves_escaping_overlapping_and_uninitialized_slots() {
    for access in [
        Store(0, 1, 1, U8),
        Store(0, 0, 1, U32),
        Load(0, 8, I64),
        Binary(Bin::Add, 0, 1),
    ] {
        let p = main(vec![block(
            &[],
            [
                (0, Stack { size: 16, align: 8 }),
                (1, Const(5)),
                (2, Store(0, 0, 1, I64)),
                (3, access),
                (4, Load(0, 0, I64)),
            ],
            Return(4),
        )]);
        let mut after = p.clone();
        sroa(after.functions.get_mut("main").unwrap());
        assert_eq!(p, after);
        crate::verify(&after).unwrap();
    }
}

#[test]
fn arc_cancellation_crosses_only_straight_line_edges() {
    let alloc = Runtime("velo_words_new".into(), vec![0], Ret::I64);
    let mut before = vec![
        block(
            &[],
            [(0, Const(0)), (1, alloc), (2, Retain(1))],
            Jump(1, vec![]),
        ),
        block(
            &[],
            [
                (3, Const(7)),
                (4, Release(1)),
                (5, Release(1)),
                (6, Binary(Bin::Add, 3, 4)),
            ],
            Return(6),
        ),
    ];
    let mut after = before.clone();
    after[0].insts[2].op = Const(0);
    after[1].insts[1].op = Const(0);
    check_pass(arc, before.clone(), after, 7);
    before[1].insts[0].op = Runtime("velo_arc_strong_count".into(), vec![1], Ret::I64);
    check_pass(arc, before.clone(), before, 2);
}

#[test]
fn escape_literal_and_filled_vectors_use_exactly_two_slots() {
    let vec_new = Runtime("velo_words_with_capacity".into(), vec![0, 1], Ret::I64);
    let before = vec![block(
        &[],
        [
            (0, Const(0)),
            (1, Const(2)),
            (2, vec_new),
            (3, Const(17)),
            (4, Const(21)),
            (5, Runtime("velo_words_push".into(), vec![2, 3], Ret::I32)),
            (6, Runtime("velo_words_push".into(), vec![2, 4], Ret::I32)),
            (7, Const(1)),
            (8, Runtime("velo_words_get".into(), vec![2, 7], Ret::I64)),
            (9, Release(2)),
        ],
        Return(8),
    )];
    let after = vec![block(
        &[],
        [
            (2, Stack { size: 16, align: 8 }),
            (3, Const(17)),
            (4, Const(21)),
            (5, Store(2, 0, 3, I64)),
            (6, Store(2, 8, 4, I64)),
            (8, Load(2, 8, I64)),
        ],
        Return(8),
    )];
    check_pass(escape, before, after, 21);

    let before = vec![block(
        &[],
        [
            (0, Const(7)),
            (1, Const(2)),
            (2, Runtime("velo_words_filled".into(), vec![0, 1], Ret::I64)),
            (3, Const(1)),
            (4, Runtime("velo_words_get".into(), vec![2, 3], Ret::I64)),
            (5, Release(2)),
        ],
        Return(4),
    )];
    let after = vec![block(
        &[],
        [
            (0, Const(7)),
            (2, Stack { size: 16, align: 8 }),
            (6, Store(2, 0, 0, I64)),
            (7, Store(2, 8, 0, I64)),
            (4, Load(2, 8, I64)),
        ],
        Return(4),
    )];
    check_pass(escape, before, after, 7);
}

#[test]
fn record_escape_preserves_constructor_zero_initialization() {
    let before = vec![block(
        &[],
        [
            (0, Const(8)),
            (1, Const(0)),
            (
                2,
                Runtime("velo_record_new".into(), vec![0, 1, 1], Ret::I64),
            ),
            (3, Load(2, 16, I64)),
            (4, Release(2)),
        ],
        Return(3),
    )];
    let after = vec![block(
        &[],
        [
            (2, Stack { size: 24, align: 8 }),
            (5, Const(0)),
            (6, Store(2, 16, 5, I64)),
            (3, Load(2, 16, I64)),
        ],
        Return(3),
    )];
    check_pass(escape, before, after, 0);
}

fn source(s: &str) -> Program {
    let s = &format!("{s}\nfn main():\n    answer()\n");
    let module = velo_parser::parse(s).unwrap_or_else(|d| panic!("{}", d.render("memory.vl", s)));
    let a = velo_sema::analyze(&module);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let mut p = velo_ir::lower_program(&a).unwrap();
    let entry = &mut p.functions.get_mut("main").unwrap().blocks[0];
    let answer = entry
        .insts
        .iter()
        .find(|i| matches!(&i.op,Call(n,_) if n=="answer"))
        .unwrap()
        .id;
    entry.term = Return(answer);
    p
}

fn transform(p: &mut Program, pass: fn(&mut Function)) {
    for f in p.functions.values_mut() {
        pass(f);
    }
    crate::verify(p).unwrap();
}

fn ops(p: &Program) -> impl Iterator<Item = &Op> {
    p.functions["answer"]
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter().map(|i| &i.op))
}

#[test]
fn mutable_local_struct_across_a_join_is_fully_scalar() {
    let mut p = source(
        r#"struct Point:
    x: Int
    y: Int
fn answer() -> Int:
    var point = Point(1, 2)
    if point.x > 0:
        point.y = 12
    return point.x + point.y
"#,
    );
    assert_eq!(run(&p), 13);
    assert!(ops(&p).any(|i| matches!(i, Runtime(n,..) if n=="velo_record_new")));
    transform(&mut p, escape);
    transform(&mut p, sroa);
    assert!(
        !ops(&p).any(|i| matches!(
            i,
            Runtime(_, ..) | Load(..) | Store(..) | Stack { .. } | Retain(_) | Release(_)
        )),
        "{p:?}"
    );
    assert_eq!(run(&p), 13);
}

#[test]
fn vec_alias_phi_dynamic_index_and_mutation_use_stack_without_losing_checks() {
    let mut p = source(
        r#"fn answer() -> Int:
    var values = [2, 3, 5, 7]
    var sum = 0
    for i in 0..values.len():
        values[i] = values[i] + 1
        sum = sum + values[i]
    return sum
"#,
    );
    assert_eq!(run(&p), 21);
    transform(&mut p, escape);
    assert!(
        !ops(&p).any(|i| matches!(i,Runtime(n,..) if n.starts_with("velo_words"))),
        "{p:?}"
    );
    assert!(ops(&p).any(|i| matches!(i, Stack { size: 32, .. })));
    assert!(ops(&p).any(|i| matches!(i, Binary(Bin::Ult, ..))));
    assert_eq!(run(&p), 21);
}

#[test]
fn unchecked_bounds_keeps_dynamic_vec_access_on_the_stack() {
    let original = source(
        r#"@inline(never)
fn lookup(i: Int) -> Int:
    let values = [2, 3, 5, 7]
    return values[i]
fn answer() -> Int:
    return lookup(2)
"#,
    );
    assert_eq!(run(&original), 5);
    for level in [OptLevel::O2, OptLevel::O3] {
        for unchecked_bounds in [false, true] {
            let mut p = original.clone();
            crate::optimize_with_options(
                &mut p,
                level,
                crate::Options {
                    unchecked_bounds,
                    verify_each: true,
                    ..Default::default()
                },
            )
            .unwrap();
            let mut ops = p.functions["lookup"]
                .blocks
                .iter()
                .flat_map(|b| b.insts.iter().map(|i| &i.op));
            assert!(ops.clone().any(|i| matches!(i, Stack { size: 32, .. })));
            assert!(
                !ops.clone()
                    .any(|i| matches!(i, Runtime(n, ..) if n.starts_with("velo_words")))
            );
            assert_eq!(
                ops.any(|i| matches!(i, Runtime(n, ..) if n == "velo_panic")),
                !unchecked_bounds
            );
            assert_eq!(run(&p), 5);
        }
    }
}

#[test]
fn dynamic_numeric_scratch_rewinds_on_early_and_normal_exits() {
    for n in [0, 123] {
        let mut p = source(&format!(
            "fn work(n: Int) -> Int:\n    xs = [7] * n\n    if n == 0:\n        return 0\n    return xs[n - 1] + xs.len()\nfn answer() -> Int:\n    return work({n})"
        ));
        let expected = run(&p);
        transform(&mut p, local_buffers);
        let f = &p.functions["work"];
        let operations = || f.blocks.iter().flat_map(|b| &b.insts);
        assert!(
            operations().any(|i| matches!(&i.op,Runtime(n,..) if n=="velo_region_words_filled"))
        );
        assert!(!operations().any(|i| matches!(i.op, Retain(_) | Release(_))));
        for b in &f.blocks {
            if matches!(b.term, Return(_)) {
                assert!(
                    matches!(b.insts.last().map(|i|&i.op),Some(Runtime(n,..)) if n=="velo_region_exit")
                );
            }
        }
        assert_eq!(run(&p), expected);
    }
}

#[test]
fn loop_scratch_rewinds_at_each_back_edge() {
    let mut p = source(
        "fn work(n: Int) -> Int:\n    var total = 0\n    for i in 0..n:\n        a = [i] * n\n        if i == 3:\n            continue\n        total = total + a[i]\n    return total\nfn answer() -> Int:\n    return work(9)",
    );
    transform(&mut p, local_buffers);
    let f = &p.functions["work"];
    let cfg = Cfg::new(f);
    let dom = Dominators::new(&cfg);
    let loops = crate::analysis::LoopInfo::new(&cfg, &dom);
    let lp = &loops.loops[0];
    let mut marks = 0;
    for (b, bb) in f.blocks.iter().enumerate() {
        for i in &bb.insts {
            if matches!(&i.op,Runtime(n,..) if n=="velo_region_enter") {
                marks += 1;
                assert!(lp.blocks.contains(&b));
                for &latch in &lp.latches {
                    assert!(dom.dominates(b, latch));
                    assert_eq!(cfg.succs[latch], [lp.header]);
                    assert!(
                        matches!(&f.blocks[latch].insts.last().unwrap().op,Runtime(n,args,_) if n=="velo_region_exit" && args==&[i.id])
                    );
                }
            }
            assert!(!matches!(i.op, Retain(_) | Release(_)));
        }
    }
    assert_eq!(marks, 1);
    assert_eq!(run(&p), 33);
}

#[test]
fn loop_buffer_with_side_exit_does_not_leak_region_mark() {
    let mut p = source(
        "fn work(n: Int) -> Int:\n    for i in 0..n:\n        a = [i] * n\n        if i == 3:\n            return a[i]\n    return 0\nfn answer() -> Int:\n    return work(9)",
    );
    transform(&mut p, local_buffers);
    assert!(
        !p.functions["work"]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.op,Runtime(n,..) if n.starts_with("velo_region_")))
    );
    assert_eq!(run(&p), 3);
}

#[test]
fn local_buffer_excludes_returned_vectors_and_reference_payloads() {
    let mut p = source(
        "fn give(n: Int) -> Vec[Int]:\n    return [0] * n\nfn answer() -> Int:\n    labels = [\"a\",\"b\"]\n    return labels.len() + give(4).len()",
    );
    transform(&mut p, local_buffers);
    assert!(
        !p.functions
            .values()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.op,Runtime(name,..) if name.starts_with("velo_region_")))
    );
    assert_eq!(run(&p), 6);
}

#[test]
fn escaping_or_dynamic_vectors_and_drop_hooks_keep_their_runtime_abi() {
    for (src, symbol, result) in [
        (
            r#"fn count(a: Vec[Int]) -> Int:
    return a.len()
fn answer() -> Int:
    let xs = [7, 8, 9]
    return count(xs)
"#,
            "velo_words_with_capacity",
            3,
        ),
        (
            r#"fn answer() -> Int:
    let xs = [1, 2]
    for i in 0..3:
        xs.push(i)
    return xs.len()
"#,
            "velo_words_with_capacity",
            5,
        ),
        (
            r#"struct Guard:
    code: Int
impl Guard:
    fn __drop__(mut self):
        self.code = 0
fn answer() -> Int:
    let x = Guard(77)
    return x.code
"#,
            "velo_record_new_with_drop",
            77,
        ),
        (
            r#"fn answer() -> Int:
    let texts = ["x", "y"]
    return texts.len()
"#,
            "velo_words_with_capacity",
            2,
        ),
    ] {
        let mut p = source(src);
        assert_eq!(run(&p), result);
        transform(&mut p, escape);
        assert!(
            ops(&p).any(|i| matches!(i,Runtime(n,..) if n==symbol)),
            "{p:?}"
        );
        assert_eq!(run(&p), result);
    }
}

#[test]
fn mixed_origins_at_a_phi_keep_both_allocations() {
    let mut p = source(
        r#"fn answer() -> Int:
    var xs = [9, 10]
    if xs.len() > 1:
        xs = [12]
    return xs[0]
"#,
    );
    assert_eq!(run(&p), 12);
    transform(&mut p, escape);
    assert_eq!(
        ops(&p)
            .filter(|i| matches!(i,Runtime(n,..) if n=="velo_words_with_capacity"))
            .count(),
        2
    );
    assert_eq!(run(&p), 12);
}

#[test]
fn a_guard_on_one_path_does_not_justify_a_raw_load_after_the_join() {
    let before = vec![
        block(
            &[],
            [
                (0, Const(6)),
                (1, Const(2)),
                (2, Runtime("velo_words_filled".into(), vec![0, 1], Ret::I64)),
                (3, Const(1)),
                (4, Binary(Bin::Sub, 1, 3)),
                (5, Binary(Bin::Ult, 4, 1)),
            ],
            Branch(5, 1, vec![], 2, vec![]),
        ),
        block(&[], [], Jump(2, vec![])),
        block(
            &[],
            [
                (6, Runtime("velo_words_get".into(), vec![2, 4], Ret::I64)),
                (7, Release(2)),
            ],
            Return(6),
        ),
    ];
    check_pass(escape, before.clone(), before, 6);
}
