//! Deterministic game AI and procedural generation. All state is per instance.
mod noise;
mod policy;
mod wfc;

pub use noise::{PerlinNoise, SimplexNoise};
pub use policy::QLearningAgent;
use std::collections::BTreeMap;
pub use wfc::WfcGenerator;

pub struct Fsm {
    state: String,
    edges: BTreeMap<String, BTreeMap<String, String>>,
}

impl Fsm {
    pub fn new(initial: &str) -> Self {
        Self {
            state: initial.into(),
            edges: BTreeMap::new(),
        }
    }

    pub fn on(&mut self, source: &str, event: &str, target: &str) {
        self.edges
            .entry(source.into())
            .or_default()
            .insert(event.into(), target.into());
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    pub fn send(&mut self, event: &str) -> &str {
        if let Some(next) = self
            .edges
            .get(&self.state)
            .and_then(|edges| edges.get(event))
        {
            self.state.clone_from(next);
        }
        self.state()
    }
}

/// SplitMix64. Its single word of state also makes checkpoints reproducible.
#[derive(Clone)]
pub struct SeededRng(u64);

impl SeededRng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    pub fn random(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn below(&mut self, bound: u64) -> u64 {
        // Discard the incomplete residue class for non-power-of-two bounds.
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let x = self.next_u64();
            if x >= threshold {
                return x % bound;
            }
        }
    }

    pub fn range(&mut self, low: i64, high: i64) -> Result<i64, &'static str> {
        if low >= high {
            return Err("random range must be nonempty");
        }
        Ok(low.wrapping_add(self.below(high.wrapping_sub(low) as u64) as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_stream_and_signed_ranges() {
        let mut rng = SeededRng::new(0);
        assert_eq!(rng.next_u64(), 0xe220a8397b1dcdaf);
        assert_eq!(rng.next_u64(), 0x6e789e6aa1b965f4);
        assert!(rng.range(1, 1).is_err());
        for _ in 0..1000 {
            assert!((0.0..1.0).contains(&rng.random()));
            assert!(rng.range(i64::MIN, i64::MAX).unwrap() < i64::MAX);
            assert_eq!(rng.range(-2, -1), Ok(-2));
        }
    }
}
