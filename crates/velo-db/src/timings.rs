use crate::Fingerprint;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt::{self, Write},
    sync::Mutex,
    time::{Duration, Instant},
};

/// The concrete symbol is also the unit of reuse for monomorphized functions.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DependencyGraph {
    pub edges: BTreeMap<String, std::collections::BTreeSet<String>>,
    pub fingerprints: BTreeMap<String, Fingerprint>,
    pub interfaces: BTreeMap<String, Fingerprint>,
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub hits: usize,
    pub misses: usize,
    pub elapsed: Duration,
    pub rebuilt: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Timings {
    pub queries: BTreeMap<&'static str, Counts>,
    pub write_errors: usize,
}

impl fmt::Display for Timings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Velo query timings   time (ms)    hits  misses  hit rate"
        )?;
        for name in [
            "source_text",
            "parse_file",
            "stdlib.vlib",
            "file_symbols",
            "header_interface",
            "typecheck_fn",
            "lower_ir",
            "optimize_local",
            "inline",
            "optimize_ir",
            "codegen_unit",
            "link_and_publish",
        ] {
            let Some(c) = self.queries.get(name) else {
                continue;
            };
            let total = c.hits + c.misses;
            if total == 0 {
                writeln!(
                    f,
                    "{name:<20} {:>9.3}       -       -         -",
                    c.elapsed.as_secs_f64() * 1000.
                )?;
                continue;
            }
            let rate = 100. * c.hits as f64 / total.max(1) as f64;
            let elapsed = if matches!(name, "optimize_local" | "inline") {
                "-".to_owned() // included in optimize_ir
            } else {
                format!("{:.3}", c.elapsed.as_secs_f64() * 1000.)
            };
            writeln!(
                f,
                "{name:<20} {elapsed:>9} {:>7} {:>7} {:>8.1}%",
                c.hits, c.misses, rate
            )?;
            if !c.rebuilt.is_empty() {
                let mut names = c.rebuilt.join(", ");
                if c.misses > c.rebuilt.len() {
                    write!(names, ", … (+{})", c.misses - c.rebuilt.len())?;
                }
                writeln!(f, "  rebuilt {names}")?;
            }
        }
        if self.write_errors > 0 {
            writeln!(f, "  cache writes skipped: {}", self.write_errors)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Recorder(Mutex<Timings>);

impl Recorder {
    pub(crate) fn snapshot(&self) -> Timings {
        self.0.lock().unwrap().clone()
    }
    pub(crate) fn failed_write(&self) {
        self.0.lock().unwrap().write_errors += 1;
    }
    pub(crate) fn elapsed(&self, stage: &'static str, start: Instant) {
        self.0
            .lock()
            .unwrap()
            .queries
            .entry(stage)
            .or_default()
            .elapsed += start.elapsed();
    }
    pub(crate) fn count(&self, stage: &'static str, name: &str, hit: bool) {
        let mut summary = self.0.lock().unwrap();
        let entry = summary.queries.entry(stage).or_default();
        if hit {
            entry.hits += 1;
        } else {
            entry.misses += 1;
            if !name.is_empty() && entry.rebuilt.len() < 16 {
                entry.rebuilt.push(name.to_owned());
            }
        }
    }
}
