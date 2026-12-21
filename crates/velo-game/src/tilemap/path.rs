//! Dense four-neighbour grids share the A* core with arbitrary indexed graphs.
//! Costs are paid on entry. The reverse flow search therefore uses the cost
//! of the cell being expanded, not the cost of its predecessor.
use super::area;
use glam::Vec2;
use std::{cmp::Reverse, collections::BinaryHeap};

/// A* on any graph with stable dense node indices. Edge costs are unsigned;
/// an admissible heuristic (zero for Dijkstra) guarantees an optimal path.
/// Neighbour iterators need no allocation. Stale heap entries are discarded.
pub fn astar<N: Copy, I: IntoIterator<Item = (N, u32)>>(
    count: usize,
    start: N,
    goal: N,
    index: impl Fn(N) -> usize,
    edges: impl Fn(N) -> I,
    estimate: impl Fn(N, N) -> u64,
) -> Vec<N> {
    let mut cost = vec![u64::MAX; count];
    let mut parent = vec![None; count];
    let mut nodes = vec![start; count];
    let mut open = BinaryHeap::new();
    let start_id = index(start);
    let end = index(goal);
    if start_id >= count || end >= count {
        return vec![];
    }
    cost[start_id] = 0;
    open.push(Reverse((estimate(start, goal), Reverse(0u64), start_id)));
    while let Some(Reverse((_, Reverse(g), u))) = open.pop() {
        if cost[u] != g {
            continue;
        }
        if u == end {
            let mut at = u;
            let mut path = vec![nodes[at]];
            while let Some(prev) = parent[at] {
                at = prev;
                path.push(nodes[at]);
            }
            path.reverse();
            return path;
        }
        for (node, step) in edges(nodes[u]) {
            let v = index(node);
            let next = g.saturating_add(step as u64);
            if v < count && next < cost[v] {
                cost[v] = next;
                parent[v] = Some(u);
                nodes[v] = node;
                open.push(Reverse((
                    next.saturating_add(estimate(node, goal)),
                    Reverse(next),
                    v,
                )));
            }
        }
    }
    vec![]
}

#[derive(Clone)]
pub struct Grid {
    width: usize,
    height: usize,
    costs: Vec<u32>,
}

fn cell(width: usize, height: usize, p: Vec2) -> Option<usize> {
    if !p.is_finite() || p.x < 0. || p.y < 0. {
        return None;
    }
    let (x, y) = (p.x as usize, p.y as usize);
    (x < width && y < height).then(|| y * width + x)
}
fn point(width: usize, i: usize) -> Vec2 {
    Vec2::new((i % width) as f32, (i / width) as f32)
}

impl Grid {
    pub fn new(width: usize, height: usize, costs: Vec<u32>) -> Result<Self, String> {
        if area(width, height)? != costs.len() {
            return Err("wrong number of grid costs".into());
        }
        Ok(Self {
            width,
            height,
            costs,
        })
    }
    pub fn set_cost(&mut self, x: usize, y: usize, cost: u32) -> Result<(), String> {
        if x >= self.width || y >= self.height {
            return Err("cell outside grid".into());
        }
        self.costs[y * self.width + x] = cost;
        Ok(())
    }
    pub fn blocked(&self, x: usize, y: usize) -> bool {
        x >= self.width || y >= self.height || self.costs[y * self.width + x] == 0
    }
    fn valid(&self, p: Vec2) -> Option<usize> {
        cell(self.width, self.height, p).filter(|&i| self.costs[i] != 0)
    }
    fn neighbours(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let w = self.width;
        [
            (i % w != 0).then(|| i - 1),
            (i >= w).then(|| i - w),
            (i % w + 1 < w).then_some(i + 1),
            (i + w < self.costs.len()).then_some(i + w),
        ]
        .into_iter()
        .flatten()
        .filter(|&j| self.costs[j] != 0)
    }
    pub fn find_path(&self, start: Vec2, goal: Vec2) -> Vec<Vec2> {
        let (Some(s), Some(g)) = (self.valid(start), self.valid(goal)) else {
            return vec![];
        };
        let w = self.width;
        astar(
            self.costs.len(),
            s,
            g,
            |i| i,
            |i| self.neighbours(i).map(|j| (j, self.costs[j])),
            |i, j| ((i % w).abs_diff(j % w) + (i / w).abs_diff(j / w)) as u64,
        )
        .into_iter()
        .map(|i| point(w, i))
        .collect()
    }

    /// One reverse Dijkstra traversal, then O(1) lookups for all agents.
    pub fn flow(&self, goal: Vec2) -> FlowField {
        let n = self.costs.len();
        let mut field = FlowField {
            width: self.width,
            height: self.height,
            next: vec![usize::MAX; n],
            distance: vec![u64::MAX; n],
        };
        let Some(end) = self.valid(goal) else {
            return field;
        };
        field.distance[end] = 0;
        field.next[end] = end;
        let mut open = BinaryHeap::from([Reverse((0u64, end))]);
        while let Some(Reverse((cost, node))) = open.pop() {
            if cost != field.distance[node] {
                continue;
            }
            let candidate = cost + self.costs[node] as u64;
            for pred in self.neighbours(node) {
                if candidate < field.distance[pred] {
                    field.distance[pred] = candidate;
                    field.next[pred] = node;
                    open.push(Reverse((candidate, pred)));
                }
            }
        }
        field
    }
}

pub struct FlowField {
    width: usize,
    height: usize,
    next: Vec<usize>,
    distance: Vec<u64>,
}
impl FlowField {
    pub fn direction(&self, p: Vec2) -> Vec2 {
        let Some(i) = cell(self.width, self.height, p) else {
            return Vec2::ZERO;
        };
        let j = self.next[i];
        if j == usize::MAX {
            Vec2::ZERO
        } else {
            point(self.width, j) - point(self.width, i)
        }
    }
    pub fn distance(&self, p: Vec2) -> Option<u64> {
        cell(self.width, self.height, p)
            .map(|i| self.distance[i])
            .filter(|&d| d != u64::MAX)
    }
}
