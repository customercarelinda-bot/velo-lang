//! Resource regressions run under deadlines. Only the child that executes
//! compiled Velo owns the process-wide ARC audit registry.
use std::{
    fs,
    path::Path,
    process::Command,
    sync::{Arc, Barrier, mpsc},
    thread,
    time::Duration,
};
use velo_db::VeloDb;
use velo_rt::{ErrorKind, VeloMutex, VeloPool};

fn bounded(work: impl FnOnce() + Send + 'static) {
    let (done, progress) = mpsc::channel();
    let worker = thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    if progress.recv_timeout(Duration::from_secs(30)) == Err(mpsc::RecvTimeoutError::Timeout) {
        panic!("concurrent operations stalled");
    }
    worker.join().unwrap();
}

#[test]
fn managed_channel_and_detached_results_are_released_at_exit() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.vl"), include_str!("arc_workers.vl")).unwrap();
    for level in ["-O0", "-O3"] {
        let output = velo_fuzz::run(
            Command::new(env!("CARGO_BIN_EXE_velo"))
                .args(["run", level, "main.vl"])
                .env("VELO_AUDIT_MEM", "1"),
            dir.path(),
            Duration::from_secs(60),
        )
        .unwrap();
        let log = &output.stderr;
        assert_eq!(output.code, Some(0), "{level}: {log}");
        eprint!("{level} {log}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "1024");
        let line = log
            .lines()
            .find_map(|s| s.strip_prefix("[velo-audit] "))
            .expect("missing ARC audit");
        let counts = line
            .split_whitespace()
            .map(|pair| {
                let (key, n) = pair.split_once('=').unwrap();
                (key, n.parse::<u64>().unwrap())
            })
            .collect::<std::collections::HashMap<_, _>>();
        assert!(counts["allocated"] >= 1024, "{log}");
        assert_eq!(counts["allocated"], counts["freed"], "{log}");
        for key in ["live", "double_free", "invalid", "strong"] {
            assert_eq!(counts[key], 0, "{log}");
        }
    }
}

#[test]
fn join_and_mutex_wait_cannot_deadlock_each_other() {
    bounded(|| {
        let pool = VeloPool::new(2).unwrap();
        let value = Arc::new(VeloMutex::new(0));
        for _ in 0..256 {
            let both = Arc::new(Barrier::new(2));
            let (inner, ready) = (value.clone(), both.clone());
            let other = pool
                .spawn(move || {
                    ready.wait();
                    inner.with(|x| *x += 1)
                })
                .unwrap();
            let outer = value.clone();
            let holder = pool
                .spawn(move || {
                    outer.with(|_| {
                        both.wait();
                        other.join()
                    })?
                })
                .unwrap();
            // Either the join or the acquisition can close the cycle.
            let err = holder.join().unwrap_err();
            assert!(matches!(err.kind, ErrorKind::Invalid | ErrorKind::Task));
            assert!(err.message.contains("cyclic"), "{err}");
            pool.drain().unwrap();
        }
        let last = pool.spawn(move || value.with(|_| 42)).unwrap();
        assert_eq!(last.join().unwrap(), 42);
        pool.shutdown().unwrap();
    });
}

#[test]
fn late_header_query_cannot_replace_current_disk_interface() {
    bounded(|| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("api.vlh");
        let db = VeloDb::persistent(dir.path());
        let old = db.set_source(&path, "fn value() -> Int\n");
        let src = "fn value() -> Bool\n";
        let latest = db.set_source(&path, src);
        let current = db.header_interface(&latest);
        // Older snapshots remain readable after a newer query finishes.
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..128 {
                        assert_ne!(db.header_interface(&old), current);
                        assert_eq!(db.header_interface(&latest), current);
                    }
                });
            }
        });
        assert_eq!(db.timings().write_errors, 0);
        let reopened = VeloDb::persistent(dir.path());
        let same = reopened.set_source(&path, src);
        assert_eq!(reopened.header_interface(&same), current);
        assert_eq!(reopened.timings().queries["header_interface"].hits, 1);
    });
}

#[test]
fn concurrent_type_queries_preserve_revision_specific_graphs() {
    bounded(|| {
        let db = VeloDb::new();
        let path = Path::new("phase43-snapshot.vl");
        let sources = [
            ("fn value() -> Int:\n    return 73\n", velo_sema::Ty::Int),
            (
                "fn value() -> Bool:\n    return true\n",
                velo_sema::Ty::Bool,
            ),
        ]
        .map(|(f, ty)| (format!("{f}fn main():\n    println(value())\n"), ty));
        let names = [(0, String::new())];
        let start = Barrier::new(8);
        thread::scope(|scope| {
            for lane in 0..8 {
                let db = db.clone();
                let (start, sources, names) = (&start, &sources, &names);
                scope.spawn(move || {
                    let mut rng = fastrand::Rng::with_seed(43 + lane);
                    start.wait();
                    for _ in 0..128 {
                        let (src, expected) = &sources[rng.usize(..2)];
                        let file = db.set_source(path, src);
                        let parsed = db.parse_file(&file);
                        assert!(parsed.diagnostics.is_empty());
                        let checked = if rng.bool() {
                            db.check_package(path, &parsed.module, names)
                        } else {
                            db.typecheck_fn(path, &parsed.module, names, "main")
                        };
                        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
                        assert_eq!(&checked.instances["value"].result, expected);
                        assert!(checked.graph.edges["main"].contains("value"));
                        let ir = db.lower_ir(&checked, "main").unwrap();
                        let expected_n = if *expected == velo_sema::Ty::Int { 73 } else { 1 };
                        assert!(ir.functions["value"].blocks.iter().flat_map(|b| &b.insts)
                            .any(|inst| matches!(inst.op, velo_ir::Op::Const(n) if n == expected_n)));
                        assert_eq!(db.source_text(&file), src);
                    }
                });
            }
        });
    });
}
