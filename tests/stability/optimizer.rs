//! Velo represents phi nodes as block parameters, with one argument list per edge.
use fastrand::Rng;
use velo_ir::{
    BasicBlock, Bin, Function, Inst, IrCache, IrStage, Op, Program, Ret, Term, Value, Width,
};
use velo_opt::{OptLevel, Options, Pass, optimize_incremental, optimize_with_options, verify};

fn block(params: &[Value], ops: impl IntoIterator<Item = (Value, Op)>, term: Term) -> BasicBlock {
    BasicBlock {
        params: params.to_vec(),
        insts: ops.into_iter().map(|(id, op)| Inst { id, op }).collect(),
        term,
        cold: false,
    }
}

fn program(blocks: Vec<BasicBlock>, next_value: Value) -> Program {
    let main = Function {
        blocks,
        next_value,
        ..Default::default()
    };
    Program {
        functions: [("main".into(), main)].into(),
    }
}

fn identity() -> Function {
    Function {
        blocks: vec![block(&[0], [], Term::Return(0))],
        next_value: 1,
        ..Default::default()
    }
}

// Two paths write to a stack slot. SROA must insert a phi at the join.
// A loop then carries two live values, with parallel edges to the exit.
fn graph(rng: &mut Rng) -> Program {
    use Op::*;
    use Term::*;
    let mut p = program(
        vec![
            block(
                &[],
                [
                    (0, Runtime("velo_timer_now_ns".into(), vec![], Ret::I64)),
                    (1, Stack { size: 8, align: 8 }),
                    (2, Const(0)),
                    (3, Const(1)),
                    (4, Const(rng.i64(0..=64))),
                ],
                Branch(0, 1, vec![], 2, vec![]),
            ),
            block(
                &[],
                [(5, Const(rng.i64(..))), (6, Store(1, 0, 5, Width::I64))],
                Jump(3, vec![]),
            ),
            block(
                &[],
                [(7, Const(rng.i64(..))), (8, Store(1, 0, 7, Width::I64))],
                Jump(3, vec![]),
            ),
            block(&[], [(9, Load(1, 0, Width::I64))], Jump(4, vec![2, 9])),
            block(
                &[10, 11],
                [(12, Binary(Bin::Lt, 10, 4))],
                Branch(12, 5, vec![], 6, vec![]),
            ),
            block(
                &[],
                [
                    (13, Binary(Bin::Add, 10, 3)),
                    (
                        14,
                        Binary(if rng.bool() { Bin::Or } else { Bin::And }, 11, 10),
                    ),
                ],
                Jump(4, vec![13, 14]),
            ),
            block(&[], [], Branch(0, 7, vec![11], 7, vec![10])),
            block(&[15], [(16, Call("id".into(), vec![15]))], Return(16)),
        ],
        17,
    );
    p.functions.insert("id".into(), identity());
    p
}

#[test]
fn every_pass_preserves_phi_arguments_and_dominance() {
    let mut rng = Rng::with_seed(0x4300_055a);
    for case in 0..32 {
        let source = graph(&mut rng);
        verify(&source).unwrap();
        let mut promoted = source.clone();
        Pass::Sroa.run(&mut promoted).unwrap();
        assert_eq!(promoted.functions["main"].blocks[3].params.len(), 1);
        for level in [OptLevel::O1, OptLevel::O2, OptLevel::O3] {
            let options = Options {
                verify_each: true, // includes release-mode tests
                lto: case & 1 != 0,
                unchecked_bounds: case & 2 != 0,
                native_regions: true,
                ..Default::default()
            };
            optimize_with_options(&mut source.clone(), level, options)
                .unwrap_or_else(|e| panic!("case {case}, {level:?}: {e}"));
        }
    }
}

#[test]
fn malformed_phi_inputs_are_rejected_before_transformation() {
    let mut rng = Rng::with_seed(0x4300_055b);
    for case in 0..32 {
        let mut p = graph(&mut rng);
        let blocks = &mut p.functions.get_mut("main").unwrap().blocks;
        let Term::Branch(_, _, _, _, right) = &mut blocks[6].term else {
            unreachable!()
        };
        let why = match case % 4 {
            0 => {
                right.clear();
                "block arguments"
            }
            1 => {
                right[0] = rng.u32(17..);
                "undefined"
            }
            2 => {
                right[0] = if rng.bool() { 5 } else { 7 };
                "does not dominate"
            }
            _ => {
                right[0] = 15;
                "does not dominate"
            }
        };
        let before = p.clone();
        let err = velo_opt::optimize(&mut p, OptLevel::O3).unwrap_err();
        assert!(
            err.contains("main") && err.contains(why),
            "case {case}: {err}"
        );
        assert_eq!(p, before);
    }
}

#[test]
fn standalone_simplify_handles_unreachable_users_of_removed_values() {
    let mut p = program(
        vec![
            block(
                &[],
                [
                    (0, Op::Runtime("velo_timer_now_ns".into(), vec![], Ret::I64)),
                    (1, Op::Const(0)),
                    (2, Op::Binary(Bin::Add, 0, 1)),
                ],
                Term::Return(2),
            ),
            block(&[], [], Term::Jump(2, vec![2])),
            block(&[3], [], Term::Return(3)),
        ],
        4,
    );
    Pass::Simplify.run(&mut p).unwrap();
    assert_eq!(p.functions["main"].blocks[0].term, Term::Return(0));
}

#[test]
fn standalone_inline_prunes_unreachable_alias_cycles() {
    let mut p = program(
        vec![
            block(&[], [(0, Op::Const(8))], Term::Return(0)),
            block(
                &[],
                [(1, Op::Call("id".into(), vec![2]))],
                Term::Jump(2, vec![]),
            ),
            block(
                &[],
                [(2, Op::Call("id".into(), vec![1]))],
                Term::Jump(1, vec![]),
            ),
        ],
        3,
    );
    p.functions.insert("id".into(), identity());
    Pass::Inline(OptLevel::O3).run(&mut p).unwrap();
    assert_eq!(p.functions["main"].blocks.len(), 1);
    assert_eq!(p.functions["main"].blocks[0].term, Term::Return(0));
}

#[test]
fn bad_inline_cache_entry_reports_an_error_before_costing() {
    struct EmptyBody;
    impl IrCache for EmptyBody {
        fn load(&mut self, stage: IrStage, name: &str, _: [u8; 32]) -> Option<Program> {
            (stage == IrStage::Inline).then(|| Program {
                functions: [(name.to_owned(), Function::default())].into(),
            })
        }
        fn store(&mut self, _: IrStage, _: &str, _: [u8; 32], _: &Program) {}
    }
    let mut p = graph(&mut Rng::with_seed(0x4300_055c));
    let error = optimize_incremental(
        &mut p,
        OptLevel::O3,
        Options {
            verify_each: true,
            ..Default::default()
        },
        None,
        &mut EmptyBody,
    )
    .unwrap_err();
    assert!(error.contains("main") && error.contains("entry"), "{error}");
}
