//! 比较增量编译和从头编译的完整 SSA，记录实际命中的查询和重新执行的查询。
use std::collections::{BTreeMap, BTreeSet};
use velo_ir::{IrCache, IrStage, OptLevel, Program, lower_incremental, lower_program};
use velo_opt::{Options, optimize_incremental, optimize_with_feedback, pgo::Feedback};

type Key = [u8; 32];

#[derive(Default)]
struct Cache {
    entries: BTreeMap<(IrStage, String, Key), Vec<u8>>,
    hits: BTreeSet<(IrStage, String)>,
    misses: BTreeSet<(IrStage, String)>,
    checked: BTreeMap<String, Key>,
    semantic: velo_sema::FunctionCache,
}
impl IrCache for Cache {
    fn checked_fingerprint(&self, name: &str) -> Option<Key> {
        self.checked.get(name).copied()
    }
    fn load(&mut self, stage: IrStage, name: &str, key: Key) -> Option<Program> {
        let data = self.entries.get(&(stage, name.into(), key))?;
        self.hits.insert((stage, name.into()));
        Some(bincode::deserialize(data).unwrap())
    }
    fn store(&mut self, stage: IrStage, name: &str, key: Key, value: &Program) {
        self.misses.insert((stage, name.into()));
        self.entries.insert(
            (stage, name.into(), key),
            bincode::serialize(value).unwrap(),
        );
    }
}

impl Cache {
    fn build(&mut self, src: &str, level: OptLevel) -> Program {
        self.compile(src, level, Options::default(), None)
    }

    fn compile(
        &mut self,
        src: &str,
        level: OptLevel,
        options: Options,
        pgo: Option<&Feedback>,
    ) -> Program {
        self.misses.clear();
        self.hits.clear();
        let module = velo_parser::parse(src).unwrap();
        let (analysis, stats) = velo_sema::analyze_incremental(&module, &[], &mut self.semantic);
        self.checked = stats.fingerprints;
        let mut program = lower_incremental(&analysis, "main", self).unwrap();
        let mut batch = lower_program(&velo_sema::analyze(&module)).unwrap();
        assert_eq!(program, batch, "lowering differs from batch");
        optimize_incremental(&mut program, level, options, pgo, self).unwrap();
        optimize_with_feedback(&mut batch, level, options, pgo).unwrap();
        assert_eq!(program, batch, "optimization differs from batch");
        program
    }

    fn hit(&self, stage: IrStage, name: &str) {
        assert!(
            self.hits.contains(&(stage, name.into())),
            "missing hit {stage:?}/{name}, actual misses {:?}",
            self.misses
        );
    }
    fn miss(&self, stage: IrStage, name: &str) {
        assert!(
            self.misses.contains(&(stage, name.into())),
            "unexpected reuse of {stage:?}/{name}"
        );
    }
}

const CALL: &str =
    "@inline(never)\nfn value(x: Int) -> Int:\n    return x + 2\nfn main():\n    print(value(3))\n";

#[test]
fn non_inlined_body_edit_only_rebuilds_one_unit_at_all_levels() {
    for level in [OptLevel::O0, OptLevel::O1, OptLevel::O2, OptLevel::O3] {
        let mut cache = Cache::default();
        let before = cache.build(CALL, level);
        let after = cache.build(&CALL.replace("+ 2", "+ 1234"), level);
        assert_ne!(before.functions["value"], after.functions["value"]);
        assert_eq!(before.functions["main"], after.functions["main"]);
        for stage in [IrStage::Lower, IrStage::Optimize] {
            cache.hit(stage, "main");
            cache.miss(stage, "value");
        }
        assert!(cache.misses.iter().all(|(_, n)| n == "value"));
    }
}

#[test]
fn inlining_tracks_transitive_callees_but_keeps_local_passes() {
    let src = "@inline(always)\nfn leaf(x: Int) -> Int:\n    if x > 0:\n        return x + 2\n    return 0\n@inline(always)\nfn wrap(y: Int) -> Int:\n    return leaf(leaf(y))\nfn main():\n    print(wrap(3))\n";
    let mut cache = Cache::default();
    let first = cache.build(src, OptLevel::O2);
    cache.build(src, OptLevel::O2);
    assert!(cache.misses.is_empty());
    cache.hit(IrStage::Inline, "wrap");
    cache.hit(IrStage::Inline, "main");
    let second = cache.build(&src.replace("+ 2", "+ 99"), OptLevel::O2);
    assert_ne!(first.functions["main"], second.functions["main"]);
    for name in ["wrap", "main"] {
        cache.hit(IrStage::Lower, name);
        cache.hit(IrStage::Local, name);
        cache.miss(IrStage::Inline, name);
        cache.miss(IrStage::Optimize, name);
    }
}

#[test]
fn warm_lowering_replays_closures_wrappers_unpack_and_virtual_calls() {
    let mut cache = Cache::default();
    for src in [
        include_str!("../../../examples/stage6/functional.vl"),
        include_str!("../../../examples/stage6/dispatch.vl"),
        include_str!("../../../examples/stage6/generics.vl"),
        "fn pair(x: Int) -> (Int, Int):\n    return x, x + 1\nfn main():\n    a, b = pair(3)\n    print(a + b)\n",
    ] {
        cache.build(src, OptLevel::O2);
        cache.build(&format!("# 先插入一行\n{src}"), OptLevel::O2);
        cache.hit(IrStage::Lower, "main");
        assert!(cache.misses.is_empty(), "{:?}", cache.misses);
    }
}

#[test]
fn cache_can_fall_back_to_relative_instance_without_sema_keys() {
    let mut cache = Cache::default();
    for src in [CALL.to_string(), format!("# comment\n{CALL}")] {
        let checked = velo_sema::analyze(&velo_parser::parse(&src).unwrap());
        let p = lower_incremental(&checked, "main", &mut cache).unwrap();
        assert_eq!(p, lower_program(&checked).unwrap());
    }
    cache.hit(IrStage::Lower, "main");
    cache.hit(IrStage::Lower, "value");
}

#[test]
fn constant_and_layout_are_real_lowering_dependencies() {
    let mut cache = Cache::default();
    let src = "const OFFSET: Int = 2\nstruct Point:\n    x: Int\n    y: Int\nfn main():\n    let p = Point(OFFSET, 5)\n    print(p.x)\n";
    let module = velo_parser::parse(src).unwrap();
    let mut analysis = velo_sema::analyze(&module);
    let first = lower_incremental(&analysis, "main", &mut cache).unwrap();
    analysis.layouts.get_mut("Point").unwrap().fields.swap(0, 1);
    let second = lower_incremental(&analysis, "main", &mut cache).unwrap();
    assert_eq!(second, lower_program(&analysis).unwrap());
    assert_ne!(first, second);
    let changed = velo_sema::analyze(&velo_parser::parse(&src.replace("= 2", "= 7")).unwrap());
    let third = lower_incremental(&changed, "main", &mut cache).unwrap();
    assert_eq!(third, lower_program(&changed).unwrap());
    assert_ne!(first, third);
}

#[test]
fn feedback_changes_inline_decisions_without_rerunning_local_passes() {
    let src = format!(
        "fn worker(x: Int) -> Int:\n    return x{}\nfn main():\n    print(worker(4))\n",
        " + x".repeat(15)
    );
    let mut cache = Cache::default();
    let cold = cache.build(&src, OptLevel::O2);
    let profile = Feedback {
        hot: ["worker".into()].into(),
        ..Default::default()
    };
    let hot = cache.compile(&src, OptLevel::O2, Options::default(), Some(&profile));
    assert_ne!(cold.functions["main"], hot.functions["main"]);
    cache.hit(IrStage::Local, "main");
    cache.hit(IrStage::Optimize, "worker");
    cache.miss(IrStage::Inline, "main");
    cache.miss(IrStage::Optimize, "main");
    let again = cache.build(&src, OptLevel::O2);
    assert_eq!(again, cold);
    assert!(cache.misses.is_empty());
}

#[test]
fn cached_callers_follow_the_current_body_reachability() {
    let src = "fn old() -> Int:\n    return 5\nfn replacement() -> Int:\n    return 7\n@inline(never)\nfn pick() -> Int:\n    return old()\nfn main():\n    print(pick())\n";
    let mut cache = Cache::default();
    let before = cache.build(src, OptLevel::O3);
    assert!(before.functions.contains_key("old"));
    let after = cache.build(
        &src.replace("return old()", "return replacement()"),
        OptLevel::O3,
    );
    cache.hit(IrStage::Lower, "main");
    cache.hit(IrStage::Optimize, "main");
    cache.miss(IrStage::Lower, "replacement");
    assert!(!after.functions.contains_key("old"));
    cache.build(
        &src.replace("return old()", "return replacement()"),
        OptLevel::O3,
    );
    assert!(cache.misses.is_empty());
}

#[test]
fn lto_observes_whole_program_and_profile() {
    let mut cache = Cache::default();
    let options = Options {
        lto: true,
        ..Default::default()
    };
    cache.compile(CALL, OptLevel::O2, options, None);
    cache.compile(CALL, OptLevel::O2, options, None);
    cache.hit(IrStage::Optimize, "<lto>");
    let hot = Feedback {
        hot: ["value".into()].into(),
        ..Default::default()
    };
    cache.compile(CALL, OptLevel::O2, options, Some(&hot));
    cache.miss(IrStage::Optimize, "<lto>");
    cache.compile(
        &CALL.replace("+ 2", "+ 7"),
        OptLevel::O2,
        options,
        Some(&hot),
    );
    cache.miss(IrStage::Optimize, "<lto>");
    cache.hit(IrStage::Lower, "main");
}

#[test]
fn ownership_changes_invalidate_lowering_and_shifted_regions_reuse_it() {
    let mut cache = Cache::default();
    let arc = "fn value(x: Vec[Int]) -> Int:\n    return x[0]\nfn main():\n    let xs = [7]\n    print(value(xs))\n";
    cache.build(arc, OptLevel::O2);
    let owned = format!("@noarc {arc}");
    let p = cache.build(&owned, OptLevel::O2);
    cache.miss(IrStage::Lower, "main");
    assert!(p.functions["value"].hints.noarc);
    let region = owned.replace(
        "    let xs = [7]\n    print(value(xs))",
        "    region arena:\n        let xs = arena.alloc([7])\n        print(value(xs))",
    );
    cache.build(&region, OptLevel::O2);
    cache.miss(IrStage::Lower, "main");
    cache.build(&format!("# shifted\n{region}"), OptLevel::O2);
    cache.hit(IrStage::Lower, "main");
}
