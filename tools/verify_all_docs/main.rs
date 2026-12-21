//! Build and run from repository root via tools/verify_all_docs.ps1.
//! Only run this on trusted source trees. The samples are real programs.
mod extract;

use serde_json::json;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn run_step(compiler: &Path, dir: &Path, step: &str, input: &str) -> Result<String, String> {
    let ioerr = |err: std::io::Error| format!("{step} {err}");
    let out = dir.join(format!("{step}.out"));
    let err = dir.join(format!("{step}.err"));
    let data = dir.join("stdin.txt");
    fs::write(&data, input).map_err(ioerr)?;
    let mut child = Command::new(compiler)
        .current_dir(dir)
        .args(["--color", "never", step, "main.vl"])
        .env("VELO_SAVE_DIR", dir.join("saves"))
        .env("VELOPLAY_HEADLESS", "1")
        .env("VELOPLAY_AUDIO", "silent")
        .env_remove("VELOPLAY_RECORD")
        .env_remove("VELOPLAY_REPLAY")
        .env_remove("VELO_DEFENDER_TEST")
        .stdin(fs::File::open(data).map_err(ioerr)?)
        .stdout(fs::File::create(&out).map_err(ioerr)?)
        .stderr(fs::File::create(&err).map_err(ioerr)?)
        .spawn()
        .map_err(ioerr)?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(ioerr)? {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("velo {step} 超过 90 秒"));
        }
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = fs::read_to_string(out)
        .map_err(ioerr)?
        .replace("\r\n", "\n");
    let stderr = fs::read_to_string(err).map_err(ioerr)?;
    if !status.success() {
        return Err(format!("velo {step} {status}\n{stderr}{stdout}"));
    }
    Ok(stdout.strip_suffix('\n').unwrap_or(&stdout).to_owned())
}

fn verify() -> Result<(), Box<dyn std::error::Error>> {
    let compiler = env::var_os("VELO_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(format!("target/release/velo{}", env::consts::EXE_SUFFIX))
        });
    let compiler = std::path::absolute(compiler)?;
    let version = Command::new(&compiler).arg("--version").output()?;
    let label = String::from_utf8(version.stdout)?;
    let expected = concat!("velo ", env!("CARGO_PKG_VERSION"));
    if !version.status.success() || label.trim() != expected {
        return Err(format!("需要 {expected}，实际为 {label}").into());
    }
    let (cases, files) = extract::collect()?;
    let root = env::current_dir()?.join("target/verify_all_docs");
    fs::create_dir_all(&root)?;
    let run = root.join(format!(
        "{}-{}",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        std::process::id()
    ));
    fs::create_dir(&run)?;
    println!(
        "{} · {} 个标准库源文件 · {}",
        label.trim(),
        files,
        run.display()
    );
    let mut results = vec![];
    let mut totals = BTreeMap::new();
    let mut errors = 0;
    for (i, case) in cases.iter().enumerate() {
        let book = extract::BOOKS.iter().position(|&f| f == case.file);
        let category = book.map(|n| extract::BOOKS[n]).unwrap_or("stdlib");
        let counts = totals.entry(category).or_insert([0, 0]);
        counts[1] += 1;
        let folder = case
            .group
            .as_ref()
            .map(|g| format!("group-{}-{g}", book.unwrap_or(extract::BOOKS.len())))
            .unwrap_or_else(|| format!("case-{:03}", i + 1));
        let dir = run.join(&folder);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("main.vl"), &case.code)?;
        let check = run_step(&compiler, &dir, "check", "");
        let run_result = run_step(&compiler, &dir, "run", &case.input);
        let mut faults = vec![];
        if let Err(e) = &check {
            faults.push(e.clone());
        }
        match (&run_result, &case.expected) {
            (Err(e), _) => faults.push(e.clone()),
            (Ok(actual), Some(expected)) if actual != expected => {
                faults.push(format!("期望 {expected:?}，实际 {actual:?}"))
            }
            _ => (),
        }
        let ok = faults.is_empty();
        results.push(json!({
            "file": case.file, "line": case.line, "group": case.group,
            "check": check.is_ok(), "run": run_result.is_ok(),
            "stdin": case.input, "expected": case.expected, "stdout": run_result.ok(),
            "passed": ok, "errors": faults
        }));
        if ok {
            counts[0] += 1;
            println!("PASS {}:{}", case.file, case.line);
        } else {
            errors += 1;
            eprintln!(
                "FAIL {}:{} ({folder})\n{}",
                case.file,
                case.line,
                faults.join("\n")
            );
        }
    }
    let passed = cases.len() - errors;
    let report = json!({
        "compiler": label.trim(), "stdlib_files": files, "total": cases.len(),
        "passed": passed, "failed": errors, "results": results
    });
    let bytes = serde_json::to_vec_pretty(&report)?;
    fs::write(run.join("report.json"), &bytes)?;
    fs::write(root.join("report.json"), &bytes)?;
    for (name, [n, m]) in totals {
        println!("{name} {n}/{m}");
    }
    println!(
        "check + run  {passed}/{}  {:.2}%",
        cases.len(),
        100. * passed as f64 / cases.len() as f64
    );
    if errors > 0 {
        return Err(format!("{errors} 个示例失败").into());
    }
    Ok(())
}

fn main() -> ExitCode {
    match verify() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
