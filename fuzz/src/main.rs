//! Budgeted, process-isolated compiler and asset QA. No platform fuzzing SDK.
mod corpus;
use velo_fuzz::{differential, programs, run};
mod targets;
use clap::{Parser, ValueEnum};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
enum Target {
    Frontend,
    Sema,
    Opt,
    Wasm,
    Gpu,
    Ext,
}
const TARGETS: [Target; 6] = [
    Target::Frontend,
    Target::Sema,
    Target::Opt,
    Target::Wasm,
    Target::Gpu,
    Target::Ext,
];
impl Target {
    fn label(self) -> &'static str {
        match self {
            Self::Frontend => "frontend",
            Self::Sema => "sema",
            Self::Opt => "opt",
            Self::Wasm => "wasm",
            Self::Gpu => "gpu",
            Self::Ext => "ext",
        }
    }
}
#[derive(Parser)]
struct Args {
    #[arg(long, default_value_t = 300)]
    steps: usize,
    #[arg(long)]
    seconds: Option<u64>,
    #[arg(long, default_value_t = 43)]
    seed: u64,
    #[arg(long)]
    target: Option<Target>,
    #[arg(long, default_value_t = 5000)]
    timeout_ms: u64,
    #[arg(long)]
    replay: Option<PathBuf>,
    #[arg(long)]
    velo: Option<PathBuf>,
    #[arg(long)]
    differential: bool,
    #[arg(long, default_value_t = 128)]
    cases: usize,
    #[arg(long, default_value_t = 2)]
    jobs: usize,
    #[arg(long)]
    self_compiler: Option<PathBuf>,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long, hide = true)]
    worker: Option<Target>,
    #[arg(long, hide = true)]
    run_wasm: Option<PathBuf>,
}
fn compiler(args: &Args) -> Result<PathBuf> {
    let path = args.velo.clone().unwrap_or(
        std::env::current_exe()?.with_file_name(format!("velo{}", std::env::consts::EXE_SUFFIX)),
    );
    path.canonicalize()
        .map_err(|e| format!("{path:?}: {e}. Build velo-cli or use --velo").into())
}
fn cycles(args: &Args, dir: &Path, timeout: Duration) -> Result<()> {
    let velo = compiler(args)?;
    fs::write(dir.join("main.vl"), "include \"a.vlh\"\n")?;
    fs::write(dir.join("a.vlh"), "include \"b.vlh\"\n")?;
    fs::write(dir.join("b.vlh"), "include \"a.vlh\"\n")?;
    for _ in 0..2 {
        let r = run(Command::new(&velo).args(["check", "main.vl"]), dir, timeout)?;
        if r.code != Some(1)
            || !(r.stderr.contains("Include cycle") || r.stderr.contains("循环包含"))
            || r.stderr.matches(" -> ").count() < 2
            || r.stderr.contains("panicked")
        {
            return Err(format!("missing cycle diagnostic: {:?} {}", r.code, r.stderr).into());
        }
    }
    println!("sema includes: cold + cached cycle diagnosed");
    Ok(())
}

fn exercise(target: Target, input: &[u8], dir: &Path, timeout: Duration) -> Result<String> {
    fs::write(dir.join("input"), input)?;
    let out = run(
        Command::new(std::env::current_exe()?).args(["--worker", target.label()]),
        dir,
        timeout,
    )?;
    if out.code != Some(0)
        || out.stderr.contains("panicked")
        || out.stderr.contains("stack overflow")
    {
        return Err(format!("worker exit {:?}: {}", out.code, out.stderr).into());
    }
    let sig = String::from_utf8(out.stdout)?;
    if sig.trim().is_empty() {
        return Err("worker failed to report coverage".into());
    }
    Ok(sig)
}
fn replay(path: &Path, target: Option<Target>, dir: &Path, timeout: Duration) -> Result<usize> {
    if path.is_dir() {
        let mut count = 0;
        for file in fs::read_dir(path)? {
            count += replay(&file?.path(), target, dir, timeout)?;
        }
        return Ok(count);
    }
    let name = path.file_name().unwrap().to_string_lossy();
    let inferred = TARGETS.into_iter().find(|t| {
        name.starts_with(&format!("{}-", t.label()))
            || path
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|p| p == t.label())
    });
    if let Some(t) = inferred.or(target) {
        if target.is_none_or(|filter| filter == t) {
            println!(
                "{}: {}",
                path.display(),
                exercise(t, &fs::read(path)?, dir, timeout)?.trim()
            );
            return Ok(1);
        }
    }
    Ok(0)
}
fn fuzz(args: &Args) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("regressions");
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let timeout = Duration::from_millis(args.timeout_ms);
    if let Some(path) = &args.replay {
        let n = replay(path, args.target, dir, timeout)?;
        if n == 0 {
            return Err("no matching regression, supply --target for arbitrary files".into());
        }
        println!("replay: {n} passed");
        return Ok(());
    }
    let targets = args
        .target
        .as_ref()
        .map(std::slice::from_ref)
        .unwrap_or(&TARGETS);
    let mut bank = BTreeMap::new();
    for &t in targets {
        bank.insert(t, corpus::seeds(t, dir)?);
    }
    let mut seen = BTreeSet::new();
    let mut stats = BTreeMap::new();
    let mut rng = fastrand::Rng::with_seed(args.seed);
    let mut failures = 0;
    let until = args.seconds.map(Duration::from_secs);
    let start = Instant::now();
    if targets.contains(&Target::Sema) {
        cycles(args, dir, timeout.min(until.unwrap_or(timeout)))?;
    }
    for step in 0..args.steps {
        let left = until.map_or(timeout, |d| d.saturating_sub(start.elapsed()));
        if left.is_zero() {
            break;
        }
        let t = targets[step % targets.len()];
        let round = step / targets.len();
        let (original, corpus) = bank.get_mut(&t).unwrap();
        let mut sample = if round < *original {
            corpus[round].clone()
        } else {
            corpus[rng.usize(..corpus.len())].clone()
        };
        if round >= *original {
            corpus::mutate(t, &mut sample, &mut rng, round);
        }
        match exercise(t, &sample, dir, timeout.min(left)) {
            Ok(sig) => {
                let (tested, accepted, novel) = stats.entry(t).or_insert((0, 0, 0));
                *tested += 1;
                if sig.starts_with("ok ") {
                    *accepted += 1
                }
                if seen.insert((t, sig)) {
                    *novel += 1;
                    if round >= *original && corpus.len() < 512 {
                        corpus.push(sample)
                    }
                }
            }
            Err(e) => {
                if left < timeout && e.to_string().starts_with("timeout") {
                    break;
                }
                let path = root.join(format!(
                    "{}-{}-{step}.{}",
                    t.label(),
                    args.seed,
                    if t == Target::Ext || std::str::from_utf8(&sample).is_err() {
                        "bin"
                    } else {
                        "vl"
                    }
                ));
                fs::create_dir_all(&root)?;
                fs::write(&path, &sample)?;
                eprintln!("{}: {e}", path.display());
                failures += 1;
                if failures >= 10 {
                    break;
                }
            }
        }
    }
    for (t, (tested, accepted, novel)) in stats {
        println!(
            "{} cases={tested} ok={accepted} diagnostic={} signatures={novel}",
            t.label(),
            tested - accepted
        )
    }
    println!(
        "seed={} elapsed={:.2}s failures={failures}",
        args.seed,
        start.elapsed().as_secs_f64()
    );
    if failures != 0 {
        return Err("replay saved failures after fixing the underlying defect".into());
    }
    Ok(())
}
fn main() -> Result<()> {
    let args = Args::parse();
    if let Some(t) = args.worker {
        let input = fs::read("input")?;
        println!("{}", targets::check(t, &input)?);
        return Ok(());
    }
    if let Some(wasm) = args.run_wasm {
        use std::io::Write;
        let result = differential::wasm(&wasm)?;
        std::io::stdout().write_all(&result.stdout)?;
        eprint!("{}", result.stderr);
        std::process::exit(result.code.unwrap_or(1));
    }
    if args.differential {
        let velo = compiler(&args)?;
        let bootstrap = args
            .self_compiler
            .unwrap_or_else(|| {
                Path::new("dist/stage2").join(format!("velo_self{}", std::env::consts::EXE_SUFFIX))
            })
            .canonicalize()?;
        let root = args.out.unwrap_or_else(|| {
            PathBuf::from(format!("target/qa43-{}-{}", args.seed, std::process::id()))
        });
        let worker = std::env::current_exe()?;
        let suite = differential::Suite {
            velo: &velo,
            bootstrap: &bootstrap,
            timeout: Duration::from_millis(args.timeout_ms),
            wasm_worker: Some(&worker),
        };
        println!("seed {}", args.seed);
        return suite.compare(&programs::generate(args.seed, args.cases), &root, args.jobs);
    }
    fuzz(&args)
}
