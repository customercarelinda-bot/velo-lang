//! Inspect the actual SSA operations at the ownership boundary and after optimization.
use velo_ir::{Op, OptLevel, Program, Ret, lower_program};
use velo_opt::{Options, optimize_with_feedback, verify};

fn lower(src: &str) -> Program {
    let ast = velo_parser::parse(src).unwrap();
    let checked = velo_sema::analyze(&ast);
    assert!(
        checked.diagnostics.is_empty(),
        "{:?}\n{src}",
        checked.diagnostics
    );
    let p = lower_program(&checked).unwrap();
    verify(&p).unwrap();
    p
}

fn operations<'a>(p: &'a Program, name: &str) -> impl Iterator<Item = &'a Op> {
    p.functions[name]
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .map(|inst| &inst.op)
}

fn calls(p: &Program, name: &str, symbol: &str) -> usize {
    operations(p, name)
        .filter(|op| matches!(op, Op::Runtime(sym,..) if sym == symbol))
        .count()
}

fn assert_clean(p: &Program) {
    let mut count = 0;
    for (name, f) in &p.functions {
        if !f.hints.noarc {
            continue;
        }
        count += 1;
        assert_eq!(
            operations(p, name)
                .filter(|op| matches!(op, Op::Retain(_) | Op::Release(_)))
                .count(),
            0,
            "{name}\n{f}"
        );
        for symbol in [
            "velo_arc_retain",
            "velo_arc_release",
            "velo_arc_strong_count",
            "velo_str_intern",
            "velo_record_begin_drop",
        ] {
            assert_eq!(calls(p, name, symbol), 0, "{name}\n{f}");
        }
    }
    assert!(count > 0, "missing @noarc flag");
}

#[test]
fn unique_literals_cannot_alias_the_process_intern_pool() {
    let src = r#"
@noarc
fn name() -> String:
    return "patrol"

fn main():
    print(name())
    print("patrol")
"#;
    let p = all_levels(src);
    assert_eq!(calls(&p, "name", "velo_str_new"), 1);
    assert_eq!(calls(&p, "main", "velo_str_intern"), 1);
}

fn all_levels(source: &str) -> Program {
    let p = lower(source);
    assert_clean(&p);
    for level in [OptLevel::O0, OptLevel::O1, OptLevel::O2, OptLevel::O3] {
        for lto in [false, true] {
            let mut optimized = p.clone();
            let options = Options {
                lto,
                verify_each: true,
                ..Options::default()
            };
            optimize_with_feedback(&mut optimized, level, options, None).unwrap();
            assert_clean(&optimized);
        }
    }
    p
}

#[test]
fn script_entry_renders_collections_without_arc() {
    let p = all_levels(
        r#"@noarc module
let items = [4, 3, 2, 1]
println(items)
print(f"items = {items}")
"#,
    );
    assert!(p.functions["main"].hints.noarc);
    assert_eq!(calls(&p, "main", "velo_words_get"), 2);
}

#[test]
fn region_objects_are_constructed_in_place_and_nesting_rewinds_once() {
    let p = all_levels(
        r#"@noarc module
class Node:
    id: Int

fn read(item: ref Node) -> Int:
    return item.id

fn main():
    region graph:
        let root = graph.alloc(Node(42))
        let nodes = graph.alloc(Vec[Node].new())
        nodes.push(root)
        region scratch:
            let work = scratch.alloc([1, 2, 3])
            print(work[1])
        print(read(ref nodes[0]))
"#,
    );
    assert_eq!(calls(&p, "main", "velo_region_enter"), 2);
    assert_eq!(calls(&p, "main", "velo_region_exit"), 2);
    assert_eq!(calls(&p, "main", "velo_region_alloc"), 1);
    assert_eq!(calls(&p, "main", "velo_region_words_new"), 1);
    assert_eq!(calls(&p, "main", "velo_region_words_with_capacity"), 1);
    for name in [
        "velo_record_new",
        "velo_unique_destroy",
        "velo_words_new",
        "velo_words_with_capacity",
    ] {
        assert_eq!(calls(&p, "main", name), 0, "{}", p.functions["main"]);
    }
}

#[test]
fn destructor_handoff_preserves_the_ordinary_callers_arc_mode() {
    let p = all_levels(
        r#"struct Guard:
    id: Int
impl Guard:
    @noarc fn __drop__(mut self):
        print(self.id)
@noarc fn consume(move g: Guard):
    let other = move g
    print(other.id)
fn main():
    let a = Guard(7)
    consume(move a)
"#,
    );
    assert!(!p.functions["main"].hints.noarc);
    assert!(operations(&p, "main").any(|i| matches!(i, Op::Release(_))));
    assert_eq!(calls(&p, "main", "velo_unique_check"), 1);
    assert!(calls(&p, "consume", "velo_unique_destroy") > 0);
    assert!(operations(&p, "main").any(|i| matches!(i,Op::FuncAddr(f) if f=="Guard.__drop__")));
}

#[test]
fn even_forced_arc_inlining_cannot_introduce_refcounts() {
    let p = all_levels(
        r#"@inline(always)
fn normal() -> Int:
    let a = [10,20]
    return a[0]
@noarc fn main():
    print(normal())
"#,
    );
    assert!(operations(&p, "normal").any(|op| matches!(op, Op::Release(_))));
    assert!(operations(&p, "main").any(|op| matches!(op,Op::Call(id,_) if id=="normal")));
}

#[test]
fn explicit_loans_need_no_new_owner_or_allocations() {
    let p = all_levels(
        r#"@noarc fn main():
    var x = 10
    let p = ref mut x
    p = p + 2
    let q = ref x
    print(q)
"#,
    );
    assert_eq!(calls(&p, "main", "velo_unique_destroy"), 0);
    assert!(!operations(&p, "main").any(|op| matches!(op, Op::Stack { .. })));
}

#[test]
fn verifier_rejects_hidden_or_direct_arc_operations() {
    for op in [
        Op::Retain(0),
        Op::Release(0),
        Op::Runtime("velo_arc_retain".into(), vec![0], Ret::I32),
        Op::Runtime("velo_arc_release".into(), vec![0], Ret::I32),
    ] {
        let mut p = lower("@noarc fn main():\n    print(1)\n");
        let f = p.functions.get_mut("main").unwrap();
        f.blocks[0].insts.push(velo_ir::Inst {
            id: f.next_value,
            op,
        });
        f.next_value += 1;
        assert!(verify(&p).unwrap_err().contains("ARC operation in @noarc"));
    }
}
