use super::*;
use Bin::*;
use Op::*;
use Term::*;

use crate::testing::{block, function, main};
fn optimized(mut p: Program) -> Function {
    verify(&p).unwrap();
    optimize(&mut p, OptLevel::O2).unwrap();
    verify(&p).unwrap();
    p.functions.remove("main").unwrap()
}
fn rejects(p: &Program, expected: &str) {
    let msg = verify(p).unwrap_err();
    assert!(msg.contains(expected), "{msg}");
}

#[test]
fn o0_does_not_touch_unoptimized_blocks() {
    let mut p = main(vec![
        block(
            &[],
            [(1, Const(12)), (2, Const(24)), (3, Binary(Add, 1, 2))],
            Return(3),
        ),
        block(&[], [], Unreachable),
    ]);
    optimize(&mut p, OptLevel::O0).unwrap();
    let f = &p.functions["main"];
    assert_eq!(f.blocks.len(), 2);
    assert_eq!(f.blocks[0].insts.len(), 3);
    assert!(matches!(f.blocks[0].insts[2].op, Binary(Add, 1, 2)));
}

#[test]
fn constant_folding_removes_dead_operands() {
    let f = optimized(main(vec![block(
        &[],
        [
            (1, Const(6)),
            (2, Const(7)),
            (3, Binary(Mul, 1, 2)),
            (4, Const(99)),
        ],
        Return(3),
    )]));
    assert!(matches!(
        f.blocks[0].insts.as_slice(),
        [Inst {
            id: 3,
            op: Const(42)
        }]
    ));
}

#[test]
fn chained_algebraic_identities_preserve_evaluation() {
    let f = optimized(main(vec![block(
        &[],
        [
            (0, Runtime("velo_timer_now_ns".into(), vec![], Ret::I64)),
            (1, Const(0)),
            (2, Const(1)),
            (3, Binary(UAdd, 1, 0)),
            (4, Binary(Mul, 3, 2)),
            (5, Binary(Div, 4, 2)),
            (6, Binary(Sub, 5, 5)),
        ],
        Return(6),
    )]));
    assert!(matches!(
        f.blocks[0].insts.as_slice(),
        [
            Inst {
                op: Runtime(..),
                ..
            },
            Inst { op: Const(0), .. }
        ]
    ));
}

#[test]
fn unused_traps_cannot_be_discarded_even_after_multiplication_by_zero() {
    let f = optimized(main(vec![block(
        &[],
        [
            (1, Const(i64::MAX)),
            (2, Const(1)),
            (3, Const(0)),
            (4, Binary(Add, 1, 2)),
            (5, Binary(Div, 1, 3)),
            (6, Binary(Mul, 5, 3)),
        ],
        Return(6),
    )]));
    let ops = &f.blocks[0].insts;
    assert!(ops.iter().any(|i| matches!(i.op, Binary(Add, ..))));
    assert!(ops.iter().any(|i| matches!(i.op, Binary(Div, ..))));
    // GVN 复用已有的 0，检查返回的值及两个仍然存在的陷阱。
    assert_eq!(f.blocks[0].term, Return(3));
    assert!(ops.iter().any(|i| i.id == 3 && i.op == Const(0)));
    assert!(!ops.iter().any(|i| matches!(i.op, Binary(Mul, ..))));
}

#[test]
fn unreachable_branch_and_switch_targets_are_renumbered() {
    let f = optimized(main(vec![
        block(&[], [(0, Const(1))], Branch(0, 2, vec![], 1, vec![])),
        block(
            &[],
            [(1, Runtime("velo_panic".into(), vec![0, 0], Ret::Void))],
            Unreachable,
        ),
        block(
            &[],
            [(2, Runtime("velo_timer_now_ns".into(), vec![], Ret::I64))],
            Switch {
                index: 2,
                targets: vec![3, 4],
                default: 5,
            },
        ),
        block(&[], [], Return(0)),
        block(&[], [], Return(2)),
        block(&[], [], Unreachable),
    ]));
    assert_eq!(f.blocks.len(), 5);
    assert!(matches!(f.blocks[0].term, Jump(1, _)));
    assert!(matches!(&f.blocks[1].term,Switch{targets,default:4,..} if targets==&[2,3]));
}

#[test]
fn switch_default_is_used_for_negative_and_large_indices() {
    for (v, id) in [(0, 1), (1, 2), (-1, 3), (1i64 << 32, 3)] {
        let f = optimized(main(vec![
            block(
                &[],
                [(0, Const(v))],
                Switch {
                    index: 0,
                    targets: vec![1, 2],
                    default: 3,
                },
            ),
            block(&[], [(1, Const(3))], Return(1)),
            block(&[], [(2, Const(5))], Return(2)),
            block(&[], [(3, Const(7))], Return(3)),
        ]));
        assert_eq!(f.blocks.len(), 2);
        assert!(matches!(f.blocks[1].term,Return(r) if r==id));
    }
}

#[test]
fn branch_arguments_are_selected_before_folding_the_join() {
    let f = optimized(main(vec![
        block(
            &[],
            [(0, Const(0)), (1, Const(1)), (2, Const(20))],
            Branch(0, 1, vec![1], 1, vec![2]),
        ),
        block(&[3], [(4, Binary(Add, 3, 1))], Return(4)),
    ]));
    assert!(matches!(&f.blocks[0].term,Jump(1,args) if args.is_empty()));
    assert!(f.blocks[1].params.is_empty());
    assert!(matches!(f.blocks[1].insts[0].op, Const(21)));
}

#[test]
fn loop_dead_parameter_cycle_is_deleted_but_live_phi_survives() {
    let f = optimized(main(vec![
        // 实际需要循环的初值。初值为 0 时，SCCP 可以证明回边永不执行。
        block(&[], [(1, Const(-3)), (2, Const(1))], Jump(1, vec![1, 2])),
        block(
            &[3, 4],
            [(5, Binary(Add, 3, 2)), (6, Binary(Lt, 5, 2))],
            Branch(6, 1, vec![5, 4], 2, vec![5]),
        ),
        block(&[7], [], Return(7)),
    ]));
    assert_eq!(f.blocks[1].params, [3]);
    assert!(matches!(&f.blocks[0].term,Jump(1,args) if args==&[1]));
    assert_eq!(f.blocks[1].term, Branch(6, 1, vec![5], 2, vec![]));
    assert_eq!(f.blocks[2], block(&[], [], Return(5)));
}

#[test]
fn inline_fresh_ids_preserve_arguments_and_do_not_clobber_caller_values() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Const(1)),
            (1, Const(3)),
            (2, Call("sum".into(), vec![1, 0])),
            (3, Call("sum".into(), vec![1, 2])),
            (4, Call("identity".into(), vec![3])),
        ],
        Return(4),
    )]);
    p.functions.insert(
        "sum".into(),
        function(vec![block(&[0, 1], [(2, Binary(Add, 0, 1))], Return(2))]),
    );
    p.functions.insert(
        "identity".into(),
        function(vec![block(&[5], [], Return(5))]),
    );
    let f = optimized(p);
    assert!(matches!(
        f.blocks[0].insts.as_slice(),
        [Inst { op: Const(7), .. }]
    ));
}

#[test]
fn o3_can_inline_a_larger_leaf_than_o2() {
    let mut p = main(vec![block(
        &[],
        [(0, Const(3)), (1, Call("double".into(), vec![0]))],
        Return(1),
    )]);
    p.functions.insert(
        "double".into(),
        function(vec![block(
            &[0],
            (1..=13).map(|i| (i, Binary(Add, i - 1, i - 1))),
            Return(13),
        )]),
    );
    assert!(matches!(
        optimized(p.clone()).blocks[0].insts[1].op,
        Call(..)
    ));
    optimize(&mut p, OptLevel::O3).unwrap();
    verify(&p).unwrap();
    assert!(matches!(
        p.functions["main"].blocks[0].insts[0].op,
        Const(24576)
    ));
}

#[test]
fn recursive_functions_and_runtime_effects_are_not_inlined() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Call("effect".into(), vec![])),
            (1, Call("recursive".into(), vec![])),
        ],
        Return(1),
    )]);
    p.functions.insert(
        "recursive".into(),
        function(vec![block(
            &[],
            [(0, Call("recursive".into(), vec![]))],
            Return(0),
        )]),
    );
    p.functions.insert(
        "effect".into(),
        function(vec![block(
            &[],
            [(0, Runtime("velo_timer_now_ns".into(), vec![], Ret::I64))],
            Return(0),
        )]),
    );
    let f = optimized(p);
    assert!(matches!(
        f.blocks[0].insts.as_slice(),
        [Inst { op: Call(..), .. }, Inst { op: Call(..), .. }]
    ));
}

#[test]
fn known_function_pointer_is_devirtualized_before_inlining() {
    let mut p = main(vec![block(
        &[],
        [
            (0, FuncAddr("id".into())),
            (1, Const(11)),
            (2, Indirect(0, vec![1])),
        ],
        Return(2),
    )]);
    p.functions
        .insert("id".into(), function(vec![block(&[0], [], Return(0))]));
    let f = optimized(p);
    assert!(matches!(f.blocks[0].term, Return(1)));
    assert_eq!(f.blocks[0].insts.len(), 1);
}

#[test]
fn redundant_arc_pairs_preserve_used_status_values() {
    let f = optimized(main(vec![block(
        &[],
        [
            (0, Const(0)),
            (1, Retain(0)),
            (2, Retain(0)),
            (3, Release(0)),
            (4, Release(0)),
        ],
        Return(4),
    )]));
    assert!(matches!(
        f.blocks[0].insts.as_slice(),
        [Inst {
            id: 4,
            op: Const(0)
        }]
    ));
}

#[test]
fn arc_optimization_stops_at_observable_operations() {
    for barrier in [
        Runtime("velo_arc_strong_count".into(), vec![1], Ret::I64),
        Store(0, 0, 1, Width::I64),
        Binary(Div, 1, 1),
    ] {
        let f = optimized(main(vec![block(
            &[],
            [
                (0, Stack { size: 8, align: 8 }),
                (1, Const(0)),
                (2, Retain(1)),
                (3, barrier),
                (4, Release(1)),
            ],
            Return(1),
        )]));
        let ops = &f.blocks[0].insts;
        assert!(ops.iter().any(|i| matches!(i.op, Retain(1))));
        assert!(ops.iter().any(|i| matches!(i.op, Release(1))));
    }
}

#[test]
fn verification_rejects_broken_edges_and_arity() {
    rejects(&Program::default(), "main");
    rejects(
        &main(vec![block(&[], [], Jump(0, vec![]))]),
        "function entry",
    );
    rejects(
        &main(vec![block(&[], [], Jump(1, vec![]))]),
        "unknown target",
    );
    rejects(
        &main(vec![
            block(&[], [], Jump(1, vec![])),
            block(&[0], [], Return(0)),
        ]),
        "block arguments",
    );
    rejects(
        &main(vec![
            block(
                &[],
                [(1, Const(0))],
                Switch {
                    index: 1,
                    targets: vec![1],
                    default: 2,
                },
            ),
            block(&[0], [], Return(0)),
            block(&[], [], Unreachable),
        ]),
        "block arguments",
    );
}

#[test]
fn verification_rejects_undefined_redefined_and_forward_referenced_values() {
    rejects(
        &main(vec![block(&[], [(0, Const(3)), (0, Const(2))], Return(0))]),
        "duplicate",
    );
    rejects(
        &main(vec![block(
            &[],
            [(0, Binary(Add, 1, 1)), (1, Const(1))],
            Return(0),
        )]),
        "before definition",
    );
    rejects(
        &main(vec![
            block(&[], [], Jump(1, vec![2])),
            block(&[0], [], Return(0)),
        ]),
        "undefined",
    );
    rejects(
        &main(vec![block(
            &[],
            [(0, Store(7, 0, 2, Width::I64))],
            Return(0),
        )]),
        "undefined",
    );
}

#[test]
fn verification_rejects_dataflow_that_bypasses_a_definition() {
    rejects(
        &main(vec![
            block(&[], [(0, Const(0))], Branch(0, 1, vec![], 2, vec![])),
            block(&[], [(1, Const(1))], Jump(3, vec![])),
            block(&[], [], Jump(3, vec![])),
            block(&[], [], Return(1)),
        ]),
        "does not dominate",
    );
    rejects(
        &main(vec![
            block(&[], [], Jump(2, vec![])),
            block(&[], [(0, Const(1))], Unreachable),
            block(&[], [], Return(0)),
        ]),
        "does not dominate",
    );
}

#[test]
fn static_and_known_indirect_calls_have_checked_arities() {
    for op in [Call("f".into(), vec![]), Indirect(0, vec![])] {
        let mut p = main(vec![block(
            &[],
            [(0, FuncAddr("f".into())), (1, op)],
            Return(1),
        )]);
        p.functions
            .insert("f".into(), function(vec![block(&[0], [], Return(0))]));
        rejects(&p, "expects 1");
    }
    rejects(
        &main(vec![block(
            &[],
            [(0, Call("unknown".into(), vec![]))],
            Return(0),
        )]),
        "unknown function",
    );
}

#[test]
fn indirect_targets_from_a_join_must_all_be_callable_with_the_signature() {
    for (other, msg) in [
        (FuncAddr("needs_arg".into()), "expects 1"),
        (Const(0), "not a function pointer"),
    ] {
        let mut p = main(vec![
            block(
                &[],
                [(0, Const(1)), (1, FuncAddr("main".into())), (2, other)],
                Branch(0, 1, vec![1], 1, vec![2]),
            ),
            block(&[3], [(4, Indirect(3, vec![]))], Return(4)),
        ]);
        p.functions.insert(
            "needs_arg".into(),
            function(vec![block(&[0], [], Return(0))]),
        );
        rejects(&p, msg);
    }
}

#[test]
fn invalid_indirect_signature_revealed_by_inlining_is_reported_without_panicking() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Call("factory".into(), vec![])),
            (1, Indirect(0, vec![])),
        ],
        Return(1),
    )]);
    p.functions.insert(
        "factory".into(),
        function(vec![block(
            &[],
            [(0, FuncAddr("needs_arg".into()))],
            Return(0),
        )]),
    );
    p.functions.insert(
        "needs_arg".into(),
        function(vec![block(&[0], [], Return(0))]),
    );
    verify(&p).unwrap();
    let error = optimize(&mut p, OptLevel::O3).unwrap_err();
    assert!(
        error.contains("Inline") && error.contains("expects 1"),
        "{error}"
    );
    rejects(&p, "expects 1");
}

#[test]
fn inconsistent_runtime_call_signatures_are_rejected() {
    rejects(
        &main(vec![block(
            &[],
            [
                (0, Runtime("velo_write".into(), vec![], Ret::Void)),
                (1, Runtime("velo_write".into(), vec![0], Ret::I64)),
            ],
            Return(1),
        )]),
        "inconsistent ABI",
    );
}

#[test]
fn stack_size_and_alignment_are_checked() {
    for (size, align) in [(0, 8), (8, 0), (8, 3), (8, 8192), (u32::MAX, 1)] {
        rejects(
            &main(vec![block(&[], [(0, Stack { size, align })], Return(0))]),
            "stack",
        );
    }
}

#[test]
fn verifier_handles_deep_cfg_without_recursing() {
    let mut blocks = vec![block(&[], [(0, Const(42))], Jump(1, vec![]))];
    for b in 1..4096 {
        blocks.push(block(&[], [], Jump(b + 1, vec![])));
    }
    blocks.push(block(&[], [], Return(0)));
    let f = optimized(main(blocks));
    assert_eq!(f.blocks.len(), 4097);
    assert!(matches!(f.blocks[4096].term, Return(0)));
}
