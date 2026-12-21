//! Four-neighbour WFC with equal tile weights and symmetric adjacency rules.
use super::SeededRng;
use std::collections::BTreeSet;

pub struct WfcGenerator {
    width: usize,
    allowed: Vec<u64>,
    cells: Vec<u64>,
}

impl WfcGenerator {
    pub fn new(width: usize, height: usize, tiles: usize) -> Result<Self, &'static str> {
        let size = width
            .checked_mul(height)
            .filter(|n| (1..=262_144).contains(n))
            .ok_or("WFC needs 1..262144 cells")?;
        if !(1..=64).contains(&tiles) {
            return Err("WFC needs 1..64 tiles");
        }
        let all = u64::MAX >> (64 - tiles);
        Ok(Self {
            width,
            allowed: vec![all; tiles],
            cells: vec![all; size],
        })
    }

    pub fn forbid(&mut self, a: usize, b: usize) -> Result<(), &'static str> {
        if a.max(b) >= self.allowed.len() {
            return Err("WFC tile out of range");
        }
        self.allowed[a] &= !(1 << b);
        self.allowed[b] &= !(1 << a);
        Ok(())
    }

    pub fn pin(&mut self, x: usize, y: usize, tile: usize) -> Result<(), &'static str> {
        if x >= self.width || y >= self.cells.len() / self.width || tile >= self.allowed.len() {
            return Err("invalid WFC pin");
        }
        self.cells[y * self.width + x] = 1 << tile;
        Ok(())
    }

    pub fn generate(&self, seed: u64) -> Result<Vec<i64>, &'static str> {
        let mut rng = SeededRng::new(seed);
        let size = self.cells.len();
        let mut wave = Wave {
            masks: self.cells.clone(),
            ties: (0..size).map(|_| rng.next_u64()).collect(),
            open: BTreeSet::new(),
            pending: (0..size).collect(),
            queued: vec![true; size],
        };
        // Include every cell in the initial propagation, even on a fully
        // pinned board or with just one tile. Both can still be impossible.
        for i in 0..size {
            wave.rank(i);
        }
        loop {
            while let Some(i) = wave.pending.pop() {
                wave.queued[i] = false;
                let mut mask = wave.masks[i];
                let mut possible = 0;
                while mask != 0 {
                    possible |= self.allowed[mask.trailing_zeros() as usize];
                    mask &= mask - 1;
                }
                if i >= self.width {
                    wave.restrict(i - self.width, possible)?;
                }
                if i + self.width < size {
                    wave.restrict(i + self.width, possible)?;
                }
                if i % self.width > 0 {
                    wave.restrict(i - 1, possible)?;
                }
                if i % self.width + 1 < self.width {
                    wave.restrict(i + 1, possible)?;
                }
            }
            let Some(&(count, _, i)) = wave.open.first() else {
                break;
            };
            let mut mask = wave.masks[i];
            for _ in 0..rng.below(count as u64) {
                mask &= mask - 1;
            }
            wave.restrict(i, 1 << mask.trailing_zeros())?;
        }
        Ok(wave
            .masks
            .into_iter()
            .map(|m| m.trailing_zeros() as i64)
            .collect())
    }
}

struct Wave {
    masks: Vec<u64>,
    ties: Vec<u64>,
    // Equal weights imply entropy = log(number of choices). Random tie
    // breakers are fixed per cell so this index holds at most one entry each.
    open: BTreeSet<(u32, u64, usize)>,
    pending: Vec<usize>,
    queued: Vec<bool>,
}

impl Wave {
    fn rank(&mut self, i: usize) {
        let count = self.masks[i].count_ones();
        if count > 1 {
            self.open.insert((count, self.ties[i], i));
        }
    }

    fn restrict(&mut self, i: usize, allowed: u64) -> Result<(), &'static str> {
        let old = self.masks[i];
        let new = old & allowed;
        if new == 0 {
            return Err("WFC contradiction: a cell has no legal tile");
        }
        if new != old {
            self.open.remove(&(old.count_ones(), self.ties[i], i));
            self.masks[i] = new;
            self.rank(i);
            if !self.queued[i] {
                self.pending.push(i);
                self.queued[i] = true;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_propagation_and_contradictions() {
        let mut gen_grid = WfcGenerator::new(16, 7, 2).unwrap();
        gen_grid.forbid(0, 0).unwrap();
        gen_grid.forbid(1, 1).unwrap();
        gen_grid.pin(0, 0, 1).unwrap();
        let grid = gen_grid.generate(77).unwrap();
        for (i, tile) in grid.iter().enumerate() {
            assert_eq!(*tile, (1 - (i / 16 + i % 16) % 2) as i64);
        }
        gen_grid.pin(15, 6, 1).unwrap();
        assert!(gen_grid.generate(77).is_err());
        let mut one = WfcGenerator::new(1, 2, 1).unwrap();
        one.forbid(0, 0).unwrap();
        assert!(one.generate(0).is_err());
    }

    #[test]
    fn deterministic_collapse_respects_four_neighbours() {
        assert!(WfcGenerator::new(usize::MAX, 2, 1).is_err());
        let mut rules = WfcGenerator::new(11, 9, 64).unwrap();
        rules.pin(10, 8, 63).unwrap();
        for i in 0..64 {
            rules.forbid(i, i).unwrap();
        }
        let cells = rules.generate(121).unwrap();
        assert_eq!(cells, rules.generate(121).unwrap());
        assert_ne!(cells, rules.generate(122).unwrap());
        assert_eq!(cells[98], 63);
        for i in 0..cells.len() {
            if i % 11 != 0 {
                assert_ne!(cells[i], cells[i - 1]);
            }
            if i >= 11 {
                assert_ne!(cells[i], cells[i - 11]);
            }
        }
    }
}
