use super::*;
use crate::testing::{block, main, run};
use Op::*;
use Term::*;

fn fork() -> Program {
    main(vec![
        block(&[], [(0, Const(0))], Branch(0, 1, vec![], 2, vec![])),
        block(&[], [(1, Const(2))], Return(1)),
        block(&[], [(2, Const(7))], Return(2)),
    ])
}

fn encode(p: &Program, counts: &[u64]) -> Vec<u8> {
    let layout = Schema::new(p).unwrap();
    assert_eq!(layout.slots as usize, counts.len());
    let mut result = MAGIC.to_vec();
    result.extend(layout.digest);
    result.extend(u64::from(layout.slots).to_le_bytes());
    for n in counts {
        result.extend(n.to_le_bytes());
    }
    result.extend(Sha256::digest(&result));
    result
}

#[test]
fn counter_snapshot_includes_both_arms_without_splitting_the_branch() {
    let mut p = fork();
    let schema = instrument(&mut p).unwrap();
    assert_eq!(schema.slots, 5);
    use Counter::Single;
    assert_eq!(
        p.functions["main"].blocks,
        [
            block(
                &[],
                [
                    (3, Count(0, Single)),
                    (0, Const(0)),
                    (4, Count(1, Counter::Branch(0)))
                ],
                Term::Branch(0, 1, vec![], 2, vec![])
            ),
            block(&[], [(5, Count(3, Single)), (1, Const(2))], Return(1)),
            block(&[], [(6, Count(4, Single)), (2, Const(7))], Return(2)),
        ]
    );
    assert!(instrument(&mut p).is_err());
}

#[test]
fn profile_marks_unlikely_block_and_preserves_execution() {
    let mut p = fork();
    let mut expected = p.clone();
    expected.functions.get_mut("main").unwrap().blocks[1].cold = true;
    let bytes = encode(&p, &[100, 2, 98, 2, 98]);
    let original = run(&p);
    let feedback = apply(&mut p, &bytes[..]).unwrap();
    assert_eq!(p, expected);
    assert_eq!((feedback.edge_slots, feedback.cold_blocks), (2, 1));
    assert_eq!(run(&p), original);
}

#[test]
fn parallel_switch_edges_share_one_destination_temperature() {
    let mut p = fork();
    p.functions.get_mut("main").unwrap().blocks[0].term = Switch {
        index: 0,
        targets: vec![1, 1, 2],
        default: 2,
    };
    let data = encode(&p, &[100, 1, 49, 49, 1, 50, 50]);
    let feedback = apply(&mut p, &data[..]).unwrap();
    assert_eq!(feedback.cold_blocks, 0);
    assert_eq!(run(&p), 2);
    instrument(&mut p).unwrap();
    assert_eq!(
        p.functions["main"].blocks[0].insts[2].op,
        Count(1, Counter::Switch(0, 3))
    );
}

#[test]
fn incompatible_or_damaged_profiles_do_not_mutate_ir() {
    let mut p = fork();
    let bytes = encode(&p, &[100, 2, 98, 2, 98]);
    assert!(apply(&mut p, &bytes[..48]).is_err());
    let mut bad = bytes.clone();
    bad[48] ^= 1;
    assert!(apply(&mut p, &bad[..]).is_err());
    assert_eq!(p, fork());
    p.functions.get_mut("main").unwrap().blocks[1].insts[0].op = Const(3);
    let old = p.clone();
    assert!(
        apply(&mut p, &bytes[..])
            .unwrap_err()
            .contains("fingerprint")
    );
    assert_eq!(old, p);
}

#[test]
fn only_hot_feedback_inlines_the_larger_leaf_and_keeps_the_result() {
    let mut original = main(vec![block(
        &[],
        [(0, Const(1)), (1, Call("worker".into(), vec![0]))],
        Return(1),
    )]);
    let ops = (1..=13).map(|v| (v, Binary(Bin::Add, v - 1, 0)));
    original.functions.insert(
        "worker".into(),
        crate::testing::function(vec![block(&[0], ops, Return(13))]),
    );
    let mut ordinary = original.clone();
    crate::Pass::Inline(OptLevel::O2)
        .run(&mut ordinary)
        .unwrap();
    assert_eq!(ordinary, original);
    let mut hot = original.clone();
    let bytes = encode(&original, &[24, 24]);
    let feedback = apply(&mut hot, &bytes[..]).unwrap();
    crate::inline::run(&mut hot, OptLevel::O2, false, Some(&feedback), None).unwrap();
    verify(&hot).unwrap();
    let expected = [(0, Const(1)), (2, Binary(Bin::Add, 0, 0))]
        .into_iter()
        .chain((3..=14).map(|v| (v, Binary(Bin::Add, v - 1, 0))));
    assert_eq!(
        hot.functions["main"].blocks,
        [block(&[], expected, Return(14))]
    );
    assert_eq!(run(&original), 14);
    assert_eq!(run(&hot), 14);
}
