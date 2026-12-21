use super::*;
use crate::testing::{block, check_pass, function, main, run};
use Bin::*;
use Op::*;
use Term::*;

fn rotations(n: i64) -> Program {
    let mut p = main(vec![block(
        &[],
        [
            (0, Const(n)),
            (1, Const(5)),
            (2, Const(9)),
            (3, Call("rotate".into(), vec![0, 1, 2])),
        ],
        Return(3),
    )]);
    p.functions.insert(
        "rotate".into(),
        function(vec![
            block(&[0, 1, 2], [], Branch(0, 1, vec![], 2, vec![])),
            block(
                &[],
                [
                    (3, Const(1)),
                    (4, Binary(Sub, 0, 3)),
                    (5, Call("rotate".into(), vec![4, 2, 1])),
                ],
                Return(5),
            ),
            block(&[], [], Return(1)),
        ]),
    );
    p
}

#[test]
fn tco_snapshot_preserves_parallel_arguments_and_runs_deep_recursion() {
    let mut p = rotations(3);
    assert_eq!(run(&p), 9);
    let f = p.functions.get_mut("rotate").unwrap();
    tco("rotate", f);
    assert_eq!(
        f.blocks,
        vec![
            block(&[6, 7, 8], [], Jump(3, vec![6, 7, 8])),
            block(
                &[],
                [(3, Const(1)), (4, Binary(Sub, 0, 3))],
                Jump(3, vec![4, 2, 1])
            ),
            block(&[], [], Return(1)),
            block(&[0, 1, 2], [], Branch(0, 1, vec![], 2, vec![])),
        ]
    );
    assert_eq!(run(&p), 9);
    p.functions.get_mut("main").unwrap().blocks[0].insts[0].op = Const(1_000_000);
    assert_eq!(run(&p), 5);
}

#[test]
fn tco_forwards_phi_and_unit_returns() {
    let mut p = rotations(9);
    let f = p.functions.get_mut("rotate").unwrap();
    f.blocks[1].term = Jump(3, vec![5]);
    f.blocks[2].term = Jump(3, vec![1]);
    f.blocks.push(block(&[6], [], Return(6)));
    f.next_value = 7;
    assert_eq!(run(&p), 9);
    tco("rotate", p.functions.get_mut("rotate").unwrap());
    assert!(!calls(&p.functions["rotate"], "rotate"));
    assert_eq!(run(&p), 9);

    let mut p = rotations(7);
    let f = p.functions.get_mut("rotate").unwrap();
    f.blocks[0].insts.push(Inst {
        id: 6,
        op: Const(0),
    });
    f.next_value = 7;
    f.blocks[1].term = Jump(2, vec![]);
    f.blocks[2].term = Return(6);
    assert_eq!(run(&p), 0);
    tco("rotate", p.functions.get_mut("rotate").unwrap());
    assert!(!calls(&p.functions["rotate"], "rotate"));
    assert_eq!(run(&p), 0);
}

#[test]
fn tco_skips_only_constant_materialization_in_unit_epilogues() {
    let mut p = rotations(7);
    let f = p.functions.get_mut("rotate").unwrap();
    f.blocks[1].insts.push(Inst {
        id: 6,
        op: Const(0),
    });
    f.blocks[1].term = Return(6);
    f.blocks[2].insts.push(Inst {
        id: 7,
        op: Const(0),
    });
    f.blocks[2].term = Return(7);
    f.next_value = 8;
    let mut different = f.clone();
    different.blocks[2].insts[0].op = Const(3);
    tco("rotate", &mut different);
    assert!(
        calls(&different, "rotate"),
        "different return values must not be folded"
    );
    tco("rotate", f);
    assert!(!calls(f, "rotate"));
    p.functions.get_mut("main").unwrap().blocks[0].insts[0].op = Const(1_000_000);
    assert_eq!(run(&p), 0);
}

#[test]
fn tco_skips_cleanup_non_tail_calls_and_stack_references() {
    for op in [
        Release(1),
        Call("Guard.__drop__".into(), vec![1]),
        Binary(Add, 5, 3),
    ] {
        let mut f = rotations(3).functions.remove("rotate").unwrap();
        f.blocks[1].insts.push(Inst { id: 6, op });
        f.next_value = 7;
        let before = f.clone();
        tco("rotate", &mut f);
        assert_eq!(f, before);
    }
    let mut f = rotations(3).functions.remove("rotate").unwrap();
    f.blocks[0].insts.push(Inst {
        id: 6,
        op: Stack { size: 8, align: 8 },
    });
    f.next_value = 7;
    let before = f.clone();
    tco("rotate", &mut f);
    assert_eq!(f, before);
}

fn counted(begin: i64, end: i64, stride: i64, cmp: Bin) -> Vec<BasicBlock> {
    vec![
        block(
            &[],
            [
                (0, Const(begin)),
                (1, Const(end)),
                (2, Const(stride)),
                (3, Const(0)),
            ],
            Jump(1, vec![0, 3]),
        ),
        block(
            &[4, 5],
            [(6, Binary(cmp, 4, 1))],
            Branch(6, 2, vec![], 3, vec![]),
        ),
        block(
            &[],
            [(7, Binary(Add, 4, 5)), (8, Binary(Add, 4, 2))],
            Jump(1, vec![8, 7]),
        ),
        block(&[], [], Return(5)),
    ]
}

#[test]
fn full_unroll_snapshot_eliminates_the_back_edge() {
    check_pass(
        |f| unroll(f, OptLevel::O2),
        counted(2, 5, 1, Lt),
        vec![
            block(
                &[],
                [
                    (0, Const(2)),
                    (1, Const(5)),
                    (2, Const(1)),
                    (3, Const(0)),
                    (9, Binary(Add, 0, 3)),
                    (10, Binary(Add, 0, 2)),
                    (11, Binary(Add, 10, 9)),
                    (12, Const(2)),
                    (13, Binary(Add, 0, 12)),
                    (14, Binary(Add, 13, 11)),
                    (15, Const(3)),
                    (16, Binary(Add, 0, 15)),
                ],
                Jump(1, vec![16, 14]),
            ),
            block(&[4, 5], [(6, Binary(Lt, 4, 1))], Jump(2, vec![])),
            block(&[], [], Return(5)),
        ],
        9,
    );
}

#[test]
fn partial_unroll_snapshot_uses_four_or_eight_lanes_then_the_original_tail() {
    fn four(f: &mut Function) {
        unroll(f, OptLevel::O2)
    }
    fn eight(f: &mut Function) {
        unroll(f, OptLevel::O3)
    }
    for (factor, pass) in [(4, four as fn(&mut Function)), (8, eight)] {
        let before = counted(0, 23, 1, Lt);
        let mut after = before.clone();
        after[0].insts.push(Inst {
            id: 9,
            op: Const(24 - factor),
        });
        after[0].term = Jump(4, vec![0, 3]);
        after.push(block(
            &[10, 11],
            [(12, Binary(Lt, 10, 9))],
            Branch(12, 5, vec![], 1, vec![10, 11]),
        ));
        let mut lanes = vec![
            (13, Binary(Add, 10, 11)),
            (14, Binary(Add, 10, 2)),
            (15, Binary(Add, 14, 13)),
            (16, Const(2)),
            (17, Binary(Add, 10, 16)),
            (18, Binary(Add, 17, 15)),
            (19, Const(3)),
            (20, Binary(Add, 10, 19)),
            (21, Binary(Add, 20, 18)),
            (22, Const(4)),
            (23, Binary(Add, 10, 22)),
        ];
        let carry = if factor == 4 {
            vec![23, 21]
        } else {
            lanes.extend([
                (24, Binary(Add, 23, 21)),
                (25, Const(5)),
                (26, Binary(Add, 10, 25)),
                (27, Binary(Add, 26, 24)),
                (28, Const(6)),
                (29, Binary(Add, 10, 28)),
                (30, Binary(Add, 29, 27)),
                (31, Const(7)),
                (32, Binary(Add, 10, 31)),
                (33, Binary(Add, 32, 30)),
                (34, Const(8)),
                (35, Binary(Add, 10, 34)),
            ]);
            vec![35, 33]
        };
        after.push(block(&[], lanes, Jump(4, carry)));
        check_pass(pass, before, after, 253);
    }
}

#[test]
fn dynamic_groups_cover_every_tail_and_extreme_bounds_without_new_traps() {
    for (stride, cmp, edge) in [(1, Lt, i64::MIN), (-1, Gt, i64::MAX)] {
        let mut f = function(counted(0, 0, stride, cmp));
        f.blocks[0].insts.remove(1);
        f.blocks[0].params.push(1);
        let mut p = main(vec![block(
            &[],
            [(0, Const(0)), (1, Call("sum".into(), vec![0]))],
            Return(1),
        )]);
        p.functions.insert("sum".into(), f);
        let mut q = p.clone();
        unroll(q.functions.get_mut("sum").unwrap(), OptLevel::O3);
        assert_eq!(q.functions["sum"].blocks.len(), 7);
        for end in (0..18).map(|n| n * stride).chain([edge]) {
            for current in [&mut p, &mut q] {
                current.functions.get_mut("main").unwrap().blocks[0].insts[0].op = Const(end);
            }
            assert_eq!(run(&p), run(&q), "{stride} to {end}");
        }
    }
}

#[test]
fn descending_closed_reversed_and_empty_loops() {
    for (mut before, expected) in [
        (counted(9, 3, -2, Ge), 24),
        (counted(1, 9, 3, Le), 12),
        (counted(10, -1, 1, Lt), 0),
        (counted(0, 70, 3, Lt), 828),
    ] {
        if expected == 12 {
            before[1].insts[0].op = Binary(Ge, 1, 4);
        }
        let mut p = main(before);
        assert_eq!(run(&p), expected);
        let f = p.functions.get_mut("main").unwrap();
        unroll(f, OptLevel::O3);
        assert_ne!(f.blocks.len(), 4);
        assert_eq!(run(&p), expected);
    }
}

#[test]
fn preserve_side_exits_frame_identity_and_growth_budget() {
    let mut branch = counted(0, 6, 1, Lt);
    branch[2].term = Branch(5, 1, vec![8, 7], 3, vec![]);
    let mut stack = counted(0, 6, 1, Lt);
    stack[2].insts.push(Inst {
        id: 9,
        op: Stack { size: 8, align: 8 },
    });
    let mut heavy = counted(0, 22, 1, Lt);
    heavy[2].insts.extend((9..80).map(|id| Inst {
        id,
        op: Binary(Add, 4, 5),
    }));
    let mut packed = counted(0, 6, 1, Lt);
    packed[0].insts.push(Inst {
        id: 9,
        op: Stack {
            size: 32,
            align: 32,
        },
    });
    packed[2].insts.push(Inst {
        id: 10,
        op: Simd(SimdKind::F64x4, SimdOp::Splat, vec![9, 0]),
    });
    for before in [branch, stack, heavy, packed] {
        let mut p = main(before);
        let original = p.clone();
        let expected = run(&p);
        unroll(p.functions.get_mut("main").unwrap(), OptLevel::O3);
        assert_eq!(original, p);
        assert_eq!(run(&p), expected);
    }
}

fn calls(f: &Function, name: &str) -> bool {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.op, Call(n,_) if n==name))
}

fn packed(row: bool, offset: i64, bound: i64) -> Program {
    let index = if row { "offset + i" } else { "i" };
    let source = format!(
        r#"from std.simd import f64x4
@inline(never)
fn inner(a: Vec[Float], b: Vec[Float], offset: Int, n: Int) -> Float:
    var i = 0
    var x = f64x4.splat(0.0)
    while i < n:
        let u = f64x4.load_aligned(a, {index})
        let v = f64x4.load_aligned(b, {index})
        x = u.fma(v, x)
        i = i + 4
    return x.reduce_sum()
fn main():
    let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]
    let b = [2.0] * 12
    print(inner(a, b, {offset}, {bound}))
"#
    );
    let ast = velo_parser::parse(&source).unwrap();
    let a = velo_sema::analyze(&ast);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let mut p = velo_ir::lower_program(&a).unwrap();
    for b in &mut p.functions.get_mut("main").unwrap().blocks {
        for i in &mut b.insts {
            if let Runtime(n, args, _) = &i.op {
                if n == "velo_print_word" {
                    b.term = Return(args[0]);
                    i.op = Const(0);
                }
            }
        }
    }
    for pass in crate::pipeline(OptLevel::O3, crate::Options::default()) {
        if pass == crate::Pass::SimdLicm {
            break;
        }
        pass.run(&mut p).unwrap();
    }
    p
}

fn packed_snapshot(blocks: &[BasicBlock]) -> [usize; 6] {
    let mut fields = [0; 6];
    for block in blocks {
        fields[0] += usize::from(matches!(block.term, Branch(..)));
        for i in &block.insts {
            match &i.op {
                Runtime(n, ..) if n == "velo_words_len" => fields[1] += 1,
                Runtime(n, ..) if n == "velo_words_data" => fields[2] += 1,
                Retain(_) | Release(_) => fields[3] += 1,
                Simd(_, SimdOp::Load, _) => fields[4] += 1,
                Simd(_, SimdOp::Fma, _) => fields[5] += 1,
                _ => {}
            }
        }
    }
    fields
}

#[test]
fn simd_licm_snapshot_hoists_guards_and_preserves_the_original_slow_path() {
    for (row, offset, bound, expected) in [
        (false, 0, 8, 72.0f64),
        (true, 4, 5, 136.0),
        (true, -1, 0, 0.0),
    ] {
        let mut p = packed(row, offset, bound);
        assert_eq!(run(&p), expected.to_bits() as i64);
        let f = p.functions.get_mut("inner").unwrap();
        let original = f.blocks.clone();
        assert_eq!(
            packed_snapshot(&original),
            [5, 2, 2, if row { 4 } else { 0 }, 2, 1]
        );
        simd_licm(f);
        let next = original.len();
        assert_eq!(f.blocks.len(), next + 5, "{f:#?}");
        assert_eq!(&f.blocks[1..next], &original[1..]);
        assert_eq!(
            packed_snapshot(&f.blocks[next..next + 3]),
            [2, 2, 2, 0, 0, 0]
        );
        assert_eq!(packed_snapshot(&f.blocks[next + 3..]), [1, 0, 0, 0, 2, 1]);
        assert_eq!(run(&p), expected.to_bits() as i64);
    }
}

#[test]
fn simd_licm_routes_misaligned_or_incomplete_packs_to_the_checked_loop() {
    for (offset, bound, expected) in [
        (0, 1, 1),
        (4, 8, 1),
        (4, 9, -1),
        (1, 4, -1),
        (0, 0, -1),
        (0, i64::MAX, -1),
        (i64::MAX, 8, -1),
        (-i64::MAX, 8, -1),
    ] {
        let mut p = packed(true, offset, bound);
        let f = p.functions.get_mut("inner").unwrap();
        let checks = f.blocks.len();
        simd_licm(f);
        // 用两个返回值观测版本选择，不执行测试中故意构造的非法访问。
        for (block, route) in [(1, -1), (checks + 2, 1)] {
            let id = f.next_value;
            f.next_value += 1;
            f.blocks[block].insts.push(Inst {
                id,
                op: Const(route),
            });
            f.blocks[block].term = Return(id);
        }
        assert_eq!(run(&p), expected, "offset={offset} bound={bound}");
    }
}

#[test]
fn simd_licm_rejects_calls_and_unbalanced_borrows() {
    for op in [
        Runtime("velo_timer_now_ns".into(), vec![], Ret::I64),
        Retain(0),
    ] {
        let mut p = packed(true, 4, 8);
        let f = p.functions.get_mut("inner").unwrap();
        let body = f
            .blocks
            .iter_mut()
            .find(|b| {
                b.insts
                    .iter()
                    .any(|i| matches!(i.op, Simd(_, SimdOp::Load, _)))
            })
            .unwrap();
        body.insts.push(Inst {
            id: f.next_value,
            op,
        });
        f.next_value += 1;
        let saved = f.clone();
        simd_licm(f);
        assert_eq!(f, &saved);
    }
}

#[test]
fn real_source_for_and_tail_call_survive_all_other_passes() {
    let src = r#"@inline(never)
fn seq(n: Int, a: Int, b: Int) -> Int:
    if n == 0:
        return a
    return seq(n - 1, b, a + b)
@inline(never)
fn small() -> Int:
    var s = 0
    for i in 0..5:
        s = s + i
    return s
fn main():
    print(seq(10, 0, 1) + small())
"#;
    let ast = velo_parser::parse(src).unwrap();
    let a = velo_sema::analyze(&ast);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let mut p = velo_ir::lower_program(&a).unwrap();
    for b in &mut p.functions.get_mut("main").unwrap().blocks {
        for i in &mut b.insts {
            if let Runtime(n, args, _) = &i.op {
                if n == "velo_print_word" {
                    b.term = Return(args[0]);
                    i.op = Const(0);
                }
            }
        }
    }
    assert!(calls(&p.functions["seq"], "seq"));
    assert_eq!(run(&p), 65);
    for level in [OptLevel::O2, OptLevel::O3] {
        let mut q = p.clone();
        crate::optimize(&mut q, level).unwrap();
        assert!(!calls(&q.functions["seq"], "seq"));
        assert!(
            q.functions["small"]
                .blocks
                .iter()
                .all(|b| !matches!(b.term, Branch(..)))
        );
        assert_eq!(run(&q), 65);
    }
}
