mod input;
#[path = "../../../crates/velo-cli/src/bench/md5.rs"]
mod md5;
mod meter;
#[cfg(test)]
mod verification;
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

const LANES: [&str; 4] = ["velo", "cpp", "tuned", "python"];
fn source(name: &str, lane: &str) -> String {
    let file = match lane {
        "velo" => return format!("benchmarks/v4_arena/{name}.vl"),
        "cpp" => format!("{name}.cpp"),
        "tuned" => format!("{name}_fast.cpp"),
        "python" => format!("{name}.py"),
        _ => unreachable!(),
    };
    format!("benchmarks/suite/v4_arena/{file}")
}

fn binary(dir: &Path, name: &str, lane: &str) -> PathBuf {
    dir.join(format!("{name}-{lane}"))
        .with_extension(env::consts::EXE_EXTENSION)
}

fn checked(cmd: &mut Command) {
    let output = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    if !output.status.success() {
        panic!(
            "{cmd:?}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

const CXX_FLAGS: [&str; 2] = ["-std=c++17", "-O3"];
fn build(dir: &Path, velo: &str, cxx: Option<&str>, name: &str) {
    checked(
        Command::new(velo)
            .args([
                "build",
                &source(name, "velo"),
                "--fast",
                "--emit-asm",
                "--emit-ir",
                "--emit-clif",
                "-o",
            ])
            .arg(binary(dir, name, "velo")),
    );
    if name == "graph" {
        let path = binary(dir, name, "velo");
        let asm = fs::read_to_string(path.with_extension("s")).unwrap();
        let ir = fs::read_to_string(path.with_extension("after.ir")).unwrap();
        assert!(!asm.contains("velo_arc_retain") && !asm.contains("velo_arc_release"));
        assert!(!ir.contains(" = retain ") && !ir.contains(" = release "));
    }
    if let Some(cc) = cxx {
        for lane in ["cpp", "tuned"] {
            let mut cmd = Command::new(cc);
            cmd.args(CXX_FLAGS);
            if lane == "tuned" {
                cmd.arg("-march=native");
            }
            checked(
                cmd.arg(source(name, lane))
                    .arg("-o")
                    .arg(binary(dir, name, lane)),
            );
        }
    }
}

fn run(dir: &Path, name: &str, lane: &str, python: Option<&str>) -> (Vec<u8>, f64, u64) {
    let mut cmd = if lane == "python" {
        let mut cmd = Command::new(python.unwrap());
        cmd.arg(source(name, lane));
        cmd
    } else {
        Command::new(binary(dir, name, lane))
    };
    let path = dir.join("stdout.bin");
    cmd.stdin(File::open(dir.join(format!("{name}.in"))).unwrap())
        .stdout(File::create(&path).unwrap());
    let start = Instant::now();
    let mut child = cmd.spawn().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    let peak = meter::wait(&mut child).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let out = fs::read(path).unwrap();
    assert!(
        peak > 0 && !out.is_empty(),
        "{cmd:?} missing output or peak RSS ({peak})"
    );
    (out, elapsed, peak)
}

mod report;
const WARM: usize = 3;
const RUNS: usize = 10;

fn loc(text: &str, cpp: bool) -> usize {
    // Sources in this suite have no block comments, strings spanning
    // lines or generated #line directives. Count braces and includes.
    text.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with(if cpp { "//" } else { "#" }))
        .count()
}
fn files(name: &str, lane: &str, available: bool) -> Value {
    let source = source(name, lane);
    let code = fs::read_to_string(&source).unwrap();
    let cpp = matches!(lane, "cpp" | "tuned");
    let main = loc(&code, cpp);
    let mut lines = main;
    let mut files = json!({source.clone():md5::digest(code.as_bytes())});
    for include in code.lines().filter_map(|line| {
        line.trim()
            .strip_prefix("#include \"")
            .and_then(|s| s.strip_suffix('"'))
    }) {
        let path = format!("benchmarks/suite/v4_arena/{include}");
        let header = fs::read_to_string(&path).unwrap();
        lines += loc(&header, true);
        files[path] = json!(md5::digest(header.as_bytes()));
    }
    json!({"available":available,"source":source,"source_md5":files,"loc":lines,"main_loc":main})
}

fn validate(output: &[u8], raw: &str, hash: &str, name: &str, lane: &str) {
    assert_eq!(md5::digest(output), hash, "{name}/{lane} MD5 mismatch");
    assert_eq!(output, raw.as_bytes(), "{name}/{lane} output mismatch");
}

fn version(exe: &str) -> String {
    let out = Command::new(exe).arg("--version").output().unwrap();
    assert!(out.status.success(), "cannot run {exe}");
    let text = if out.stdout.is_empty() {
        out.stderr
    } else {
        out.stdout
    };
    String::from_utf8_lossy(&text)
        .lines()
        .next()
        .unwrap()
        .to_string()
}

fn measure(dir: &Path, case: &mut Value, python: Option<&str>) {
    let name = case["id"].as_str().unwrap().to_owned();
    let output = case["stdout"].as_str().unwrap().to_owned();
    let hash = case["output_md5"].as_str().unwrap().to_owned();
    let v = &mut case["variants"];
    let lanes: Vec<_> = LANES
        .into_iter()
        .filter(|l| v[*l]["available"] == true)
        .collect();
    let mut values = vec![Vec::new(); lanes.len()];
    for r in 0..(WARM + RUNS) {
        for step in 0..lanes.len() {
            let i = (step + r) % lanes.len();
            let lane = lanes[i];
            let (out, ms, peak) = run(dir, &name, lane, python);
            validate(&out, &output, &hash, &name, lane);
            if r >= WARM {
                values[i].push((ms, peak));
            }
        }
    }
    for (lane, samples) in lanes.iter().zip(values) {
        let a = &mut v[*lane];
        a["samples_ms"] = json!(samples.iter().map(|x| x.0).collect::<Vec<_>>());
        a["samples_peak_bytes"] = json!(samples.iter().map(|x| x.1).collect::<Vec<_>>());
        let mut ms = samples.iter().map(|x| x.0).collect::<Vec<_>>();
        ms.sort_by(f64::total_cmp);
        let peak = samples.iter().map(|x| x.1).max().unwrap();
        a["peak_mb"] = json!(peak as f64 / 1_000_000.);
        a["median_ms"] = json!((ms[RUNS / 2] + ms[(RUNS - 1) / 2]) / 2.);
        a["p95_ms"] = json!(ms[(RUNS * 95).div_ceil(100) - 1]);
        a["verified_runs"] = json!(1 + WARM + RUNS);
        a["output_md5"] = json!(hash);
    }
    let base = v["velo"]["median_ms"].as_f64().unwrap();
    print!("{name}:");
    for lane in lanes {
        let ms = v[lane]["median_ms"].as_f64().unwrap();
        v[lane]["speedup_vs_velo"] = json!(ms / base);
        print!(" {lane}={ms:.3}");
    }
    if let Some(old) = case["baseline_ms"].as_f64() {
        case["optimization_speedup"] = json!(old / base);
    }
    println!();
}

fn save(dir: &Path, data: &Value) {
    fs::write(
        dir.join("results.json"),
        serde_json::to_string_pretty(data).unwrap() + "\n",
    )
    .unwrap();
    fs::write(dir.join("report.md"), report::render(data)).unwrap();
}

fn main() {
    let dir = PathBuf::from(env::var("ARENA_DIR").unwrap());
    fs::create_dir_all(&dir).unwrap();
    let velo = env::var("ARENA_VELO").unwrap();
    let cxx = env::var("ARENA_CXX").ok().filter(|s| !s.is_empty());
    let python = env::var("ARENA_PYTHON").ok().filter(|s| !s.is_empty());
    let mut data: Value = serde_json::from_str(&env::var("ARENA_METADATA").unwrap()).unwrap();
    data["schema_version"] = json!(1);
    data["seed"] = json!(29);
    data["preset_expansion"] = json!("-O3 --lto -C target-cpu=native --unchecked-bounds");
    data["method"] = json!({
        "time":"wall_ms_including_startup_io_exit",
        "peak_mb":"maximum measured peak resident bytes / 1000000",
        "speedup_vs_velo":"variant_median_ms / velo_median_ms",
        "loc":"nonempty non-comment source lines with local headers",
        "check":"exit code, stdout bytes and MD5 before timing and on every run",
        "profile":"profile --mode instrument -O3 -C target-cpu=native --unchecked-bounds"
    });
    data["runs"] = json!(RUNS);
    data["warmups"] = json!(WARM);
    data["compilers"] = json!({"velo":version(&velo),"cpp":cxx.as_deref().map(version),"python":python.as_deref().map(version)});
    data["flags"] = json!({"velo":"build --fast --emit-asm --emit-ir --emit-clif","cpp":CXX_FLAGS.join(" "),"tuned":format!("{} -march=native",CXX_FLAGS.join(" ")),"python":"Python 3 (script)"});
    data["peak_metric"] = json!(if cfg!(windows) {
        "PeakWorkingSetSize"
    } else {
        "ru_maxrss"
    });
    data["velo_binary_md5"] = json!(md5::digest(&fs::read(&velo).unwrap()));
    data["runtime_md5"] = json!(md5::digest(
        &fs::read(env::var("VELO_RT_LIB").unwrap()).unwrap()
    ));
    let baseline = env::var("ARENA_BASELINE")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| serde_json::from_str::<Value>(&fs::read_to_string(s).unwrap()).unwrap());
    let mut cases = Vec::new();
    // Global correctness gate. Never time a suite with a failed candidate.
    for (name, desc) in input::WORK {
        let input = dir.join(format!("{name}.in"));
        input::generate(name, &input).unwrap();
        build(&dir, &velo, cxx.as_deref(), name);
        let mut variants = json!({});
        let mut reference: Option<String> = None;
        let mut hash = String::new();
        for lane in LANES {
            let available = match lane {
                "velo" => true,
                "python" => python.is_some(),
                _ => cxx.is_some(),
            };
            variants[lane] = files(name, lane, available);
            if !available {
                continue;
            }
            let (out, _, _) = run(&dir, name, lane, python.as_deref());
            if let Some(raw) = &reference {
                validate(&out, raw, &hash, name, lane);
            } else {
                hash = md5::digest(&out);
                reference = Some(String::from_utf8(out).unwrap());
            }
        }
        let mut case = json!({"id":name,"description":desc,"input_md5":md5::digest(&fs::read(input).unwrap()),"output_md5":hash,"stdout":reference.unwrap(),"variants":variants,"baseline_ms":null});
        if let Some(old) = &baseline {
            let row = old["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == name)
                .unwrap();
            for k in ["input_md5", "output_md5"] {
                assert_eq!(row[k], case[k]);
            }
            for lane in LANES {
                assert_eq!(
                    row["variants"][lane]["source_md5"],
                    case["variants"][lane]["source_md5"]
                );
            }
            assert_eq!(old["hardware"], data["hardware"]);
            case["baseline_ms"] = row["variants"]["velo"]["median_ms"].clone();
        }
        println!("verified {name} {hash}");
        cases.push(case);
    }
    for case in &mut cases {
        measure(&dir, case, python.as_deref());
        let name = case["id"].as_str().unwrap();
        fs::write(
            dir.join(format!("{name}.json")),
            serde_json::to_vec_pretty(case).unwrap(),
        )
        .unwrap();
    }
    for case in &mut cases {
        let name = case["id"].as_str().unwrap();
        let profile = dir.join(format!("{name}.html"));
        let out = Command::new(&velo)
            .args([
                "profile",
                &source(name, "velo"),
                "--mode",
                "instrument",
                "-O3",
                "-C",
                "target-cpu=native",
                "--unchecked-bounds",
                "-o",
            ])
            .arg(profile)
            .stdin(File::open(dir.join(format!("{name}.in"))).unwrap())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{name} profile: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        validate(
            &out.stdout,
            case["stdout"].as_str().unwrap(),
            case["output_md5"].as_str().unwrap(),
            name,
            "profile",
        );
        fs::write(dir.join(format!("{name}.profile.log")), out.stderr).unwrap();
        // Exercise the downloaded examples with velo run, outside timed samples.
        if data["release"].is_string() {
            let jit = Command::new(&velo)
                .args(["run", &source(name, "velo")])
                .stdin(File::open(dir.join(format!("{name}.in"))).unwrap())
                .output()
                .unwrap();
            assert!(
                jit.status.success(),
                "{name} run: {}",
                String::from_utf8_lossy(&jit.stderr)
            );
            validate(
                &jit.stdout,
                case["stdout"].as_str().unwrap(),
                case["output_md5"].as_str().unwrap(),
                name,
                "jit",
            );
            println!("verified {name} JIT");
            case["jit_output_md5"] = json!(md5::digest(&jit.stdout));
        }
    }
    data["cases"] = Value::Array(cases);
    save(&dir, &data);
}
