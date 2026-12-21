use super::*;
use crate::testing::{block, function};
use velo_ir::{Op::Const, Term::*};

fn graph(edges: &[(usize, usize)]) -> (Cfg, Dominators, LoopInfo) {
    let mut blocks = vec![];
    for (i, &(a, b)) in edges.iter().enumerate() {
        let term = if a == 0 {
            Return(0)
        } else if b == 0 {
            Jump(a, vec![])
        } else {
            Branch(0, a, vec![], b, vec![])
        };
        blocks.push(block(&[], (i == 0).then_some((0, Const(1))), term));
    }
    let cfg = Cfg::new(&function(blocks));
    let dom = Dominators::new(&cfg);
    let info = LoopInfo::new(&cfg, &dom);
    (cfg, dom, info)
}

#[test]
fn diamond_parallel_edges_and_disconnected_cycle() {
    let (g, d, info) = graph(&[(1, 2), (3, 3), (3, 0), (0, 0), (5, 0), (4, 3)]);
    assert_eq!(g.preds[3], [1, 2, 5]);
    assert_eq!(g.succs[1], [3]);
    assert_eq!(d.idom, [None, Some(0), Some(0), Some(0), None, None]);
    assert_eq!(d.frontier[1], BTreeSet::from([3]));
    assert_eq!(d.frontier[2], d.frontier[1]);
    assert!(d.frontier[0].is_empty() && !d.reachable(4));
    assert!(!d.dominates(4, 4) && !d.dominates(0, 5));
    assert!(info.loops.is_empty());
}

#[test]
fn nested_loops_combine_latches_and_annotate_exits() {
    let (_, d, info) = graph(&[
        (1, 0),
        (2, 7),
        (3, 6),
        (4, 5),
        (2, 0),
        (2, 0),
        (1, 0),
        (0, 0),
    ]);
    assert_eq!(info.depth, [0, 1, 2, 2, 2, 2, 1, 0]);
    let [inner, outer] = info.loops.as_slice() else {
        panic!()
    };
    assert_eq!(inner.header, 2);
    assert_eq!(inner.blocks, BTreeSet::from([2, 3, 4, 5]));
    assert_eq!(inner.latches, BTreeSet::from([4, 5]));
    assert_eq!(inner.exits, BTreeSet::from([6]));
    assert_eq!(inner.preheader, None);
    assert_eq!(outer.preheader, Some(0));
    assert_eq!(outer.exits, BTreeSet::from([7]));
    assert!(d.frontier[2].contains(&2) && d.frontier[1].contains(&1));
}

#[test]
fn self_loop_and_irreducible_region() {
    let (_, _, info) = graph(&[(1, 0), (1, 2), (0, 0)]);
    assert_eq!(info.loops[0].blocks, BTreeSet::from([1]));
    let (_, d, info) = graph(&[(1, 2), (2, 3), (1, 3), (0, 0)]);
    assert!(!d.dominates(1, 2) && !d.dominates(2, 1));
    assert!(info.loops.is_empty());
}

#[test]
fn chk_and_frontiers_match_path_removal_oracle() {
    // 删除 a 后不能从入口到达 b，当且仅当 a 支配可达的 b。
    let mut seed = 91u32;
    for n in 2..18 {
        for _ in 0..16 {
            let mut next = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed as usize % n
            };
            let edges = (0..n).map(|_| (next(), next())).collect::<Vec<_>>();
            let (g, d, _) = graph(&edges);
            for a in 0..n {
                let mut seen = vec![false; n];
                let mut queue = vec![0];
                while let Some(v) = queue.pop() {
                    if v == a || std::mem::replace(&mut seen[v], true) {
                        continue;
                    }
                    queue.extend(g.succs[v].iter().copied());
                }
                let dominates = |b| g.rpo.contains(&b) && !seen[b];
                for b in 0..n {
                    assert_eq!(d.dominates(a, b), dominates(b), "{edges:?}");
                    let front =
                        g.preds[b].iter().any(|&p| dominates(p)) && (a == b || !dominates(b));
                    assert_eq!(d.frontier[a].contains(&b), front, "{edges:?}");
                }
            }
        }
    }
}
