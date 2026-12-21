//! Shared input specifications. No dependence on the host's RNG, word size or locale.
use std::io::{self, Write};

pub const SEED: u64 = 0x5645_4c4f_0000_0017;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Hld,
    Matrix,
    Sort,
    Sieve,
    Json,
    Ray,
}

impl Case {
    pub const ALL: [Case; 6] = [
        Self::Hld,
        Self::Matrix,
        Self::Sort,
        Self::Sieve,
        Self::Json,
        Self::Ray,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hld => "hld",
            Self::Matrix => "matrix",
            Self::Sort => "sort",
            Self::Sieve => "sieve",
            Self::Json => "json",
            Self::Ray => "ray",
        }
    }

    pub fn generate(self, mut w: impl Write, small: bool) -> io::Result<()> {
        // SplitMix64. Each dataset is independent of the selection and execution order.
        let mut state = SEED;
        let mut next = |bound: u64| {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            (z ^ (z >> 31)) % bound
        };
        match self {
            Self::Hld => {
                let n = if small { 512 } else { 100_000 };
                writeln!(w, "{n} {n}")?;
                for i in 1..=n {
                    write!(w, "{}{}", next(1000), if i == n { '\n' } else { ' ' })?;
                }
                for i in 2..=n {
                    writeln!(w, "{} {i}", 1 + next(i - 1))?;
                }
                for _ in 0..n {
                    let op = next(4) + 1;
                    write!(w, "{op} {}", 1 + next(n))?;
                    if op <= 2 {
                        write!(w, " {}", 1 + next(n))?;
                    }
                    if op % 2 == 1 {
                        write!(w, " {}", next(201) as i64 - 100)?;
                    }
                    writeln!(w)?;
                }
            }
            Self::Matrix => {
                let n = if small { 32 } else { 512 };
                writeln!(w, "{n}")?;
                for _ in 0..2 * n {
                    for i in 1..=n {
                        write!(
                            w,
                            "{}{}",
                            next(17) as i64 - 8,
                            if i == n { '\n' } else { ' ' }
                        )?;
                    }
                }
            }
            Self::Sort => {
                let n = if small { 8192 } else { 2_000_000 };
                writeln!(w, "{n}")?;
                for i in 1..=n {
                    write!(
                        w,
                        "{}{}",
                        next(1_000_000_000),
                        if i % 32 == 0 { '\n' } else { ' ' }
                    )?;
                }
            }
            Self::Sieve => writeln!(w, "{}", if small { 100_000 } else { 20_000_000 })?,
            Self::Json => {
                let bytes = if small { 65_536 } else { 10 * 1024 * 1024 };
                const ROW: usize = b"{\"key\":\"g0000\",\"value\":10000},\n".len();
                // "[\n" + fixed-width rows minus one comma + "]\n".
                let rows = (bytes - 3) / ROW;
                w.write_all(b"[\n")?;
                for i in 0..rows {
                    let key = next(1024);
                    let value = 10_000 + next(90_000);
                    let comma = if i + 1 == rows { "" } else { "," };
                    writeln!(w, "{{\"key\":\"g{key:04}\",\"value\":{value}}}{comma}")?;
                }
                write!(w, "]")?;
                for _ in 0..(bytes - 3) % ROW {
                    write!(w, " ")?;
                }
                writeln!(w)?;
            }
            Self::Ray => writeln!(w, "{}", if small { "48 32 2 42" } else { "320 180 8 42" })?,
        }
        w.flush()
    }
}
