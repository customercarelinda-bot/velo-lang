use super::*;
use crate::testing::{block, check_pass, function, main, run};
use Bin::*;
use Op::*;
use Term::*;
use velo_ast::InlinePolicy;

#[test]
fn simplify_snapshot_and_checked_result() {
    check_pass(
        |f| {
            fold::simplify(f);
        },
        vec![block(
            &[],
            [
                (0, Const(18)),
                (1, Const(2)),
                (2, Binary(Div, 0, 1)),
                (3, Binary(Mul, 2, 1)),
            ],
            Return(3),
        )],
        vec![block(
            &[],
            [(0, Const(18)), (1, Const(2)), (2, Const(9)), (3, Const(18))],
            Return(3),
        )],
        18,
    );
}

#[test]
fn unreachable_renumbering_snapshot() {
    check_pass(
        cfg::prune,
        vec![
            block(&[], [(0, Const(6))], Jump(2, vec![0])),
            block(&[], [(1, Const(-1))], Return(1)),
            block(&[2], [], Return(2)),
        ],
        vec![
            block(&[], [(0, Const(6))], Jump(1, vec![0])),
            block(&[2], [], Return(2)),
        ],
        6,
    );
}

#[test]
fn dce_drops_dead_phi_and_argument_together() {
    check_pass(
        cfg::dce,
        vec![
            block(&[], [(0, Const(6)), (1, Const(8))], Jump(1, vec![0, 1])),
            block(&[2, 3], [(4, Binary(Lt, 2, 3))], Return(2)),
        ],
        vec![
            block(&[], [(0, Const(6))], Jump(1, vec![0])),
            block(&[2], [], Return(2)),
        ],
        6,
    );
}

#[test]
fn bottom_up_costing_inlines_a_chain_in_one_pass_and_preserves_traps() {
    let mut p = main(vec![block(
        &[],
        [(0, Const(5)), (1, Call("wrapper".into(), vec![0]))],
        Return(1),
    )]);
    p.functions.insert(
        "wrapper".into(),
        function(vec![block(
            &[0],
            [
                (1, Call("Value.__add__".into(), vec![0, 0])),
                (2, Call("Value.__add__".into(), vec![1, 0])),
            ],
            Return(2),
        )]),
    );
    p.functions.insert(
        "Value.__add__".into(),
        function(vec![block(&[0, 1], [(2, Binary(Add, 0, 1))], Return(2))]),
    );
    assert_eq!(run(&p), 15);
    Pass::Inline(OptLevel::O2).run(&mut p).unwrap();
    assert_eq!(
        p.functions["main"].blocks,
        [block(
            &[],
            [
                (0, Const(5)),
                (2, Binary(Add, 0, 0)),
                (3, Binary(Add, 2, 0))
            ],
            Return(3)
        )]
    );
    assert_eq!(run(&p), 15);
}

#[test]
fn always_expands_multiple_returns_and_preserves_cold_layout() {
    let mut choose = function(vec![
        block(&[0], [], Branch(0, 1, vec![], 2, vec![])),
        block(&[], [(1, Const(7))], Return(1)),
        block(&[], [(2, Const(9))], Return(2)),
    ]);
    choose.hints.inline = InlinePolicy::Always;
    choose.blocks[2].cold = true;
    let mut p = main(vec![block(
        &[],
        [(0, Const(0)), (1, Call("choose".into(), vec![0]))],
        Return(1),
    )]);
    p.functions.insert("choose".into(), choose);
    assert_eq!(run(&p), 9);
    Pass::Inline(OptLevel::O2).run(&mut p).unwrap();
    let mut cold = block(&[], [(4, Const(9))], Jump(4, vec![4]));
    cold.cold = true;
    assert_eq!(
        p.functions["main"].blocks,
        [
            block(&[], [(0, Const(0))], Jump(1, vec![0])),
            block(&[2], [], Branch(2, 2, vec![], 3, vec![])),
            block(&[], [(3, Const(7))], Jump(4, vec![3])),
            cold,
            block(&[1], [], Return(1)),
        ]
    );
    assert_eq!(run(&p), 9);
}

#[test]
fn recursive_component_and_never_are_not_expanded() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Call("a".into(), vec![])),
            (1, Call("no".into(), vec![])),
        ],
        Return(1),
    )]);
    for (name, target) in [("a", "b"), ("b", "a")] {
        let mut f = function(vec![block(
            &[],
            [(0, Call(target.into(), vec![]))],
            Return(0),
        )]);
        f.hints.inline = InlinePolicy::Always;
        p.functions.insert(name.into(), f);
    }
    let mut f = function(vec![block(&[], [(0, Const(9))], Return(0))]);
    f.hints.inline = InlinePolicy::Never;
    p.functions.insert("no".into(), f);
    let original = p.clone();
    Pass::Inline(OptLevel::O3).run(&mut p).unwrap();
    assert_eq!(original, p);
}

#[test]
fn forced_inline_budget_caps_growth_and_keeps_remaining_calls_correct() {
    let mut add = function(vec![block(
        &[0],
        (1..=32).map(|i| (i, Binary(Or, i - 1, 0))),
        Return(32),
    )]);
    add.hints.inline = InlinePolicy::Always;
    let mut p = main(vec![block(
        &[],
        std::iter::once((0, Const(4)))
            .chain((1..=60).map(|i| (i, Call("many".into(), vec![i - 1])))),
        Return(60),
    )]);
    p.functions.insert("many".into(), add);
    assert_eq!(run(&p), 4);
    Pass::Inline(OptLevel::O2).run(&mut p).unwrap();
    let body = &p.functions["main"].blocks[0].insts;
    assert_eq!(body.iter().filter(|i| matches!(i.op, Call(..))).count(), 12);
    assert_eq!(run(&p), 4);
}

#[test]
fn levels_progress_from_identity_to_full_loop_pipeline() {
    let o = Options::default();
    assert!(pipeline(OptLevel::O0, o).is_empty());
    let one = pipeline(OptLevel::O1, o);
    assert!(one.contains(&Pass::Sccp) && !one.contains(&Pass::Gvn));
    let two = pipeline(OptLevel::O2, o);
    for pass in [
        Pass::Bounds { unchecked: false },
        Pass::Inline(OptLevel::O2),
        Pass::Arc,
        Pass::Escape,
        Pass::Sroa,
        Pass::Gvn,
        Pass::Licm,
        Pass::StrengthReduce,
    ] {
        assert!(two.contains(&pass));
    }
    assert!(pipeline(OptLevel::O3, o).len() > two.len());
}

#[test]
fn real_source_scalarizes_and_removes_only_proven_guards() {
    let ast = velo_parser::parse(include_str!("../../../examples/stage14/optimizer.vl")).unwrap();
    let source = velo_ir::lower_program(&velo_sema::analyze(&ast)).unwrap();
    let counts = |p: &Program, name: &str| {
        let mut result = [0; 5];
        for i in p.functions[name].blocks.iter().flat_map(|b| &b.insts) {
            match &i.op {
                Runtime(n, ..) if n == "velo_record_new" => result[0] += 1,
                Runtime(n, ..) if n == "velo_panic" => result[1] += 1,
                Call(n, _) if n == "scale" => result[2] += 1,
                Binary(Mul, ..) => result[3] += 1,
                Retain(_) | Release(_) => result[4] += 1,
                _ => {}
            }
        }
        result
    };
    assert_eq!(counts(&source, "checksum[4]"), [1, 2, 1, 1, 13]);
    for level in [OptLevel::O0, OptLevel::O1, OptLevel::O2, OptLevel::O3] {
        for unchecked_bounds in [false, true] {
            let mut p = source.clone();
            optimize_with_options(
                &mut p,
                level,
                Options {
                    unchecked_bounds,
                    verify_each: true,
                    ..Options::default()
                },
            )
            .unwrap();
            if !unchecked_bounds && level == OptLevel::O0 {
                assert_eq!(p, source);
            }
            assert_eq!(counts(&p, "lookup")[1], usize::from(!unchecked_bounds));
            if matches!(level, OptLevel::O2 | OptLevel::O3) {
                // The four-element loop is fully unrolled after strength reduction.
                assert_eq!(counts(&p, "checksum[4]"), [0, 0, 0, 4, 0]);
            }
        }
    }
}
