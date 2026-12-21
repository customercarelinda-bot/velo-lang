//! Snapshot literals specify the complete input and output, including SSA IDs and edge arguments.
use super::run;
use crate::testing::{block, check_pass, main};
use velo_ir::{Bin::*, Op::*, Term::*};

#[test]
fn parallel_edges_to_same_block_pick_only_the_executable_phi_input() {
    let entry = [(0, Const(7)), (1, Const(3)), (2, Const(0))];
    check_pass(
        run,
        vec![
            block(&[], entry.clone(), Branch(2, 1, vec![1], 1, vec![0])),
            block(
                &[3],
                [
                    (4, Binary(Mul, 3, 1)),
                    (5, Const(21)),
                    (6, Binary(Eq, 4, 5)),
                ],
                Branch(6, 2, vec![], 3, vec![]),
            ),
            block(&[], [], Return(4)),
            block(&[], [(7, Binary(Div, 0, 2))], Return(7)),
        ],
        vec![
            block(&[], entry, Jump(1, vec![])),
            block(
                &[],
                [(3, Const(7)), (4, Const(21)), (5, Const(21)), (6, Const(1))],
                Jump(2, vec![]),
            ),
            block(&[], [], Return(4)),
        ],
        21,
    );
}

#[test]
fn late_backedge_widens_only_the_changing_phi() {
    let entry = [(0, Const(0)), (1, Const(1)), (2, Const(6)), (3, Const(7))];
    let exit = block(&[], [(8, Binary(Mul, 4, 5))], Return(8));
    let test = Branch(6, 2, vec![], 3, vec![]);
    check_pass(
        run,
        vec![
            block(&[], entry.clone(), Jump(1, vec![0, 3])),
            block(&[4, 5], [(6, Binary(Lt, 4, 2))], test.clone()),
            block(&[], [(7, Binary(Add, 4, 1))], Jump(1, vec![7, 5])),
            exit.clone(),
        ],
        vec![
            block(&[], entry, Jump(1, vec![0])),
            block(&[4], [(5, Const(7)), (6, Binary(Lt, 4, 2))], test),
            block(&[], [(7, Binary(Add, 4, 1))], Jump(1, vec![7])),
            exit,
        ],
        42,
    );
}

#[test]
fn dead_backedge_does_not_pollute_loop_result() {
    let entry = [(0, Const(0)), (1, Const(1))];
    check_pass(
        run,
        vec![
            block(&[], entry.clone(), Jump(1, vec![0])),
            block(
                &[2],
                [(3, Binary(Add, 2, 1)), (4, Binary(Lt, 3, 1))],
                Branch(4, 1, vec![3], 2, vec![3]),
            ),
            block(&[5], [], Return(5)),
        ],
        vec![
            block(&[], entry, Jump(1, vec![])),
            block(
                &[],
                [(2, Const(0)), (3, Const(1)), (4, Const(0))],
                Jump(2, vec![]),
            ),
            block(&[], [(5, Const(1))], Return(5)),
        ],
        1,
    );
}

#[test]
fn switch_uses_the_full_unsigned_64_bit_index() {
    for (index, expected) in [(-1, 99), (1i64 << 32, 99), (1, 22)] {
        let chosen = if expected == 99 { 3 } else { 2 };
        check_pass(
            run,
            vec![
                block(
                    &[],
                    [(0, Const(index))],
                    Switch {
                        index: 0,
                        targets: vec![1, 2],
                        default: 3,
                    },
                ),
                block(&[], [(1, Const(11))], Return(1)),
                block(&[], [(2, Const(22))], Return(2)),
                block(&[], [(3, Const(99))], Return(3)),
            ],
            vec![
                block(&[], [(0, Const(index))], Jump(1, vec![])),
                block(&[], [(chosen, Const(expected))], Return(chosen)),
            ],
            expected,
        );
    }
}

#[test]
fn signed_zero_folds_but_nan_arithmetic_stays_target_defined() {
    let minus_zero = (-0.0_f64).to_bits() as i64;
    let operands = [
        (0, Const(minus_zero)),
        (1, Const(4.0_f64.to_bits() as i64)),
        (2, Const(f64::NAN.to_bits() as i64)),
    ];
    let mut before = operands.to_vec();
    before.extend([
        (3, Binary(FMul, 0, 1)),
        (4, Binary(FAdd, 1, 2)),
        (5, Binary(FEq, 2, 2)),
    ]);
    let mut after = operands.to_vec();
    after.extend([
        (3, Const(minus_zero)),
        (4, Binary(FAdd, 1, 2)),
        (5, Const(0)),
    ]);
    check_pass(
        run,
        vec![block(&[], before, Return(3))],
        vec![block(&[], after, Return(3))],
        minus_zero,
    );
}

#[test]
fn trapping_definitions_remain_at_their_original_sites() {
    let p = main(vec![block(
        &[],
        [
            (0, Const(i64::MAX)),
            (1, Const(1)),
            (2, Const(0)),
            (3, Const(-1)),
            (4, Const(i64::MIN)),
            (5, Binary(Add, 0, 1)),
            (6, Binary(Div, 1, 2)),
            (7, Binary(Rem, 4, 3)),
            (8, Binary(UAdd, 3, 1)),
        ],
        Return(2),
    )]);
    crate::verify(&p).unwrap();
    let mut after = p.clone();
    run(after.functions.get_mut("main").unwrap());
    crate::verify(&after).unwrap();
    assert_eq!(p, after);
}
