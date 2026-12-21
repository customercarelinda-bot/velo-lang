use super::{Result, Run, programs, run};
use std::io::Write;
use std::{collections::BTreeMap, fs, path::Path, process::Command, time::Duration};
use wasmi::{Caller, Config, Engine, Linker, Module, Store};

pub fn wasm(path: &Path) -> Result<Run> {
    let bytes = fs::read(path)?;
    velo_wasm::validate(&bytes, false)?;
    let engine = Engine::new(Config::default().consume_fuel(true));
    let module = Module::new(&engine, bytes.as_slice())?;
    let mut linker = Linker::new(&engine);
    for (fd, name) in [(0, "fd_read"), (1, "fd_write")] {
        linker.func_wrap(
            "wasi_snapshot_preview1",
            name,
            move |mut caller: Caller<'_, Vec<u8>>, id: u32, iov: u32, count: u32, done: u32| {
                if id != fd {
                    return 8_i32;
                }
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return 21;
                };
                let (buf, out) = mem.data_and_store_mut(&mut caller);
                let mut total = 0u32;
                if fd == 1 {
                    if count > 1024 {
                        return 28;
                    }
                    for n in 0..count {
                        let offset = iov as usize + 8 * n as usize;
                        let Some(row) = buf.get(offset..offset + 8) else {
                            return 21;
                        };
                        let start = u32::from_le_bytes(row[..4].try_into().unwrap()) as usize;
                        let len = u32::from_le_bytes(row[4..].try_into().unwrap()) as usize;
                        if len > 1_048_576 - out.len() {
                            return 27;
                        }
                        let Some(slice) = buf.get(start..start + len) else {
                            return 21;
                        };
                        out.extend_from_slice(slice);
                        total += len as u32;
                    }
                }
                let Some(dst) = buf.get_mut(done as usize..done as usize + 4) else {
                    return 21;
                };
                dst.copy_from_slice(&total.to_le_bytes());
                0
            },
        )?;
    }
    let mut store = Store::new(&engine, Vec::new());
    store.set_fuel(100_000_000)?;
    let instance = linker.instantiate(&mut store, &module)?.start(&mut store)?;
    let call = instance
        .get_typed_func::<(), ()>(&store, "_start")?
        .call(&mut store, ());
    let stdout = store.into_data();
    if let Err(error) = call {
        use wasmi::core::TrapCode;
        // WASI has no process status on a trap. The Velo runner reserves
        // 101 for guest arithmetic and explicit panic traps, like native.
        if matches!(
            error.as_trap_code(),
            Some(
                TrapCode::UnreachableCodeReached
                    | TrapCode::IntegerOverflow
                    | TrapCode::IntegerDivisionByZero
            )
        ) {
            return Ok(Run {
                stdout,
                code: Some(101),
                stderr: format!("guest arithmetic/panic trap: {error}\n"),
            });
        }
        return Err(error.into());
    }
    Ok(Run {
        stdout,
        code: Some(0),
        stderr: String::new(),
    })
}

const BACKENDS: [&str; 5] = ["jit", "o0", "fast", "wasm", "self"];
pub struct Suite<'a> {
    pub velo: &'a Path,
    pub bootstrap: &'a Path,
    pub timeout: Duration,
    /// The CLI uses a separate worker process. Integration tests run the fuel-limited interpreter directly.
    pub wasm_worker: Option<&'a Path>,
}
impl Suite<'_> {
    fn execute(&self, name: &str, dir: &Path) -> Result<Run> {
        let (velo, bootstrap, timeout) = (self.velo, self.bootstrap, self.timeout);
        if name == "jit" {
            return run(Command::new(velo).args(["run", "input.vl"]), dir, timeout);
        }
        let output = if name == "wasm" {
            dir.join("out.wasm")
        } else {
            dir.join(format!("out-{name}{}", std::env::consts::EXE_SUFFIX))
        };
        let mut build = Command::new(if name == "self" { bootstrap } else { velo });
        build.args(["build", "input.vl"]);
        match name {
            "wasm" => {
                build.args(["--target", "wasm32-wasi"]);
            }
            "fast" => {
                build.arg("--fast");
            }
            "o0" => {
                build.arg("-O0");
            }
            "self" => {
                build.arg("-O3");
            }
            _ => return Err("unknown backend".into()),
        }
        let r = run(
            build.arg("-o").arg(output.file_name().unwrap()),
            dir,
            timeout,
        )?;
        if r.code != Some(0) || !output.is_file() || r.stderr.contains("panicked") {
            return Err(format!(
                "build failed {:?}: {}{}",
                r.code,
                r.stderr,
                String::from_utf8_lossy(&r.stdout)
            )
            .into());
        }
        if name == "wasm" {
            match self.wasm_worker {
                Some(worker) => run(
                    Command::new(worker).arg("--run-wasm").arg(output),
                    dir,
                    timeout,
                ),
                None => wasm(&output),
            }
        } else {
            run(&mut Command::new(output), dir, timeout)
        }
    }

    fn one(&self, id: usize, case: &programs::Case, root: &Path) -> Result<(usize, String)> {
        let label = format!("{id:04}-{}", case.family);
        let path = root.join(&label);
        fs::create_dir(&path)?;
        fs::write(path.join("input.vl"), &case.source)?;
        fs::write(path.join("expected.stdout"), &case.stdout)?;
        let mut failures = 0;
        let mut row = format!("{label}\t{}", case.exit);
        for backend in BACKENDS {
            let tmp = tempfile::tempdir_in(&path)?;
            let dir = tmp.path();
            fs::write(dir.join("input.vl"), &case.source)?;
            match self.execute(backend, dir) {
                Ok(result) => {
                    let ok = result.code == Some(case.exit)
                        && result.stdout == case.stdout
                        && !result.stderr.contains("panicked at");
                    fs::write(path.join(format!("{backend}.stdout")), &result.stdout)?;
                    fs::write(path.join(format!("{backend}.stderr")), &result.stderr)?;
                    let status = result.code.map_or("signal".into(), |c| c.to_string());
                    row += &format!("\t{status}{}", if ok { "" } else { "!" });
                    if !ok {
                        failures += 1;
                        eprintln!(
                            "{label}/{backend}: status={status} stdout={:?}: {}",
                            String::from_utf8_lossy(&result.stdout),
                            result.stderr.chars().take(240).collect::<String>()
                        );
                    }
                }
                Err(error) => {
                    failures += 1;
                    fs::write(path.join(format!("{backend}.stderr")), error.to_string())?;
                    eprintln!(
                        "{label}/{backend}: {}",
                        error.to_string().chars().take(350).collect::<String>()
                    );
                    row += "\tERROR"
                }
            }
        }
        if failures != 0 && self.wasm_worker.is_some() {
            let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("regressions/differential");
            fs::create_dir_all(&corpus)?;
            fs::write(corpus.join(format!("{label}.vl")), &case.source)?;
        }
        Ok((failures, row))
    }

    pub fn compare(&self, cases: &[programs::Case], root: &Path, jobs: usize) -> Result<()> {
        use std::sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        };
        if cases.is_empty() || jobs == 0 {
            return Err("cases and jobs must be positive".into());
        }
        if root.exists() {
            return Err("choose a new output directory to prevent stale binaries".into());
        }
        fs::create_dir_all(&root)?;
        let root = root.canonicalize()?;
        println!("{} programs, results {}", cases.len(), root.display());
        let results = Mutex::new(BTreeMap::new());
        let counter = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..jobs.min(8) {
                s.spawn(|| {
                    loop {
                        let i = counter.fetch_add(1, Ordering::Relaxed);
                        let Some(c) = cases.get(i) else { break };
                        let report = self.one(i, c, &root).map_err(|e| e.to_string());
                        let mut rows = results.lock().unwrap();
                        rows.insert(i, report);
                        if rows.len() % 8 == 0 {
                            println!("{}/{} programs checked", rows.len(), cases.len())
                        }
                    }
                });
            }
        });
        let mut failed = 0;
        let mut file = fs::File::create(root.join("comparison.tsv"))?;
        writeln!(file, "case\texpected\tjit\to0\tfast\twasm\tself")?;
        for status in results.into_inner().unwrap().into_values() {
            let (misses, row) = status?;
            if misses > 0 {
                failed += 1
            }
            writeln!(file, "{row}")?;
        }
        println!(
            "{} of {} matched stdout, exit and oracle; {failed} failed",
            cases.len() - failed,
            cases.len()
        );
        if failed != 0 {
            return Err("semantic differences found".into());
        }
        Ok(())
    }
}
