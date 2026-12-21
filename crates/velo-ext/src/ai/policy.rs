use super::SeededRng;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

pub struct QLearningAgent {
    actions: usize,
    alpha: f64,
    gamma: f64,
    epsilon: f64,
    rng: SeededRng,
    table: Vec<f64>,
}

impl QLearningAgent {
    pub fn new(
        states: usize,
        actions: usize,
        alpha: f64,
        gamma: f64,
        epsilon: f64,
        seed: u64,
    ) -> Result<Self, &'static str> {
        let size = states
            .checked_mul(actions)
            .filter(|n| (1..=4_194_304).contains(n))
            .ok_or("Q table needs 1..4194304 entries")?;
        if ![alpha, gamma, epsilon]
            .iter()
            .all(|n| (0.0..=1.0).contains(n))
        {
            return Err("alpha, gamma and epsilon must be in [0, 1]");
        }
        Ok(Self {
            actions,
            alpha,
            gamma,
            epsilon,
            rng: SeededRng::new(seed),
            table: vec![0.; size],
        })
    }

    fn row(&self, state: usize) -> Result<&[f64], &'static str> {
        self.table
            .chunks_exact(self.actions)
            .nth(state)
            .ok_or("state out of bounds")
    }

    pub fn q_value(&self, state: usize, action: usize) -> Result<f64, &'static str> {
        self.row(state)?
            .get(action)
            .copied()
            .ok_or("action out of bounds")
    }

    pub fn best_action(&self, state: usize) -> Result<usize, &'static str> {
        let row = self.row(state)?;
        let mut best = 0;
        for i in 1..row.len() {
            if row[i] > row[best] {
                best = i;
            }
        }
        Ok(best)
    }

    pub fn choose_action(&mut self, state: usize) -> Result<usize, &'static str> {
        self.row(state)?;
        if self.rng.random() < self.epsilon {
            Ok(self.rng.below(self.actions as u64) as usize)
        } else {
            self.best_action(state)
        }
    }

    /// A terminal transition has no successor and never bootstraps the reward.
    pub fn train(
        &mut self,
        state: usize,
        action: usize,
        reward: f64,
        next: Option<usize>,
    ) -> Result<f64, &'static str> {
        let previous = self.q_value(state, action)?;
        let target = match next {
            Some(s) => reward + self.gamma * self.q_value(s, self.best_action(s)?)?,
            None => reward,
        };
        let value = (1.0 - self.alpha) * previous + self.alpha * target;
        if !value.is_finite() {
            return Err("non-finite Q value");
        }
        self.table[state * self.actions + action] = value;
        Ok(value)
    }

    const MAGIC: [u8; 8] = *b"VeloQ001";

    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.write_to(BufWriter::new(File::create(path)?))
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        Self::read_from(BufReader::new(File::open(path)?))
    }

    fn write_to(&self, mut out: impl Write) -> io::Result<()> {
        out.write_all(&Self::MAGIC)?;
        for word in [
            (self.table.len() / self.actions) as u64,
            self.actions as u64,
            self.alpha.to_bits(),
            self.gamma.to_bits(),
            self.epsilon.to_bits(),
            self.rng.0,
        ] {
            out.write_all(&word.to_le_bytes())?;
        }
        for q in &self.table {
            out.write_all(&q.to_le_bytes())?;
        }
        out.flush()
    }

    fn read_from(mut input: impl Read) -> io::Result<Self> {
        let bad = |msg| io::Error::new(io::ErrorKind::InvalidData, msg);
        let mut buf = [0; 8];
        input.read_exact(&mut buf)?;
        if buf != Self::MAGIC {
            return Err(bad("unknown Q policy version"));
        }
        let mut word = || -> io::Result<u64> {
            input.read_exact(&mut buf)?;
            Ok(u64::from_le_bytes(buf))
        };
        let mut result = Self::new(
            usize::try_from(word()?).map_err(|_| bad("invalid state count"))?,
            usize::try_from(word()?).map_err(|_| bad("invalid action count"))?,
            f64::from_bits(word()?),
            f64::from_bits(word()?),
            f64::from_bits(word()?),
            word()?,
        )
        .map_err(bad)?;
        for q in &mut result.table {
            *q = f64::from_bits(word()?);
            if !q.is_finite() {
                return Err(bad("non-finite Q value"));
            }
        }
        if input.read(&mut [0])? != 0 {
            return Err(bad("unexpected data after Q table"));
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn train_and_resume_including_exploration() {
        let mut q = QLearningAgent::new(3, 2, 0.5, 0.9, 0.7, 17).unwrap();
        assert_eq!(q.train(2, 1, 10., None), Ok(5.));
        assert_eq!(q.train(1, 0, -1., Some(2)), Ok(1.75));
        assert!(q.train(1, 0, f64::INFINITY, None).is_err());
        assert!(q.train(1, 2, 10., None).is_err());
        assert!(q.train(1, 0, 10., Some(usize::MAX)).is_err());
        assert_eq!(q.q_value(1, 0), Ok(1.75));
        q.choose_action(0).unwrap();
        let mut bytes = Vec::new();
        q.write_to(&mut bytes).unwrap();
        let mut loaded = QLearningAgent::read_from(&bytes[..]).unwrap();
        assert_eq!(loaded.table, q.table);
        for _ in 0..64 {
            assert_eq!(loaded.choose_action(2), q.choose_action(2));
        }
        for i in 0..bytes.len() {
            assert!(QLearningAgent::read_from(&bytes[..i]).is_err());
        }
        bytes.push(0);
        assert!(QLearningAgent::read_from(&bytes[..]).is_err());
        bytes[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(QLearningAgent::read_from(&bytes[..]).is_err());
    }
}
