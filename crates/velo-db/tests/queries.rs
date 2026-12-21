use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use velo_db::{Checked, VeloDb};
use velo_ir::OptLevel;

#[test]
fn precompiled_modules_relocate_exactly_like_parsing_the_source() {
    use velo_sema::stdlib;
    assert!(stdlib::IMAGE.starts_with(b"VELO-VLIB\0v1\0"));
    for (name, source) in stdlib::SOURCES {
        let mut relocated = stdlib::precompiled(name).unwrap();
        velo_ast::map_spans(&mut relocated, |s| *s = 113 + s.start..113 + s.end);
        let parsed = velo_parser::parse_at(source, 113);
        assert!(parsed.diagnostics.is_empty());
        assert_eq!(relocated, parsed.module, "{name}");
    }
    let db = VeloDb::new();
    let mut source = velo_parser::parse("import std.json\n").unwrap();
    let mut paths = vec![(0, String::new())];
    assert!(
        db.load_stdlib(&mut source, &mut paths, Default::default())
            .is_empty()
    );
    let stats = db.timings();
    assert_eq!(stats.queries["stdlib.vlib"].misses, 0);
    assert_eq!(stats.queries["stdlib.vlib"].hits, paths.len() - 1);
    assert!(paths.iter().any(|(_, n)| n == "std.json"));
    assert!(paths.iter().all(|(_, n)| n != "std.game"));
}

const SOURCE: &str = "\
@inline(never)
fn bump(x: Int, n: Int = 1) -> Int:
    return x + n
fn main():
    print(bump(41))
";

struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "queries-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(root.join("main.vl"), SOURCE).unwrap();
        Self(root.canonicalize().unwrap())
    }
    fn read(&self, db: &VeloDb, src: &str) -> Checked {
        let path = self.0.join("main.vl");
        let file = db.set_source(&path, src);
        let parsed = db.parse_at(&file, 0);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let result = db.check_package(&path, &parsed.module, &[(0, String::new())]);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        result
    }
    fn compile(&self, db: &VeloDb, src: &str) -> Checked {
        let checked = self.read(db, src);
        let mut ir = db.lower_ir(&checked, "main").unwrap();
        db.optimize_ir(&checked, &mut ir, OptLevel::O3, Default::default(), None)
            .unwrap();
        assert_eq!(ir.functions.len(), 2);
        checked
    }
    fn entries(&self, stage: &str) -> Vec<PathBuf> {
        let version = fs::read_dir(self.0.join("target/velo-cache"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::read_dir(version.join(stage))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn concurrent_revisions_keep_ast_and_type_identity() {
    let (tx, rx) = std::sync::mpsc::channel();
    let coordinator = std::thread::spawn(move || {
        let project = Project::new();
        let db = VeloDb::new();
        let start = std::sync::Barrier::new(8);
        let path = project.0.join("main.vl");
        let baseline = db.set_source(&path, SOURCE);
        let interface = db.file_symbols(&baseline).interface;
        std::thread::scope(|scope| {
            for lane in 0..8 {
                let (db, start, path, baseline) = (db.clone(), &start, &path, &baseline);
                scope.spawn(move || {
                    start.wait();
                    for round in 0..1536 {
                        if (round + lane) % 29 == 0 {
                            db.forget(path);
                        }
                        let number = round * 8 + lane;
                        let src = SOURCE.replace("41", &number.to_string());
                        let revision = db.set_source(path, &src);
                        let parsed = db.parse_file(&revision);
                        assert!(parsed.diagnostics.is_empty());
                        assert_eq!(db.file_symbols(&revision).interface, interface);
                        assert_eq!(db.source_text(&revision), src);
                        assert_eq!(db.source_text(baseline), SOURCE);
                        if round % 64 == 0 {
                            let checked = db.check_package(path, &parsed.module, &[(0, String::new())]);
                            assert!(checked.diagnostics.is_empty());
                            let ir = db.lower_ir(&checked, "main").unwrap();
                            assert!(ir.functions["main"].blocks.iter().flat_map(|b| &b.insts)
                                .any(|inst| matches!(inst.op, velo_ir::Op::Const(n) if n == number as i64)));
                        }
                    }
                });
            }
        });
        assert_eq!(db.file_symbols(&baseline).interface, interface);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(std::time::Duration::from_secs(90))
        .expect("concurrent database operations stalled or failed");
    coordinator.join().unwrap();
}

#[test]
fn edits_preserve_old_snapshots_and_queries_are_single_flight() {
    let db = VeloDb::new();
    let id = db.set_source("main.vl", SOURCE);
    assert_eq!(db.timings().queries.len(), 1);
    let edit = db.set_source("main.vl", &SOURCE.replace("+ n", "+ n + 3"));
    assert_eq!(db.source_text(&id), SOURCE);
    assert_ne!(db.source_text(&edit), SOURCE);
    std::thread::scope(|scope| {
        for i in 0..8 {
            let copy = db.clone();
            let id = &id;
            scope.spawn(move || {
                let result = copy.parse_at(id, i * 300);
                assert_eq!(result.module.span, i * 300..i * 300 + SOURCE.len());
                assert!(result.diagnostics.is_empty());
            });
        }
    });
    assert_eq!(db.timings().queries["parse_file"].misses, 1);
    assert_eq!(db.timings().queries["file_symbols"].misses, 1);
    assert_eq!(db.file_symbols(&id).names, ["bump", "main"]);
    assert_eq!(db.file_symbols(&id), db.file_symbols(&edit));
    assert_eq!(db.parse_file(&id).module.span.start, 0);
    let broken = db.set_source("main.vl", "fn bad():\n    let x = )\n");
    let shifted = db.parse_at(&broken, 80);
    let err = &db.parse_file(&broken).diagnostics[0];
    assert_eq!(shifted.diagnostics[0].span.start, err.span.start + 80);
}

#[test]
fn header_interfaces_ignore_locations_and_track_signatures() {
    let p = Project::new();
    let src = "fn scale(n: Int) -> Int\n";
    let query = |src: &str, hit| {
        let db = VeloDb::persistent(&p.0);
        let f = db.set_source(p.0.join("math.vlh"), src);
        let fp = db.header_interface(&f);
        assert!(db.parse_file(&f).diagnostics.is_empty());
        assert_eq!(db.timings().queries["header_interface"].hits, hit);
        fp
    };
    let fp = query(src, 0);
    assert_eq!(fp, query(&format!("# relocated\n{src}"), 1));
    assert_ne!(fp, query(&src.replace("-> Int", "-> Bool"), 0));
}

#[test]
fn c_header_tracks_widths_library_layout_and_discriminant_order() {
    let db = VeloDb::new();
    let api = |src: &str| {
        let file = db.set_source("api.vlh", src);
        assert!(db.parse_file(&file).diagnostics.is_empty());
        db.header_interface(&file)
    };
    let src = "@repr(C) enum Kind:\n    Z\n    A\n@link(\"lib1\")\nextern \"C\" fn call(n: u16) -> Kind\n";
    let original = api(src);
    assert_eq!(original, api(&format!("\n{src}")));
    for edit in [
        src.replace("u16", "u32"),
        src.replace("lib1", "lib2"),
        src.replace("@repr(C) ", ""),
        src.replace("Z\n    A", "A\n    Z"),
    ] {
        assert_ne!(original, api(&edit), "{edit}");
    }
}

#[test]
fn c_width_edits_rebuild_the_native_call_even_when_word_types_match() {
    use velo_ir::{COp, CScalar, CType, Op};
    let p = Project::new();
    let compile = |src: &str, width| {
        let db = VeloDb::persistent(&p.0);
        let checked = p.read(&db, src);
        let mut ir = db.lower_ir(&checked, "main").unwrap();
        db.optimize_ir(&checked, &mut ir, OptLevel::O3, Default::default(), None)
            .unwrap();
        let mut found = false;
        for inst in ir
            .functions
            .values()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
        {
            if let Op::Foreign(op, _) = &inst.op {
                if let COp::Call { params, result } = &**op {
                    assert_eq!(params, &[CType::Scalar(width)]);
                    assert_eq!(*result, CType::Scalar(width));
                    found = true;
                }
            }
        }
        assert!(found, "no foreign call after optimization");
        (checked, db.timings())
    };
    let src = "@link(\"lib1\")\nextern \"C\" fn transform(x: i32) -> i32\nfn main():\n    unsafe:\n        print(transform(3))\n";
    let (cold, _) = compile(src, CScalar::I32);
    let (_, warm) = compile(src, CScalar::I32);
    let (changed, changed_times) = compile(&src.replace("i32", "i64"), CScalar::I64);
    let (other, other_times) = compile(
        &src.replace("lib1", "lib2").replace("i32", "i64"),
        CScalar::I64,
    );
    assert_eq!(
        cold.instances["transform"].params,
        changed.instances["transform"].params
    );
    assert_ne!(
        cold.graph.interfaces["transform"],
        changed.graph.interfaces["transform"]
    );
    assert_ne!(
        changed.graph.interfaces["transform"],
        other.graph.interfaces["transform"]
    );
    for stage in ["typecheck_fn", "lower_ir", "optimize_ir"] {
        assert_eq!(warm.queries[stage].misses, 0, "{stage}");
        for edit in [&changed_times, &other_times] {
            for symbol in ["main", "transform"] {
                assert!(
                    edit.queries[stage].rebuilt.iter().any(|s| s == symbol),
                    "{stage} {edit}"
                );
            }
        }
    }
}

#[test]
fn nested_repr_c_fields_are_part_of_the_external_signature() {
    let p = Project::new();
    let src = "@repr(C) struct Inner:\n    x: i16\n@repr(C) struct Outer:\n    i: Inner\nextern \"C\" fn use_value(v: Outer)\nfn main():\n    unsafe:\n        use_value(Outer(Inner(3)))\n";
    let first = p.read(&VeloDb::persistent(&p.0), src);
    let second = p.read(&VeloDb::persistent(&p.0), &src.replace("i16", "i32"));
    assert_ne!(
        first.graph.interfaces["use_value"],
        second.graph.interfaces["use_value"]
    );
    assert_eq!(first.layouts["Inner"].c_fields, ["i16"]);
    assert_eq!(second.layouts["Inner"].c_fields, ["i32"]);
}

#[test]
fn changing_a_safe_decl_to_extern_rechecks_old_callers() {
    let p = Project::new();
    let src = "fn foo(x: Int) -> Int:\n    return x\nfn main():\n    print(foo(42))\n";
    p.read(&VeloDb::persistent(&p.0), src);
    let db = VeloDb::persistent(&p.0);
    let path = p.0.join("main.vl");
    let file = db.set_source(
        &path,
        "extern \"C\" fn foo(x: Int) -> Int\nfn main():\n    print(foo(42))\n",
    );
    let second = db.check_package(&path, &db.parse_file(&file).module, &[(0, String::new())]);
    assert!(
        second
            .diagnostics
            .iter()
            .any(|d| d.message.contains("requires an unsafe block"))
    );
}

#[test]
fn root_demand_is_lazy_and_shared_with_whole_module_check() {
    let db = VeloDb::new();
    let path = Path::new("main.vl");
    let file = db.set_source(
        path,
        &format!("{SOURCE}fn unused() -> Int:\n    return 3\n"),
    );
    let module = &db.parse_file(&file).module;
    let paths = [(0, String::new())];
    let first = db.typecheck_fn(path, module, &paths, "main");
    assert_eq!(first.instances.len(), 2);
    assert!(!first.instances.contains_key("unused"));
    assert!(first.graph.edges["main"].contains("bump"));
    let whole = db.check_package(path, module, &paths);
    assert_eq!(whole.instances.len(), 3);
    assert_eq!(db.timings().queries["typecheck_fn"].hits, 2);
    let ir = db.lower_ir(&whole, "main").unwrap();
    assert!(!ir.functions.contains_key("unused"));
}

#[test]
fn early_cutoff_survives_process_boundaries_but_a_changed_default_reaches_callers() {
    let p = Project::new();
    let cold = p.compile(&VeloDb::persistent(&p.0), SOURCE);
    let db = VeloDb::persistent(&p.0);
    let edit = SOURCE.replace("x + n", "x + n + 200");
    let next = p.compile(&db, &edit);
    assert_eq!(cold.graph.interfaces, next.graph.interfaces);
    assert_eq!(
        cold.graph.fingerprints["main"],
        next.graph.fingerprints["main"]
    );
    assert_ne!(
        cold.graph.fingerprints["bump"],
        next.graph.fingerprints["bump"]
    );
    assert_ne!(cold.instances["main"].span, next.instances["main"].span);
    let sig = VeloDb::persistent(&p.0);
    let third = p.compile(&sig, &edit.replace("= 1", "= 8"));
    assert_ne!(
        next.graph.interfaces["bump"],
        third.graph.interfaces["bump"]
    );
    for stage in ["typecheck_fn", "lower_ir", "optimize_ir"] {
        assert_eq!(db.timings().queries[stage].rebuilt, ["bump"], "{stage}");
        let mut rebuilt = sig.timings().queries[stage].rebuilt.clone();
        rebuilt.sort();
        assert_eq!(rebuilt, ["bump", "main"], "{stage}");
    }
}

#[test]
fn editor_reads_cli_cache_without_overwriting_it() {
    let p = Project::new();
    p.read(&VeloDb::persistent(&p.0), SOURCE);
    let semantic = p.entries("typecheck").pop().unwrap();
    let before = fs::read(&semantic).unwrap();
    let editor = VeloDb::editor();
    p.read(&editor, SOURCE);
    assert_eq!(editor.timings().queries["parse_file"].hits, 1);
    assert_eq!(editor.timings().queries["typecheck_fn"].hits, 2);
    p.read(&editor, &SOURCE.replace("x + n", "x + n + 5"));
    assert_eq!(editor.timings().queries["typecheck_fn"].misses, 1);
    assert_eq!(fs::read(semantic).unwrap(), before);
    assert_eq!(p.entries("parse").len(), 1);
}

#[test]
fn corrupt_caches_are_recomputed_and_repaired() {
    let p = Project::new();
    p.compile(&VeloDb::persistent(&p.0), SOURCE);
    for stage in [
        "parse",
        "symbols",
        "graph",
        "typecheck",
        "lower_ir",
        "optimize_ir",
    ] {
        for file in p.entries(stage) {
            fs::write(file, b"invalid").unwrap();
        }
    }
    let repair = VeloDb::persistent(&p.0);
    p.compile(&repair, SOURCE);
    let warm = VeloDb::persistent(&p.0);
    p.compile(&warm, SOURCE);
    for stage in [
        "parse_file",
        "file_symbols",
        "typecheck_fn",
        "lower_ir",
        "optimize_ir",
    ] {
        assert!(repair.timings().queries[stage].misses > 0, "{stage}");
        assert_eq!(warm.timings().queries[stage].misses, 0, "{stage}");
    }
}

#[test]
fn unwritable_target_is_a_cache_miss() {
    let p = Project::new();
    fs::write(p.0.join("target"), b"owned by project").unwrap();
    let db = VeloDb::persistent(&p.0);
    p.compile(&db, SOURCE);
    assert!(db.timings().write_errors > 0);
    assert_eq!(fs::read(p.0.join("target")).unwrap(), b"owned by project");
}
