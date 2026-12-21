//! 每个示例直接执行原 SSA 与优化后 SSA，并比较完整块序列。
use super::run;
use crate::testing::{self, block, check_pass, function, main};
use velo_ir::{Bin::*, Op::*, Term::*, Width::*};

#[test]
fn parallel_backedge_swap_reads_the_previous_iteration_and_preserves_the_invariant() {
    // 物理块序为入口、退出、回边、循环头。%4 和 %5 在回边上同时交换，
    // 放大系数 %7 原样回传，可以使用入口的 %3。
    let entry = block(
        &[],
        [(0, Const(1)), (1, Const(2)), (2, Const(0)), (3, Const(10))],
        Jump(3, vec![0, 1, 2, 3]),
    );
    let head = block(
        &[4, 5, 6, 7],
        [(8, Binary(Lt, 6, 0))],
        Branch(8, 2, vec![], 1, vec![]),
    );
    let latch = |scale| block(&[], [(9, Binary(Add, 6, 0))], Jump(3, vec![5, 4, 9, scale]));
    let exit = |scale| {
        block(
            &[],
            [(10, Binary(Mul, 4, scale)), (11, Binary(Add, 10, 5))],
            Return(11),
        )
    };
    check_pass(
        run,
        vec![entry.clone(), exit(7), latch(7), head.clone()],
        vec![entry, exit(3), latch(3), head],
        21,
    );
}

#[test]
fn parallel_edges_keep_distinct_arguments_and_non_rpo_dominators_are_visible() {
    for flag in [0, 1] {
        let entry = block(
            &[],
            [(0, Const(7)), (1, Const(3)), (2, Const(flag))],
            Jump(2, vec![]),
        );
        let branch = block(
            &[],
            [(3, Binary(Add, 0, 1))],
            Branch(2, 1, vec![0, 1], 1, vec![1, 0]),
        );
        check_pass(
            run,
            vec![
                entry.clone(),
                block(
                    &[4, 5],
                    [
                        (6, Binary(Sub, 4, 5)),
                        (7, Binary(Add, 1, 0)),
                        (8, Binary(Add, 6, 7)),
                    ],
                    Return(8),
                ),
                branch.clone(),
            ],
            vec![
                entry,
                block(
                    &[4, 5],
                    [(6, Binary(Sub, 4, 5)), (8, Binary(Add, 6, 3))],
                    Return(8),
                ),
                branch,
            ],
            if flag == 0 { 6 } else { 14 },
        );
    }
}

#[test]
fn cross_block_cse_respects_dominance_and_block_arguments() {
    for branch in [0, 1] {
        let entry = block(
            &[],
            [
                (0, Const(2)),
                (1, Const(4)),
                (2, Binary(Add, 0, 1)),
                (3, Const(branch)),
            ],
            Branch(3, 1, vec![0], 2, vec![0]),
        );
        check_pass(
            run,
            vec![
                entry.clone(),
                block(
                    &[4],
                    [(5, Binary(Add, 1, 4)), (6, Binary(Mul, 5, 1))],
                    Jump(3, vec![6]),
                ),
                block(
                    &[7],
                    [(8, Binary(Add, 7, 1)), (9, Binary(Mul, 8, 1))],
                    Jump(3, vec![9]),
                ),
                block(
                    &[10],
                    [
                        (11, Const(4)),
                        (12, Binary(Add, 11, 0)),
                        (13, Binary(Add, 10, 12)),
                    ],
                    Return(13),
                ),
            ],
            vec![
                entry,
                block(&[4], [(6, Binary(Mul, 2, 1))], Jump(3, vec![6])),
                block(&[7], [(9, Binary(Mul, 2, 1))], Jump(3, vec![9])),
                block(&[10], [(13, Binary(Add, 10, 2))], Return(13)),
            ],
            30,
        );
    }
}

#[test]
fn clean_diamond_reuses_load_but_one_dirty_arm_invalidates_it() {
    for dirty in [false, true] {
        for branch in [0, 1] {
            let entry = block(
                &[],
                [
                    (0, Stack { size: 8, align: 8 }),
                    (1, Const(10)),
                    (2, Store(0, 0, 1, I64)),
                    (3, Load(0, 0, I64)),
                    (4, Const(7)),
                    (5, Const(branch)),
                ],
                Branch(5, 1, vec![], 2, vec![]),
            );
            let yes = block(
                &[],
                dirty.then_some((6, Store(0, 0, 4, I64))),
                Jump(3, vec![]),
            );
            let no = block(&[], [], Jump(3, vec![]));
            let mut before = vec![entry, yes, no];
            let mut after = before.clone();
            before.push(block(
                &[],
                [
                    (7, Load(0, 0, I64)),
                    (8, Load(0, 0, I64)),
                    (9, Binary(Add, 7, 8)),
                ],
                Return(9),
            ));
            after.push(if dirty {
                block(
                    &[],
                    [(7, Load(0, 0, I64)), (9, Binary(Add, 7, 7))],
                    Return(9),
                )
            } else {
                block(&[], [(9, Binary(Add, 3, 3))], Return(9))
            });
            check_pass(
                run,
                before,
                after,
                if dirty && branch == 1 { 14 } else { 20 },
            );
        }
    }
}

#[test]
fn loop_backedge_invalidates_load_before_numbering_header() {
    let body = vec![
        block(
            &[],
            [
                (0, Stack { size: 8, align: 8 }),
                (1, Const(1)),
                (2, Store(0, 0, 1, I64)),
                (3, Load(0, 0, I64)),
                (4, Const(0)),
            ],
            Jump(1, vec![]),
        ),
        block(&[], [(5, Load(0, 0, I64))], Branch(5, 2, vec![], 3, vec![])),
        block(&[], [(6, Store(0, 0, 4, I64))], Jump(1, vec![])),
        block(&[], [(7, Load(0, 0, I64))], Return(7)),
    ];
    let mut expected = body.clone();
    expected[3] = block(&[], [], Return(5));
    check_pass(run, body, expected, 0);
}

#[test]
fn aliasing_store_cannot_reuse_a_stale_load_or_change_its_width() {
    let mut ops = vec![
        (0, Stack { size: 8, align: 8 }),
        (1, Const(1)),
        (2, Store(0, 0, 1, I64)),
        (3, Load(0, 0, I64)),
        (4, Const(0)),
        (5, Binary(Add, 0, 4)),
        (6, Const(257)),
        (7, Store(5, 0, 6, I64)),
        (8, Load(0, 0, I64)),
        (9, Load(0, 0, U8)),
    ];
    let mut expected = ops.clone();
    ops.extend([(10, Load(0, 0, I64)), (11, Binary(Add, 10, 9))]);
    expected.push((11, Binary(Add, 8, 9)));
    check_pass(
        run,
        vec![block(&[], ops, Return(11))],
        vec![block(&[], expected, Return(11))],
        if cfg!(target_endian = "little") {
            258
        } else {
            257
        },
    );
}

#[test]
fn direct_call_kills_load_even_with_an_identical_pointer() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Stack { size: 8, align: 8 }),
            (1, Const(1)),
            (2, Store(0, 0, 1, I64)),
            (3, Load(0, 0, I64)),
            (4, Call("update".into(), vec![0])),
            (5, Load(0, 0, I64)),
        ],
        Return(5),
    )]);
    p.functions.insert(
        "update".into(),
        function(vec![block(
            &[0],
            [(1, Const(9)), (2, Store(0, 0, 1, I64))],
            Return(1),
        )]),
    );
    let before = p.clone();
    assert_eq!(testing::run(&p), 9);
    run(p.functions.get_mut("main").unwrap());
    assert_eq!(p, before);
    assert_eq!(testing::run(&p), 9);
}

#[test]
fn nan_add_order_and_distinct_stack_objects_must_survive() {
    let items = vec![
        (0, Stack { size: 8, align: 8 }),
        (1, Stack { size: 8, align: 8 }),
        (2, Binary(Ne, 0, 1)),
        (3, Const(f64::NAN.to_bits() as i64)),
        (4, Const(f64::NAN.to_bits() as i64 + 1)),
        (5, Binary(FAdd, 3, 4)),
        (6, Binary(FAdd, 4, 3)),
    ];
    let before = vec![block(&[], items, Return(2))];
    check_pass(run, before.clone(), before, 1);
}
