//! Keep winit and all JIT memory on the calling thread. The worker shares
//! VeloDb, and only sends verified, owned IR to the frame boundary.
mod watch;

use crate::{package::Package, project::Input};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::mpsc, time::Instant};
use velo_ast::{Function, ItemKind, Language, StmtKind};
use velo_codegen::{JitCode, SourceMap};
use velo_ir::{Op, OptLevel, Program};
use velo_rt::game_hot::{Changes, SessionGuard};

struct Update {
    assets: Vec<PathBuf>,
    code: Option<(Program, SourceMap, Instant)>,
}

fn verify_loop(program: &Program) -> Result<(), String> {
    let uses_pump = program
        .functions
        .values()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.op, Op::Runtime(name, ..) if name == "velo_game_next_frame"));
    if !uses_pump {
        return Err(
            "--hot-reload 需要 @game 或 Window.next_frame() / Expected a VeloPlay frame loop"
                .into(),
        );
    }
    Ok(())
}

// Only the parser-generated @game entry has an empty signature span and
// matching open/close/loop statement spans. An explicit main is never edited.
fn driver(package: &mut Package) -> Option<&mut Function> {
    package.module.items.iter_mut().find_map(|item| {
        let ItemKind::Function(f) = &mut item.kind else {
            return None;
        };
        let s = &f.body.statements;
        if f.signature.name.text != "main"
            || !f.signature.span.is_empty()
            || s.len() < 3
            || !matches!(s[1].kind, StmtKind::Defer(_))
            || !matches!(s.last()?.kind, StmtKind::While { .. })
            || s[0].span != s[1].span
            || s[0].span != s.last()?.span
        {
            return None;
        }
        Some(f)
    })
}

fn prepare(
    input: &Input,
    level: OptLevel,
    language: Language,
    color: bool,
    managed: bool,
) -> Result<(Program, SourceMap, Instant), String> {
    let start = Instant::now();
    let path = input.entry()?;
    // Check all of the new source, including the cold startup path. A failed
    // edit must never uninstall a working frame loop.
    let (mut package, mut analysis) = input.analyze(path, language, color)?;
    let entry = driver(&mut package);
    if entry.is_some() != managed {
        return Err("切换游戏入口模式需要重启 / Restart to change the game entry mode".into());
    }
    if let Some(f) = entry {
        // The existing session owns the window and initialized resources.
        // Keep the close defer and the new frame loop, skipping init/script.
        let statements = &mut f.body.statements;
        let last = statements.len() - 1;
        statements.drain(2..last);
        statements.remove(0);
        analysis = input
            .db
            .check_package(path, &package.module, &package.modules);
        if !analysis.diagnostics.is_empty() {
            return Err(package.render(&analysis.diagnostics, language, color));
        }
    }
    let mut program = input
        .db
        .lower_ir(&analysis, "main")
        .map_err(|e| package.render(&[e], language, color))?;
    let mut options = input.frontend.optimizations();
    options.native_regions = true;
    input
        .db
        .optimize_ir(&analysis, &mut program, level, options, None)?;
    verify_loop(&program)?;
    let frames = package.source_map(&analysis, &program);
    Ok((program, frames, start))
}

pub fn run(
    input: &Input,
    level: OptLevel,
    language: Language,
    color: bool,
    program: &Program,
    frames: &SourceMap,
    package: &mut Package,
) -> Result<(), String> {
    verify_loop(program)?;
    let managed = driver(package).is_some();
    let mut watch = watch::Watch::new(input.entry()?, package.local_files())?;
    let cpu = input.frontend.cpu();
    let mut current = JitCode::compile_for_cpu(program, frames, cpu)?;
    let (sender, incoming) = mpsc::channel::<Update>();
    let (stop, shutdown) = mpsc::channel::<()>();
    let ready = Rc::new(RefCell::new(None));
    let stage = ready.clone();
    let session = SessionGuard::install(move || {
        let mut changes = Changes::default();
        let mut latest = None;
        while let Ok(update) = incoming.try_recv() {
            changes.assets.extend(update.assets);
            if update.code.is_some() {
                latest = update.code;
            }
        }
        if let Some((program, frames, start)) = latest {
            match JitCode::compile_for_cpu(&program, &frames, cpu) {
                Ok(new) => {
                    *stage.borrow_mut() = Some(new);
                    changes.code = true;
                    eprintln!(
                        "[hot] code ready in {:.1} ms",
                        start.elapsed().as_secs_f64() * 1000.
                    );
                }
                Err(e) => eprintln!("[hot] keeping current game: {e}"),
            }
        }
        changes
    })?;
    eprintln!("[hot] watching {}", watch.root.display());
    std::thread::scope(|scope| {
        scope.spawn(move || {
            while matches!(
                shutdown.recv_timeout(watch::POLL),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                let Some(mut change) = watch.poll() else {
                    continue;
                };
                let code = change
                    .code
                    .then(|| prepare(input, level, language, color, managed))
                    .and_then(|r| {
                        r.map_err(|e| eprintln!("[hot] keeping current game: {e}"))
                            .ok()
                    });
                if sender
                    .send(Update {
                        assets: std::mem::take(&mut change.assets),
                        code,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let result = loop {
            // SAFETY: both drivers came through the same checked pipeline as
            // ordinary run. The old main and its task drain return before
            // dropping any executable storage. Session handles are host-owned.
            if let Err(e) = unsafe { current.run() } {
                break Err(e);
            }
            let Some(next) = ready.borrow_mut().take() else {
                break Ok(());
            };
            session.resume();
            current = next;
        };
        let _ = stop.send(());
        result
    })
}
