//! 分析快照只对应构造时的 CFG。变更边或块编号后必须重建，不在 Pass 间共享可失效的引用。
use crate::cfg;
use std::collections::{BTreeMap, BTreeSet};
use velo_ir::{BlockId, Function};

/// preds/succs 是去重的块邻接表。平行边上的不同 φ 输入应通过 Term::edges 枚举。
#[derive(Clone, Debug)]
pub struct Cfg {
    pub preds: Vec<Vec<BlockId>>,
    pub succs: Vec<Vec<BlockId>>,
    pub rpo: Vec<BlockId>,
}

impl Cfg {
    pub fn new(f: &Function) -> Self {
        let n = f.blocks.len();
        let mut preds = vec![vec![]; n];
        let mut succs = vec![vec![]; n];
        for (from, b) in f.blocks.iter().enumerate() {
            b.term.edges(|to, _| {
                if preds[to].last() != Some(&from) {
                    preds[to].push(from);
                    succs[from].push(to);
                }
            });
        }
        Self {
            preds,
            succs,
            rpo: if n == 0 { vec![] } else { cfg::rpo(f) },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Dominators {
    /// 入口和不可达块没有直接支配者。
    pub idom: Vec<Option<BlockId>>,
    pub children: Vec<Vec<BlockId>>,
    pub frontier: Vec<BTreeSet<BlockId>>,
    start: Vec<usize>,
    end: Vec<usize>,
}

impl Dominators {
    pub fn new(cfg: &Cfg) -> Self {
        Self::compute(cfg, true)
    }
    pub(crate) fn for_verification(cfg: &Cfg) -> Self {
        Self::compute(cfg, false)
    }

    fn compute(cfg: &Cfg, frontiers: bool) -> Self {
        let n = cfg.preds.len();
        let mut rank = vec![usize::MAX; n];
        for (i, &b) in cfg.rpo.iter().enumerate() {
            rank[b] = i;
        }
        let mut idom = vec![None; n];
        let mut children = vec![vec![]; n];
        let mut frontier = vec![BTreeSet::new(); n];
        let mut start = vec![usize::MAX; n];
        let mut end = vec![0; n];
        if n > 0 {
            // Cooper–Harvey–Kennedy。逆后序扫描，沿两条已知的支配链求交。
            idom[0] = Some(0);
            loop {
                let mut changed = false;
                for &b in cfg.rpo.iter().skip(1) {
                    let mut known = cfg.preds[b].iter().copied().filter(|&p| idom[p].is_some());
                    let mut common = known
                        .next()
                        .expect("reachable block has an earlier predecessor");
                    for mut p in known {
                        while p != common {
                            if rank[p] > rank[common] {
                                p = idom[p].unwrap();
                            } else {
                                common = idom[common].unwrap();
                            }
                        }
                    }
                    if idom[b] != Some(common) {
                        idom[b] = Some(common);
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
            for &b in cfg.rpo.iter().skip(1) {
                let parent = idom[b].unwrap();
                children[parent].push(b);
                if frontiers && cfg.preds[b].len() >= 2 {
                    for mut pred in cfg.preds[b].iter().copied().filter(|&v| idom[v].is_some()) {
                        while pred != parent {
                            if !frontier[pred].insert(b) {
                                break;
                            }
                            pred = idom[pred].unwrap();
                        }
                    }
                }
            }
            idom[0] = None;
            let mut work = vec![(0, false)];
            let mut clock = 0;
            while let Some((b, leaving)) = work.pop() {
                if leaving {
                    end[b] = clock;
                } else {
                    start[b] = clock;
                    clock += 1;
                    work.push((b, true));
                    work.extend(children[b].iter().rev().map(|&c| (c, false)));
                }
            }
        }
        Self {
            idom,
            children,
            frontier,
            start,
            end,
        }
    }
    pub fn reachable(&self, b: BlockId) -> bool {
        self.start.get(b).is_some_and(|&n| n != usize::MAX)
    }
    pub fn dominates(&self, a: BlockId, b: BlockId) -> bool {
        self.reachable(a)
            && self.reachable(b)
            && self.start[a] <= self.start[b]
            && self.start[b] < self.end[a]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NaturalLoop {
    pub header: BlockId,
    pub blocks: BTreeSet<BlockId>,
    pub latches: BTreeSet<BlockId>,
    pub preheader: Option<BlockId>,
    pub exits: BTreeSet<BlockId>,
}
#[derive(Clone, Debug, Default)]
pub struct LoopInfo {
    /// 内层先于外层，同一头部的多条回边合成一个循环。
    pub loops: Vec<NaturalLoop>,
    pub depth: Vec<usize>,
}
impl LoopInfo {
    pub fn new(cfg: &Cfg, dom: &Dominators) -> Self {
        let mut back_edges = BTreeMap::<BlockId, BTreeSet<BlockId>>::new();
        for &tail in &cfg.rpo {
            for &head in &cfg.succs[tail] {
                if dom.dominates(head, tail) {
                    back_edges.entry(head).or_default().insert(tail);
                }
            }
        }
        let mut loops = vec![];
        let mut depth = vec![0; cfg.preds.len()];
        for (header, latches) in back_edges {
            let mut blocks = BTreeSet::from([header]);
            let mut work: Vec<_> = latches.iter().copied().collect();
            while let Some(t) = work.pop() {
                if blocks.insert(t) {
                    work.extend(cfg.preds[t].iter().copied().filter(|&p| dom.reachable(p)));
                }
            }
            let mut exits = BTreeSet::new();
            for &b in &blocks {
                depth[b] += 1;
                exits.extend(cfg.succs[b].iter().copied().filter(|s| !blocks.contains(s)));
            }
            let mut entries = cfg.preds[header]
                .iter()
                .copied()
                .filter(|p| dom.reachable(*p) && !blocks.contains(p));
            let preheader = entries
                .next()
                .filter(|&p| entries.next().is_none() && cfg.succs[p].len() == 1);
            loops.push(NaturalLoop {
                header,
                blocks,
                latches,
                preheader,
                exits,
            });
        }
        loops.sort_by_key(|l| (l.blocks.len(), l.header));
        Self { loops, depth }
    }
}

#[cfg(test)]
mod tests;
