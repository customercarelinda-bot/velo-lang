//! 每项测试单独运行 JIT，即使被测代码触发 panic 退出进程，其余用例仍能完成。
use crate::project::{Input, label};
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{thread, time::Instant};
use velo_ast::Language;
use velo_ir::OptLevel;

struct Test {
    entry: PathBuf,
    source: PathBuf,
    id: String,
    snippet: Option<String>,
    line: Option<usize>,
}

fn discover(input: &Input, language: Language, color: bool) -> Result<Vec<Test>, String> {
    let mut seen = BTreeSet::new();
    let mut tests = Vec::new();
    input.visit_targets(language, color, |entry, package, analysis| {
        for (id, function) in &analysis.instances {
            if !function.test {
                continue;
            }
            // 不运行依赖或内嵌标准库自带的测试。多个入口引用同一文件时只执行一次。
            let Some(source) = package.local_source(function.span.start) else {
                continue;
            };
            let name = id.rsplit('.').next().unwrap_or(id);
            let file = source
                .canonicalize()
                .map_err(|e| format!("{}: {e}", source.display()))?;
            if seen.insert((file, name.to_owned())) {
                tests.push(Test {
                    entry: entry.to_owned(),
                    source: source.to_owned(),
                    id: id.clone(),
                    snippet: None,
                    line: None,
                });
            }
        }
        Ok(())
    })?;
    Ok(tests)
}

fn single(
    input: &Input,
    id: &str,
    level: OptLevel,
    language: Language,
    color: bool,
) -> Result<(), String> {
    let (package, analysis) = input.analyze(&input.path, language, color)?;
    if !analysis
        .instances
        .get(id)
        .is_some_and(|f| f.test && package.local_source(f.span.start).is_some())
    {
        return Err(format!(
            "{}: 未发现测试 / Unknown test {id}",
            label(&input.path)
        ));
    }
    velo_rt::set_program_args(vec![]);
    let mut program = input
        .db
        .lower_ir(&analysis, id)
        .map_err(|d| package.render(&[d], language, color))?;
    input.db.optimize_ir(
        &analysis,
        &mut program,
        level,
        input.frontend.optimizations(),
        None,
    )?;
    let frames = package.source_map(&analysis, &program);
    // SAFETY: 已验证的同步零参数测试入口，JIT 在返回前等待派生任务。
    unsafe {
        velo_codegen::run_jit_for_cpu(&program, &frames, input.frontend.cpu())?;
    }
    println!("test {id} ... ok");
    Ok(())
}

/// Run each example in a separate child just like an ordinary test. A panic
/// cannot take down the suite. No generated source is written into the project.
pub fn example(
    input: &Input,
    level: OptLevel,
    language: Language,
    color: bool,
) -> Result<(), String> {
    let source = io::read_to_string(io::stdin()).map_err(|e| e.to_string())?;
    let (pkg, checked) = input.analyze_source(&input.path, source, language, color)?;
    let mut program = input
        .db
        .lower_ir(&checked, "main")
        .map_err(|d| pkg.render(&[d], language, color))?;
    input.db.optimize_ir(
        &checked,
        &mut program,
        level,
        input.frontend.optimizations(),
        None,
    )?;
    let frames = pkg.source_map(&checked, &program);
    velo_rt::set_program_args(vec![]);
    // SAFETY: lowering above validates the entry point and the JIT runs synchronously.
    unsafe { velo_codegen::run_jit_for_cpu(&program, &frames, input.frontend.cpu()) }
}

pub fn run(
    input: &Input,
    exact: Option<&str>,
    jobs: Option<NonZeroUsize>,
    level: OptLevel,
    language: Language,
    color: bool,
    doc: bool,
) -> Result<(), String> {
    if let (Some(id), false) = (exact, doc) {
        if !input.path.is_dir() {
            return single(input, id, level, language, color);
        }
    }
    let start = Instant::now();
    let mut tests = if doc {
        velo_doc::examples(&input.db, &input.path)?
            .into_iter()
            .map(|ex| {
                let entry = if ex.path.starts_with("<built-in>") {
                    std::env::temp_dir().join("velo-std-doctest.vl")
                } else {
                    ex.path.with_file_name("__velo_doctest.vl")
                };
                Test {
                    entry,
                    source: ex.path,
                    id: ex.name,
                    snippet: Some(ex.source),
                    line: Some(ex.line),
                }
            })
            .collect()
    } else {
        discover(input, language, color)?
    };
    if let Some(id) = exact {
        tests.retain(|t| t.id == id);
    }
    if tests.is_empty() {
        if doc && exact.is_none() {
            println!("0 doc tests, 0 passed, 0 failed");
            return Ok(());
        }
        return Err(format!(
            "{}: 未发现 @test 函数 / No @test functions found",
            label(&input.path)
        ));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let count = jobs
        .or_else(|| thread::available_parallelism().ok())
        .map_or(1, NonZeroUsize::get)
        .min(tests.len());
    let next = AtomicUsize::new(0);
    let run = || {
        let mut results = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(test) = tests.get(i) else { break };
            let mut cmd = Command::new(&exe);
            cmd.arg("test");
            input.frontend.forward(&mut cmd);
            cmd.arg(&test.entry)
                .arg("--exact")
                .arg(&test.id)
                .arg(match level {
                    OptLevel::O0 => "-O0",
                    OptLevel::O1 => "-O1",
                    OptLevel::O2 => "-O2",
                    OptLevel::O3 => "-O3",
                })
                .args([
                    "--lang",
                    match language {
                        Language::Chinese => "zh",
                        Language::English => "en",
                    },
                ])
                .args(["--color", if color { "always" } else { "never" }]);
            let result = if let Some(snippet) = &test.snippet {
                use std::process::Stdio;
                cmd.args(["--doc", "--doc-stdin"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .and_then(|mut child| {
                        let sent = child.stdin.take().unwrap().write_all(snippet.as_bytes());
                        let output = child.wait_with_output()?;
                        if output.status.success() {
                            sent?;
                        }
                        Ok(output)
                    })
            } else {
                cmd.output()
            };
            results.push((i, result));
        }
        results
    };
    let mut results = thread::scope(|scope| {
        let mut handles = Vec::with_capacity(count);
        for _ in 0..count {
            handles.push(
                thread::Builder::new()
                    .spawn_scoped(scope, run)
                    .map_err(|e| format!("Cannot start test worker: {e}"))?,
            );
        }
        let mut results = Vec::with_capacity(tests.len());
        for handle in handles {
            results.extend(handle.join().map_err(|_| "Test worker panicked")?);
        }
        Ok::<_, String>(results)
    })?;
    // 保持输出顺序稳定，不交错打印并发测试的源码回溯。
    results.sort_by_key(|(i, _)| *i);
    let mut failed = 0;
    let mut last_file = None;
    for (i, result) in results {
        let test = &tests[i];
        let path = if input.path.is_dir() {
            test.source
                .strip_prefix(&input.path)
                .unwrap_or(&test.source)
        } else {
            &test.source
        };
        if input.path.is_dir() && last_file != Some(path) {
            println!("{}", label(path));
            last_file = Some(path);
        }
        match result {
            Ok(output) => {
                io::stdout()
                    .write_all(&output.stdout)
                    .map_err(|e| e.to_string())?;
                io::stderr()
                    .write_all(&output.stderr)
                    .map_err(|e| e.to_string())?;
                if output.status.success() {
                    if doc {
                        println!("doc test {} ... ok", test.id);
                    }
                    continue;
                }
            }
            Err(e) => eprintln!("{}: {e}", exe.display()),
        }
        failed += 1;
        let line = test.line.map(|n| format!(":{n}")).unwrap_or_default();
        eprintln!("{}{line}: test {} ... FAILED", label(path), test.id);
    }
    let passed = tests.len() - failed;
    let workers = if count == 1 { "worker" } else { "workers" };
    let summary = format!(
        "{passed} passed, {failed} failed  ({:.1}%)  {} ms  {count} {workers}",
        100.0 * passed as f64 / tests.len() as f64,
        start.elapsed().as_millis()
    );
    if failed != 0 {
        return Err(summary);
    }
    println!("{summary}");
    Ok(())
}
