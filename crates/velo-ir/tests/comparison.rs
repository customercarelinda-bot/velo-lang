//! V5 expressions are control flow in the unoptimised IR as well.
use velo_ir::{Op, OptLevel, Program, lower_program};

fn check(src: &str) -> Program {
    let module = velo_parser::parse(src).unwrap();
    let sema = velo_sema::analyze(&module);
    assert!(sema.diagnostics.is_empty(), "{:?}", sema.diagnostics);
    let p = lower_program(&sema).unwrap();
    velo_opt::verify(&p).unwrap();
    p
}

fn ops<'p>(p: &'p Program, name: &str) -> impl Iterator<Item = &'p Op> {
    p.functions[name]
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter().map(|i| &i.op))
}

#[test]
fn sample_uses_hash_lookups_without_option_wrappers() {
    let mut p = check(include_str!("../../../examples/phase42/syntax.vl"));
    assert_eq!(
        ops(&p, "membership")
            .filter(|op| matches!(op, Op::Runtime(n,..) if n == "velo_dict_get"))
            .count(),
        5
    );
    assert!(
        !ops(&p, "health")
            .any(|op| matches!(op, Op::Runtime(n,..) if n.starts_with("velo_record_new")))
    );
    velo_opt::optimize(&mut p, OptLevel::O3).unwrap();
    velo_opt::verify(&p).unwrap();
}

#[test]
fn comparisons_fold_in_constants_and_call_middle_once_at_runtime() {
    let p = check(
        "const OK: Bool = 3 < 2 < 1 / 0\nfn middle() -> Int:\n    return 1\nfn main():\n    print(0 < middle() <= 3 and not OK)\n",
    );
    assert_eq!(
        ops(&p, "main")
            .filter(|op| matches!(op, Op::Call(n, _) if n == "middle"))
            .count(),
        1
    );
}

#[test]
fn rejects_non_optional_access_and_mismatched_link_types() {
    for expr in [
        "1 ?? 0",
        "Some(1) ?? false",
        "Some(1)?.x",
        "1 < 2 < false",
        "0 in [true]",
        "1 not in 2",
    ] {
        let src = format!("fn main():\n    let invalid = {expr}\n");
        let module = velo_parser::parse(&src).unwrap();
        assert!(
            !velo_sema::analyze(&module).diagnostics.is_empty(),
            "{expr}"
        );
    }
}

#[test]
fn scalar_noarc_chain_has_no_arc_instructions() {
    let p = check(
        "struct Target:\n    hp: Int\n@noarc\nfn alive(ref target: Option[Target]) -> Bool:\n    return 0 < (target?.hp ?? 0) <= 100\nfn main():\n    let target = Some(Target(4))\n    print(alive(ref target))\n",
    );
    for op in ops(&p, "alive") {
        assert!(!matches!(op, Op::Retain(_) | Op::Release(_)));
        assert!(
            !matches!(op, Op::Runtime(n,..) if n == "velo_arc_retain" || n == "velo_arc_release")
        );
    }
}
