//! Isolated local performance laboratory. External references are opt-in only.
#[path = "../../../benchmarks/suite/generate.rs"]
mod generate;
mod md5;
mod references;
mod report;
use generate::Case;
use std::{env, process::Command, time::Instant};
use std::{
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Options {
    /// 同时构建并实测 suite 中的 .cpp 和 .py 独立对照
    #[arg(long, conflicts_with = "generate_only")]
    compare_cpp: bool,
    /// 使用小输入、一次预热和两次实测，不覆盖正式报告
    #[arg(long)]
    quick: bool,
    /// 只生成确定性输入，无需外部工具
    #[arg(long)]
    generate_only: bool,
    /// 仅运行指定用例
    #[arg(long="case",value_parser=["hld","matrix","sort","sieve","json","ray"])]
    selected: Option<String>,
    /// 含有 suite/ 的基准库，默认先找当前目录的 benchmarks，再找安装目录
    #[arg(long)]
    root: Option<PathBuf>,
}

fn benchmark_root(requested: Option<&Path>, cwd: &Path, binary: Option<&Path>) -> PathBuf {
    if let Some(path) = requested {
        return cwd.join(path);
    }
    let local = cwd.join("benchmarks");
    if !local.join("suite").exists() {
        if let Some(dir) = binary.and_then(Path::parent) {
            let installed = dir.join("benchmarks");
            if installed.join("suite/outputs.md5").is_file() {
                return installed;
            }
        }
    }
    local
}

fn input(case: Case, small: bool, dir: &Path) -> Result<PathBuf, String> {
    let path = dir.join(format!("{}.in", case.name()));
    let file = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    case.generate(BufWriter::new(file), small)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

struct Variant {
    name: &'static str,
    command: Command,
    samples: Vec<u128>,
}
impl Variant {
    fn new(name: &'static str, command: Command) -> Self {
        Self {
            name,
            command,
            samples: vec![],
        }
    }
}

fn compiled(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{cmd:?} {}\n{}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

fn prepare(
    suite: &Path,
    dir: &Path,
    tools: Option<&references::Tools>,
    case: Case,
) -> Result<Vec<Variant>, String> {
    let source = suite.join(case.name()).with_extension("vl");
    let cli = env::current_exe().map_err(|e| e.to_string())?;
    let mut versions = Vec::new();
    for (name, flags) in [
        ("O0", &["-O0"][..]),
        ("O3", &["-O3", "--lto", "-C", "target-cpu=native"][..]),
    ] {
        let bin = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
        compiled(
            Command::new(&cli)
                .arg("build")
                .arg(&source)
                .args(flags)
                .arg("--emit-asm")
                .arg("-o")
                .arg(&bin),
        )?;
        versions.push(Variant::new(name, Command::new(bin)));
    }
    if let Some(tools) = tools {
        versions.extend(tools.prepare(suite, dir, case)?);
    }
    Ok(versions)
}

#[derive(Default)]
struct Expected {
    bytes: Vec<u8>,
    digest: String,
}
impl Expected {
    fn check(&mut self, output: Vec<u8>) -> Result<(), String> {
        if output.iter().all(u8::is_ascii_whitespace) {
            return Err("empty stdout".into());
        }
        let digest = md5::digest(&output);
        if self.bytes.is_empty() {
            self.bytes = output;
            self.digest = digest;
        } else if self.digest != digest || self.bytes != output {
            let offset = self
                .bytes
                .iter()
                .zip(&output)
                .position(|(a, b)| a != b)
                .unwrap_or(self.bytes.len().min(output.len()));
            return Err(format!(
                "stdout MD5 mismatch at byte {offset}: expected {}, got {digest}",
                self.digest
            ));
        }
        Ok(())
    }
}

struct Measurement {
    case: Case,
    versions: Vec<Variant>,
    input_hash: String,
    output_hash: String,
}

fn measure(
    case: Case,
    golden: &str,
    path: &Path,
    mut versions: Vec<Variant>,
    warmup: usize,
    runs: usize,
) -> Result<Measurement, String> {
    let mut expected = Expected::default();
    let input_hash = md5::digest(&fs::read(path).map_err(|e| e.to_string())?);
    let count = versions.len();
    for round in 0..warmup + runs {
        let warm = round < warmup;
        let (stage, number, total) = if warm {
            ("warmup", round + 1, warmup)
        } else {
            ("sample", round + 1 - warmup, runs)
        };
        for step in 0..count {
            let version = &mut versions[(round + step) % count];
            let label = format!("{} {} {stage} {number}/{total}", case.name(), version.name);
            let file = File::open(path).map_err(|e| format!("{label}: {e}"))?;
            version.command.stdin(file);
            let start = Instant::now();
            let result = version
                .command
                .output()
                .map_err(|e| format!("{label}: {e}"))?;
            let elapsed = start.elapsed().as_nanos();
            if !result.status.success() {
                return Err(format!(
                    "{label}: {} {}",
                    result.status,
                    String::from_utf8_lossy(&result.stderr)
                ));
            }
            if let Err(e) = expected.check(result.stdout) {
                return Err(format!("{label}: {e}"));
            }
            if expected.digest != golden {
                return Err(format!(
                    "{label}: stdout MD5 mismatch: expected {golden}, got {}",
                    expected.digest
                ));
            }
            if !warm {
                version.samples.push(elapsed);
            }
        }
        println!(
            "{} {stage} {number}/{total}  MD5 {}",
            case.name(),
            expected.digest
        );
    }
    Ok(Measurement {
        case,
        versions,
        input_hash,
        output_hash: expected.digest,
    })
}

pub fn run(options: &Options) -> Result<(), String> {
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    let root = benchmark_root(
        options.root.as_deref(),
        &cwd,
        env::current_exe().ok().as_deref(),
    );
    // GCC on Windows cannot consume verbatim paths returned by canonicalize().
    let root = std::path::absolute(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let suite = root.join("suite");
    let base = cwd.join("target/velo-bench");
    let (warmup, runs) = if options.quick { (1, 2) } else { (3, 10) };
    let work = base.join(if options.quick { "quick" } else { "full" });
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let tools = options
        .compare_cpp
        .then(references::Tools::detect)
        .transpose()?;
    if let Some(t) = &tools {
        println!("{}", t.versions.join("\n"));
    }
    let mut data = Vec::new();
    for case in Case::ALL {
        if options
            .selected
            .as_deref()
            .is_some_and(|x| x != case.name())
        {
            continue;
        }
        let path = input(case, options.quick, &work)?;
        if options.generate_only {
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            println!("{} {} {}", path.display(), bytes.len(), md5::digest(&bytes));
            continue;
        }
        println!("Building {}", case.name());
        let dir = work.join(case.name());
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let versions = prepare(&suite, &dir, tools.as_ref(), case)?;
        let sums = fs::read_to_string(suite.join("outputs.md5"))
            .map_err(|e| format!("outputs.md5: {e}"))?;
        let golden = sums
            .lines()
            .find_map(|line| {
                let mut fields = line.split_whitespace();
                if fields.next() != Some(case.name()) {
                    return None;
                }
                fields.nth(usize::from(!options.quick))
            })
            .ok_or_else(|| format!("{} missing from outputs.md5", case.name()))?;
        data.push(measure(case, golden, &path, versions, warmup, runs)?);
    }
    if !options.generate_only {
        let official = options.compare_cpp && options.selected.is_none() && !options.quick;
        let report = if official {
            root.join("V5_BENCHMARK_REPORT.md")
        } else {
            work.join("report.md")
        };
        report::write(&report, &data, tools.as_ref(), warmup, runs, options.quick)?;
        println!("Report {}", report.display());
    }
    Ok(())
}

#[test]
fn whitespace_and_crlf_are_not_normalized() {
    let mut reference = Expected::default();
    assert!(reference.check(b"\n".to_vec()).is_err());
    reference.check(b"41\n".to_vec()).unwrap();
    assert!(
        reference
            .check(b"41\r\n".to_vec())
            .unwrap_err()
            .contains("byte 2")
    );
    assert!(
        reference
            .check(b"41".to_vec())
            .unwrap_err()
            .contains("byte 2")
    );
    reference.check(b"41\n".to_vec()).unwrap();
}
