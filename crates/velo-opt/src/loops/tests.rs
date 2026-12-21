use super::*;
use crate::testing::{block, check_pass, function, run};
use Bin::*;
use Op::*;
use Term::*;

fn count(n: i64, stride: i64, product: Op) -> Vec<BasicBlock> {
    vec![
        block(
            &[],
            [
                (0, Const(0)),
                (1, Const(n)),
                (2, Const(1)),
                (3, Const(stride)),
            ],
            Jump(1, vec![0, 0]),
        ),
        block(
            &[4, 5],
            [(6, Binary(Lt, 4, 1))],
            Branch(6, 2, vec![], 3, vec![]),
        ),
        block(
            &[],
            [(7, product), (8, Binary(Add, 5, 7)), (9, Binary(Add, 4, 2))],
            Jump(1, vec![9, 8]),
        ),
        block(&[], [], Return(5)),
    ]
}

#[test]
fn licm_guarded_snapshot_preserves_the_empty_path() {
    for (n, op, result) in [(3, Binary(Mul, 1, 3), 72), (0, Binary(Div, 1, 0), 0)] {
        let before = count(n, 8, op.clone());
        let after = vec![
            block(
                &[],
                [
                    (0, Const(0)),
                    (1, Const(n)),
                    (2, Const(1)),
                    (3, Const(8)),
                    (10, Binary(Lt, 0, 1)),
                    (11, Const(0)),
                ],
                Branch(10, 4, vec![], 5, vec![11]),
            ),
            block(
                &[4, 5],
                [(6, Binary(Lt, 4, 1))],
                Branch(6, 2, vec![], 3, vec![]),
            ),
            block(
                &[],
                [(8, Binary(Add, 5, 7)), (9, Binary(Add, 4, 2))],
                Jump(1, vec![9, 8]),
            ),
            block(&[], [], Return(5)),
            block(&[], [(12, op)], Jump(5, vec![12])),
            block(&[7], [], Jump(1, vec![0, 0])),
        ];
        check_pass(licm, before, after, result);
    }
}

#[test]
fn licm_makes_a_preheader_and_merges_external_inputs() {
    let mut before = count(3, 8, Binary(Or, 1, 3));
    before[0].term = Branch(2, 1, vec![0, 0], 1, vec![2, 0]);
    let mut after = before.clone();
    after[0].term = Branch(2, 4, vec![0, 0], 4, vec![2, 0]);
    after[2].insts.remove(0);
    after.push(block(
        &[10, 11],
        [(7, Binary(Or, 1, 3))],
        Jump(1, vec![10, 11]),
    ));
    check_pass(licm, before, after, 33);
}

#[test]
fn licm_never_crosses_a_prior_observable_store() {
    let mut before = count(3, 8, Binary(Mul, 1, 3));
    before[0].insts.push(Inst {
        id: 10,
        op: Stack { size: 8, align: 8 },
    });
    before[2].insts.insert(
        0,
        Inst {
            id: 11,
            op: Store(10, 0, 4, Width::I64),
        },
    );
    check_pass(licm, before.clone(), before, 72);
}

#[test]
fn strength_snapshot_has_no_overflow_on_the_exit_iteration() {
    for (n, stride, result) in [(4, 8, 48), (2, i64::MAX, i64::MAX), (4, -3, -18)] {
        let before = count(n, stride, Binary(Mul, 4, 3));
        let after = vec![
            block(
                &[],
                [
                    (0, Const(0)),
                    (1, Const(n)),
                    (2, Const(1)),
                    (3, Const(stride)),
                    (10, Const(-stride)),
                    (11, Const(stride)),
                ],
                Jump(1, vec![0, 0, 10]),
            ),
            block(
                &[4, 5, 12],
                [(6, Binary(Lt, 4, 1))],
                Branch(6, 2, vec![], 3, vec![]),
            ),
            block(
                &[],
                [
                    (7, Binary(Add, 12, 11)),
                    (8, Binary(Add, 5, 7)),
                    (9, Binary(Add, 4, 2)),
                ],
                Jump(1, vec![9, 8, 7]),
            ),
            block(&[], [], Return(5)),
        ];
        check_pass(strength_reduce, before, after, result);
    }
}

#[test]
fn strength_preserves_bypassed_products_and_unrepresentable_seeds() {
    let mut before = count(3, 4, Binary(Mul, 4, 3));
    before[1].term = Branch(6, 4, vec![], 3, vec![]);
    before.push(block(
        &[],
        [(10, Binary(Eq, 4, 0))],
        Branch(10, 5, vec![], 2, vec![]),
    ));
    before.push(block(&[], [(11, Binary(Add, 4, 2))], Jump(1, vec![11, 5])));
    check_pass(strength_reduce, before.clone(), before, 12);
    let before = count(1, i64::MIN, Binary(Mul, 4, 3));
    check_pass(strength_reduce, before.clone(), before, 0);
}

fn guarded() -> Vec<BasicBlock> {
    let mut blocks = count(4, 8, Binary(Mul, 4, 3));
    blocks[1].term = Branch(6, 4, vec![], 3, vec![]);
    blocks.push(block(
        &[],
        [(10, Binary(Ult, 4, 1))],
        Branch(10, 2, vec![], 5, vec![]),
    ));
    blocks.push(failure(INDEX_BOUNDS_MESSAGE));
    blocks
}
fn failure(message: &str) -> BasicBlock {
    block(
        &[],
        [
            (11, Data(message.as_bytes().to_vec())),
            (12, Const(message.len() as i64)),
            (13, Runtime("velo_panic".into(), vec![11, 12], Ret::Void)),
        ],
        Unreachable,
    )
}

#[test]
fn bce_snapshot_recognizes_proven_index_ranges() {
    let before = guarded();
    let mut after = count(4, 8, Binary(Mul, 4, 3));
    after[1].term = Branch(6, 4, vec![], 3, vec![]);
    after.push(block(&[], [], Jump(2, vec![])));
    check_pass(|f| bounds(f, false), before, after, 48);
}

#[test]
fn unchecked_snapshot_keeps_other_faults() {
    let mut before = guarded();
    // 使用非归纳变量作为下标，区分显式开关和自动区间证明。
    before[4].insts[0].op = Binary(Ult, 0, 1);
    let mut after = before[..5].to_vec();
    after[4] = block(&[], [], Jump(2, vec![]));
    check_pass(|f| bounds(f, true), before.clone(), after, 48);
    before[5] = failure("invalid slice bounds");
    check_pass(|f| bounds(f, true), before.clone(), before, 48);
}

#[test]
fn bce_does_not_assume_closed_ranges_or_nonnegative_origins() {
    for changed in [0, 1, 2] {
        let mut blocks = guarded();
        match changed {
            0 => blocks[0].insts[0].op = Const(-1),
            1 => blocks[1].insts[0].op = Binary(Le, 4, 1),
            _ => blocks[2].insts[2].op = Binary(Sub, 4, 2),
        }
        let mut f = function(blocks.clone());
        bounds(&mut f, false);
        assert_eq!(f.blocks, blocks);
    }
}

fn lower(src: &str) -> Program {
    let ast = velo_parser::parse(src).unwrap();
    let a = velo_sema::analyze(&ast);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let mut p = velo_ir::lower_program(&a).unwrap();
    // 保留所有权和清理指令，将打印的标量改为 JIT 返回值。
    for b in &mut p.functions.get_mut("main").unwrap().blocks {
        for i in &mut b.insts {
            if let Runtime(name, args, _) = &i.op {
                if name == "velo_print_word" {
                    b.term = Return(args[0]);
                    i.op = Const(0);
                }
            }
        }
    }
    p
}

fn guards(f: &Function) -> usize {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(&i.op,Data(bytes) if bytes==INDEX_BOUNDS_MESSAGE.as_bytes()))
        .count()
}

#[test]
fn signed_remainders_need_all_input_and_backedge_proofs() {
    for (seed, step, limit, valid) in [
        (0, 1, 64, true),
        (-1, 1, 64, false),
        (0, -1, 64, false),
        (0, 1, 65, false),
        (0, 1, 0, false),
    ] {
        let mut blocks = count(10, limit, Binary(Rem, 4, 3));
        blocks[0].insts[0].op = Const(seed);
        blocks[0].insts[2].op = Const(step);
        let facts = integer_facts(&function(blocks));
        assert_eq!(facts.valid_shifts.contains(&7), valid);
    }
}

#[test]
fn fixed_buffers_borrow_only_successful_unaliased_allocations() {
    for (work, eligible) in [
        ("xs[i] = 5", true),
        ("xs.push(5)", false),
        ("xs.pop()", false),
    ] {
        let program = lower(&format!(
            "fn f(n: Int, i: Int) -> Int:\n    var xs = [1] * n\n    {work}\n    return xs[i]\nfn main():\n    print(f(10, 3))\n"
        ));
        let f = &program.functions["f"];
        let (cfg, dom, _) = analyze(f);
        assert_eq!(
            !fixed_word_buffers(f, &cfg, &dom).is_empty(),
            eligible,
            "{work}"
        );
        assert_eq!(run(&program), if eligible { 5 } else { 1 });
    }
}
#[test]
fn lowered_arrays_and_immutable_vecs_lose_only_proven_guards() {
    for ty in ["Array[Int, 4]", "Vec[Int]"] {
        let src = format!(
            "fn total(xs: {ty}) -> Int:\n    var s = 0\n    for i in 0..xs.len():\n        s = s + xs[i]\n    return s\nfn main():\n    print(total([1, 2, 3, 4]))\n"
        );
        let mut p = lower(&src);
        assert_eq!(run(&p), 10);
        let f = p.functions.get_mut("total").unwrap();
        assert_eq!(guards(f), 1);
        bounds(f, false);
        assert_eq!(guards(f), 0, "{ty}: {f:?}");
        licm(f);
        strength_reduce(f);
        if ty.starts_with("Array") {
            assert!(
                !f.blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .any(|i| matches!(i.op, Binary(Mul, ..)))
            );
        }
        assert_eq!(run(&p), 10);
    }
}

#[test]
fn stencil_needs_both_endpoints_and_never_reuses_a_resized_length() {
    for (start, stop, expected) in [
        ("1", "xs.len() - 1", 0),
        ("0", "xs.len() - 1", 1),
        ("1", "xs.len()", 1),
    ] {
        let mut p = lower(&format!(
            "fn neighbors(xs: Vec[Int]) -> Int:\n    var s = 0\n    for i in {start}..({stop}):\n        s = s + xs[i-1] + xs[i] + xs[i+1]\n    return s\nfn main():\n    print(neighbors([1,2,3,4]))\n"
        ));
        let f = p.functions.get_mut("neighbors").unwrap();
        assert_eq!(guards(f), 3);
        bounds(f, false);
        assert_eq!(guards(f), expected, "{start}..{stop}");
        if expected == 0 {
            assert_eq!(proven_word_accesses(f).len(), 3);
            assert_eq!(run(&p), 15);
        }
    }
    let mut p = lower(
        "fn unstable(mut xs: Vec[Int]) -> Int:\n    var s = 0\n    for i in 1..(xs.len()-1):\n        xs.pop()\n        s = s + xs[i+1]\n    return s\nfn main():\n    var a = [1,2,3]\n    print(unstable(a))\n",
    );
    let f = p.functions.get_mut("unstable").unwrap();
    bounds(f, false);
    assert_eq!(guards(f), 1);
}

#[test]
fn repeated_vector_uses_its_runtime_count_only_when_safe() {
    for (upper, expected) in [("n", 0), ("(n+1)", 1)] {
        let mut p = lower(&format!(
            "fn total(n: Int) -> Int:\n    a = [2] * n\n    var s = 0\n    for i in 0..{upper}:\n        s = s + a[i]\n    return s\nfn main():\n    print(total(7))\n"
        ));
        let f = p.functions.get_mut("total").unwrap();
        bounds(f, false);
        assert_eq!(guards(f), expected);
        if expected == 0 {
            assert_eq!(run(&p), 14)
        }
    }
}

#[test]
fn vec_length_may_change_after_range_capture() {
    let mut p = lower(
        "fn total(mut xs: Vec[Int]) -> Int:\n    var s = 0\n    for i in 0..xs.len():\n        xs.push(5)\n        s = s + xs[i]\n    return s\nfn main():\n    var a = [1,2,3]\n    print(total(a))\n",
    );
    assert_eq!(run(&p), 6);
    let f = p.functions.get_mut("total").unwrap();
    bounds(f, false);
    assert_eq!(guards(f), 1);
    assert_eq!(run(&p), 6);
}

#[test]
fn full_pipeline_optimizes_nested_array_access_and_preserves_dynamic_sum() {
    let source = r#"fn total(xs: Array[Array[Int,3],2]) -> Int:
    var s = 0
    for row in 0..2:
        var col = 0
        while col < 3:
            s = s + xs[row][col]
            col = col + 1
    return s

fn main():
    print(total([[1,2,3],[4,5,6]]))
"#;
    let p = lower(source);
    assert_eq!(run(&p), 21);
    assert_eq!(guards(&p.functions["total"]), 2);
    for level in [OptLevel::O2, OptLevel::O3] {
        let mut q = p.clone();
        crate::optimize(&mut q, level).unwrap();
        assert_eq!(run(&q), 21);
        assert_eq!(
            guards(&q.functions["total"]),
            0,
            "{:?}",
            q.functions["total"]
        );
    }
}

#[test]
fn checked_stencil_keeps_scalar_fallback_and_avoids_arc_traffic() {
    let mut p = lower(include_str!(
        "../../../../benchmarks/suite/stage28/stencil.vl"
    ));
    crate::optimize(&mut p, OptLevel::O3).unwrap();
    let f = &p.functions["neighbors"];
    assert_eq!(guards(f), 0);
    assert!(
        !f.blocks
            .iter()
            .flat_map(|bb| &bb.insts)
            .any(|i| matches!(i.op, Retain(_) | Release(_)))
    );
    assert!(proven_word_accesses(f).len() >= 3);
}

#[test]
fn lowered_dynamic_length_loop_and_signed_conditions() {
    let src = r#"fn total(xs: Vec[Int]) -> Int:
    var i = 0
    var sum = 0
    while i < xs.len():
        sum = sum + xs[i]
        i = i + 1
    return sum
fn main():
    print(total([3,4,5]))
"#;
    let mut p = lower(src);
    assert_eq!(run(&p), 12);
    let f = p.functions.get_mut("total").unwrap();
    bounds(f, false);
    assert_eq!(guards(f), 0, "{f:?}");
    assert_eq!(run(&p), 12);
}
