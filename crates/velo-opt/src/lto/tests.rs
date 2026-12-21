use super::*;
use crate::testing::{block, function, main, run};
use Op::*;
use Term::*;
use Width::*;

fn apply(p: &mut Program, pass: fn(&mut Program)) {
    crate::verify(p).unwrap();
    pass(p);
    crate::verify(p).unwrap();
}

#[test]
fn cross_module_constant_snapshot_keeps_effects() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Const(7)),
            (1, Call("math.double".into(), vec![0])),
            (2, Stack { size: 8, align: 8 }),
            (3, Call("store.record".into(), vec![2, 1])),
            (4, Load(2, 0, I64)),
            (5, Binary(Bin::Add, 4, 3)),
        ],
        Return(5),
    )]);
    p.functions.insert(
        "math.double".into(),
        function(vec![block(&[0], [(1, Binary(Bin::Add, 0, 0))], Return(1))]),
    );
    p.functions.insert(
        "store.record".into(),
        function(vec![block(
            &[0, 1],
            [
                (2, Store(0, 0, 1, I64)),
                (3, Const(1)),
                (4, Binary(Bin::Add, 1, 3)),
            ],
            Return(4),
        )]),
    );
    assert_eq!(run(&p), 29);
    apply(&mut p, propagate);
    assert_eq!(
        p.functions["math.double"].blocks,
        [block(&[], [(1, Const(14))], Return(1))]
    );
    assert_eq!(
        p.functions["store.record"].blocks,
        [block(
            &[0],
            [(1, Const(14)), (2, Store(0, 0, 1, I64)), (4, Const(15))],
            Return(4)
        )]
    );
    assert_eq!(
        p.functions["main"].blocks,
        [block(
            &[],
            [
                (2, Stack { size: 8, align: 8 }),
                (7, Call("store.record".into(), vec![2])),
                (3, Const(15)),
                (4, Load(2, 0, I64)),
                (5, Binary(Bin::Add, 4, 3))
            ],
            Return(5)
        )]
    );
    assert_eq!(run(&p), 29);
}

#[test]
fn fields_snapshot_combines_caller_and_callee_layout() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Stack { size: 24, align: 8 }),
            (1, Const(777)),
            (2, Const(42)),
            (3, Store(0, 0, 1, I64)),
            (4, Store(0, 8, 1, I64)),
            (5, Store(0, 16, 2, I64)),
            (6, Call("other.read".into(), vec![0])),
        ],
        Return(6),
    )]);
    p.functions.insert(
        "other.read".into(),
        function(vec![block(&[0], [(1, Load(0, 16, I64))], Return(1))]),
    );
    p.functions.insert(
        "dead".into(),
        function(vec![block(
            &[],
            [(0, Call("dead".into(), vec![]))],
            Return(0),
        )]),
    );
    assert_eq!(run(&p), 42);
    apply(&mut p, eliminate);
    assert_eq!(
        p.functions.keys().map(String::as_str).collect::<Vec<_>>(),
        ["main", "other.read"]
    );
    assert_eq!(
        p.functions["main"].blocks,
        [block(
            &[],
            [
                (0, Stack { size: 8, align: 8 }),
                (2, Const(42)),
                (5, Store(0, 0, 2, I64)),
                (6, Call("other.read".into(), vec![0]))
            ],
            Return(6)
        )]
    );
    assert_eq!(
        p.functions["other.read"].blocks,
        [block(&[0], [(1, Load(0, 0, I64))], Return(1))]
    );
    assert_eq!(run(&p), 42);
}

#[test]
fn address_taken_and_disagreeing_call_sites_keep_their_parameters() {
    for indirect in [false, true] {
        let mut p = main(vec![block(
            &[],
            [
                (0, Const(5)),
                (1, Const(8)),
                (2, Call("m.inc".into(), vec![0])),
                (3, FuncAddr("m.inc".into())),
                (
                    4,
                    if indirect {
                        Indirect(3, vec![1])
                    } else {
                        Call("m.inc".into(), vec![1])
                    },
                ),
                (5, Binary(Bin::Add, 2, 4)),
            ],
            Return(5),
        )]);
        p.functions.insert(
            "m.inc".into(),
            function(vec![block(
                &[0],
                [(1, Const(1)), (2, Binary(Bin::Add, 0, 1))],
                Return(2),
            )]),
        );
        if !indirect {
            crate::cfg::dce(p.functions.get_mut("main").unwrap());
        }
        assert_eq!(run(&p), 15);
        apply(&mut p, propagate);
        apply(&mut p, eliminate);
        assert_eq!(p.functions["m.inc"].blocks[0].params, [0]);
        assert_eq!(run(&p), 15);
    }
}

#[test]
fn indirect_call_through_parameter_and_return_phi_keeps_pointer_origin() {
    extern "C" fn answer() -> i64 {
        21
    }
    let address = answer as *const () as usize as i64;
    let mut p = main(vec![
        block(
            &[],
            [
                (0, Const(address)),
                (1, Call("apply".into(), vec![0])),
                (2, Call("address".into(), vec![])),
            ],
            Jump(1, vec![2]),
        ),
        block(
            &[3],
            [(4, Indirect(3, vec![])), (5, Binary(Bin::Add, 1, 4))],
            Return(5),
        ),
    ]);
    p.functions.insert(
        "apply".into(),
        function(vec![block(&[0], [(1, Indirect(0, vec![]))], Return(1))]),
    );
    p.functions.insert(
        "address".into(),
        function(vec![block(&[], [(0, Const(address))], Return(0))]),
    );
    assert_eq!(run(&p), 42);
    apply(&mut p, propagate);
    apply(&mut p, eliminate);
    assert_eq!(p.functions["apply"].blocks[0].params, [0]);
    assert_eq!(run(&p), 42);
}

#[test]
fn sparse_edges_prune_infeasible_calls_and_keep_switch_default() {
    let mut p = main(vec![
        block(
            &[],
            [(0, Const(-1)), (1, Call("feature".into(), vec![0]))],
            Switch {
                index: 1,
                targets: vec![1],
                default: 2,
            },
        ),
        block(
            &[],
            [
                (2, Const(666)),
                (3, Call("shared".into(), vec![2])),
                (4, Call("unused".into(), vec![])),
            ],
            Return(3),
        ),
        block(
            &[],
            [(5, Const(6)), (6, Call("shared".into(), vec![5]))],
            Return(6),
        ),
    ]);
    p.functions
        .insert("feature".into(), function(vec![block(&[0], [], Return(0))]));
    p.functions
        .insert("shared".into(), function(vec![block(&[0], [], Return(0))]));
    p.functions.insert(
        "unused".into(),
        function(vec![block(&[], [(0, Const(9))], Return(0))]),
    );
    assert_eq!(run(&p), 6);
    apply(&mut p, propagate);
    apply(&mut p, eliminate);
    assert_eq!(p.functions.len(), 1);
    assert_eq!(
        p.functions["main"].blocks,
        [
            block(&[], [], Jump(1, vec![])),
            block(&[], [(6, Const(6))], Return(6))
        ]
    );
    assert_eq!(run(&p), 6);
}

#[test]
fn recursive_backedge_widens_counter_but_preserves_invariant() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Const(5)),
            (1, Const(24)),
            (2, Call("count".into(), vec![0, 1])),
        ],
        Return(2),
    )]);
    p.functions.insert(
        "count".into(),
        function(vec![
            block(&[0, 1], [], Branch(0, 1, vec![], 2, vec![])),
            block(
                &[],
                [
                    (2, Const(1)),
                    (3, Binary(Bin::Sub, 0, 2)),
                    (4, Call("count".into(), vec![3, 1])),
                    (5, Binary(Bin::Add, 4, 2)),
                ],
                Return(5),
            ),
            block(&[], [], Return(1)),
        ]),
    );
    assert_eq!(run(&p), 29);
    apply(&mut p, propagate);
    assert_eq!(p.functions["count"].blocks[0].params, [0]);
    assert!(matches!(&p.functions["count"].blocks[1].insts[2].op,Call(_,args) if args==&[3]));
    assert_eq!(run(&p), 29);
}

#[test]
fn call_returning_constant_keeps_the_original_checked_operation() {
    let mut p = main(vec![block(
        &[],
        [(0, Const(i64::MAX)), (1, Call("checked".into(), vec![0]))],
        Return(1),
    )]);
    p.functions.insert(
        "checked".into(),
        function(vec![block(
            &[0],
            [(1, Const(1)), (2, Binary(Bin::Add, 0, 1)), (3, Const(17))],
            Return(3),
        )]),
    );
    apply(&mut p, propagate);
    apply(&mut p, eliminate);
    assert!(matches!(
        p.functions["main"].blocks[0].insts[0].op,
        Call(..)
    ));
    assert!(
        p.functions["checked"].blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i.op, Binary(Bin::Add, ..)))
    );
}

#[test]
fn copies_propagate_field_liveness_backward_across_distinct_allocations() {
    let mut p = main(vec![block(
        &[],
        [
            (0, Stack { size: 24, align: 8 }),
            (1, Stack { size: 16, align: 8 }),
            (2, Const(99)),
            (3, Const(73)),
            (4, Store(0, 8, 2, I64)),
            (5, Store(0, 16, 3, I64)),
            (6, Load(0, 8, I64)),
            (7, Load(0, 16, I64)),
            (8, Store(1, 0, 6, I64)),
            (9, Store(1, 8, 7, I64)),
            (10, Load(1, 8, I64)),
        ],
        Return(10),
    )]);
    assert_eq!(run(&p), 73);
    apply(&mut p, eliminate);
    assert_eq!(
        p.functions["main"].blocks,
        [block(
            &[],
            [
                (0, Stack { size: 8, align: 8 }),
                (1, Stack { size: 8, align: 8 }),
                (3, Const(73)),
                (5, Store(0, 0, 3, I64)),
                (7, Load(0, 0, I64)),
                (9, Store(1, 0, 7, I64)),
                (10, Load(1, 0, I64))
            ],
            Return(10)
        )]
    );
    assert_eq!(run(&p), 73);
}

#[test]
fn phi_aliases_and_returned_records_share_one_compacted_layout() {
    for choice in [0, 1] {
        let mut p = main(vec![
            block(
                &[],
                [
                    (0, Const(choice)),
                    (1, Const(8)),
                    (2, Const(11)),
                    (3, Call("build".into(), vec![1])),
                    (4, Call("build".into(), vec![2])),
                ],
                Branch(0, 1, vec![3], 1, vec![4]),
            ),
            block(
                &[5],
                [(6, Load(5, 32, I64)), (7, Release(3)), (8, Release(4))],
                Return(6),
            ),
        ]);
        p.functions.insert(
            "build".into(),
            function(vec![block(
                &[0],
                [
                    (1, Const(24)),
                    (2, Const(0)),
                    (
                        3,
                        Runtime("velo_record_new".into(), vec![1, 2, 2], Ret::I64),
                    ),
                    (4, Store(3, 16, 1, I64)),
                    (5, Store(3, 32, 0, I64)),
                ],
                Return(3),
            )]),
        );
        let expected = if choice == 1 { 8 } else { 11 };
        assert_eq!(run(&p), expected);
        apply(&mut p, eliminate);
        let build = &p.functions["build"].blocks[0].insts;
        assert_eq!(
            build.iter().filter(|i| matches!(i.op, Store(..))).count(),
            1
        );
        assert!(build.iter().any(|i| i.op == Const(8)));
        assert_eq!(p.functions["main"].blocks[1].insts[0].op, Load(5, 16, I64));
        assert_eq!(run(&p), expected);
    }
}

#[test]
fn alias_escape_unknown_origin_and_mixed_width_preserve_layout() {
    for op in [Binary(Bin::Add, 0, 2), Load(0, 9, U8), Load(0, 8, U32)] {
        // Keep the extra operation live by using a comparison. Loads view overlapping bytes.
        let mut p = main(vec![block(
            &[],
            [
                (0, Stack { size: 16, align: 8 }),
                (1, Const(99)),
                (2, Const(0)),
                (3, Store(0, 8, 1, I64)),
                (4, op),
                (5, Load(0, 8, I64)),
                (6, Binary(Bin::Ne, 4, 2)),
                (7, Binary(Bin::Add, 5, 6)),
            ],
            Return(7),
        )]);
        let original = p.clone();
        apply(&mut p, eliminate);
        assert_eq!(original, p);
        assert_eq!(run(&p), run(&original));
    }
    let mut p = main(vec![block(
        &[],
        [
            (0, Stack { size: 16, align: 8 }),
            (1, Stack { size: 8, align: 8 }),
            (2, Const(5)),
            (3, Store(0, 8, 2, I64)),
            (4, Store(1, 0, 0, I64)),
            (5, Load(1, 0, I64)),
            (6, Load(5, 8, I64)),
        ],
        Return(6),
    )]);
    let original = p.clone();
    apply(&mut p, eliminate);
    assert_eq!(original, p);
    assert_eq!(run(&p), 5);
}

fn source(src: &str) -> Program {
    let ast = velo_parser::parse(src).unwrap();
    let analysis = velo_sema::analyze(&ast);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let mut p = velo_ir::lower_program(&analysis).unwrap();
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

#[test]
fn actual_struct_shrinks_across_a_non_inlined_call() {
    let mut p = source(
        r#"struct Pair:
    unused: Int
    live: Int
@inline(never)
fn read(p: Pair) -> Int:
    return p.live
fn answer() -> Int:
    let p = Pair(4, 9)
    return read(p)
fn main():
    answer()
"#,
    );
    assert_eq!(run(&p), 9);
    let loads = |p: &Program| {
        p.functions["read"]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| {
                if let Load(_, at, I64) = i.op {
                    Some(at)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(loads(&p), [24]);
    apply(&mut p, eliminate);
    assert_eq!(loads(&p), [16]);
    assert_eq!(run(&p), 9);
}

#[test]
fn whole_pipeline_preserves_drop_hook_and_reference_metadata() {
    let mut p = source(
        r#"struct Guard:
    id: Int
    text: String
impl Guard:
    fn __drop__(mut self):
        self.id = 0
fn answer() -> Int:
    let ticket = Guard(77, "live")
    return ticket.id
fn main():
    answer()
"#,
    );
    assert_eq!(run(&p), 77);
    crate::optimize_with_options(
        &mut p,
        OptLevel::O3,
        crate::Options {
            lto: true,
            verify_each: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(p.functions.keys().any(|n| n.contains("__drop__")));
    assert!(
        p.functions
            .values()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.op,Runtime(n,..) if n=="velo_record_new_with_drop"))
    );
    assert_eq!(run(&p), 77);
}
