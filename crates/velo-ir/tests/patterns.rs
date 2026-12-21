mod tests {
    use velo_ir::*;
    use velo_opt::{optimize, verify};

    fn lower(source: &str) -> Program {
        let module = velo_parser::parse(source).unwrap();
        let analysis = velo_sema::analyze(&module);
        assert!(
            analysis.diagnostics.is_empty(),
            "{:?}",
            analysis.diagnostics
        );
        let mut program = lower_program(&analysis).unwrap();
        verify(&program).unwrap();
        optimize(&mut program, OptLevel::O3).unwrap();
        verify(&program).unwrap();
        program
    }

    fn ops(f: &Function) -> impl Iterator<Item = &Op> {
        f.blocks.iter().flat_map(|b| b.insts.iter().map(|i| &i.op))
    }

    #[test]
    fn map_lookup_match_reads_only_a_successful_slot_and_never_boxes() {
        let p = lower(
            r#"@inline(never)
fn lookup(m: Map[Int, Int], key:Int) -> Int:
    var answer=0
    match m.get(key):
        case Some(n):
            answer=n
        case none:
            return -1
    match m[key]:
        case none:
            return -2
        case Some(x):
            answer=answer+x
    return answer
fn main():
    let m:Map[Int,Int]=Map.new()
    m.insert(1,42)
    print(lookup(m,1))
"#,
        );
        let f = &p.functions["lookup"];
        assert!(!ops(f).any(|op| matches!(op,Op::Runtime(name,..) if name=="velo_record_new")));
        let mut lookups = 0;
        for block in &f.blocks {
            for i in &block.insts {
                let Op::Runtime(name, inputs, ..) = &i.op else {
                    continue;
                };
                if name != "velo_dict_get" {
                    continue;
                }
                lookups += 1;
                let slot = inputs[2];
                let Term::Branch(status, miss, _, hit, _) = block.term else {
                    panic!("map status not used directly")
                };
                assert_eq!(status, i.id);
                let reads = |b: usize| {
                    f.blocks[b]
                        .insts
                        .iter()
                        .any(|i| matches!(i.op,Op::Load(v,0,Width::I64) if v==slot))
                };
                assert!(!reads(miss));
                assert!(reads(hit));
            }
        }
        assert_eq!(lookups, 2);
    }

    #[test]
    fn escaping_lookup_result_keeps_owned_variant() {
        let p = lower(
            r#"@inline(never)
fn lookup(m:Map[Int,Int],key:Int)->Option[Int]:
    return m.get(key)
fn main():
    let m:Map[Int,Int]=Map.new()
    match lookup(m,0):
        case Some(v):
            print(v)
        case none:
            print(-1)
"#,
        );
        assert!(
            ops(&p.functions["lookup"])
                .any(|op| matches!(op,Op::Runtime(name,..) if name=="velo_record_new"))
        );
    }

    #[test]
    fn enum_dispatches_by_tag_and_reads_payload_only_in_its_arm() {
        let p = lower(include_str!("../../../examples/stage6/match.vl"));
        let f = &p.functions["code"];
        let Term::Switch { targets, .. } = &f.blocks[0].term else {
            panic!("missing enum switch")
        };
        assert_eq!(targets.len(), 4);
        let reads_payload = |id: usize| {
            f.blocks[id]
                .insts
                .iter()
                .any(|i| matches!(i.op, Op::Load(_, 24, _)))
        };
        assert!(!reads_payload(0));
        assert_eq!(targets.iter().filter(|&&id| reads_payload(id)).count(), 2);
    }

    #[test]
    fn shifted_uint_table_checks_lower_bound_and_routes_holes_to_fallback() {
        let p = lower(
            r#"fn choose(n: UInt) -> Int:
    match n:
        case 18446744073709551613:
            return 1
        case 18446744073709551615:
            return 2
        case _:
            return 0
fn main():
    print(choose(2))
"#,
        );
        let f = &p.functions["choose"];
        let Term::Branch(_, pass, _, fallback, _) = f.blocks[0].term else {
            panic!("missing bound check")
        };
        let Term::Switch {
            targets, default, ..
        } = &f.blocks[pass].term
        else {
            panic!("missing integer switch")
        };
        assert_eq!(targets.len(), 3);
        assert_eq!(*default, fallback);
        assert_eq!(targets[1], fallback);
        assert!(ops(f).any(|op| matches!(op, Op::Binary(Bin::Uge, _, _))));
        assert!(ops(f).any(|op| matches!(op, Op::Binary(Bin::USub, _, _))));
    }

    #[test]
    fn sparse_keys_do_not_allocate_a_table() {
        let p = lower(
            r#"fn choose(n: Int) -> Int:
    match n:
        case 0:
            return 1
        case 1_000_000:
            return 2
        case _:
            return 0
fn main():
    print(choose(2))
"#,
        );
        let f = &p.functions["choose"];
        assert!(
            f.blocks
                .iter()
                .all(|b| !matches!(b.term, Term::Switch { .. }))
        );
        assert_eq!(
            ops(f)
                .filter(|op| matches!(op, Op::Binary(Bin::Eq, _, _)))
                .count(),
            2
        );
    }

    #[test]
    fn nested_imported_constructor_tests_each_tag_before_accessing_its_payload() {
        let p = lower(
            r#"from std.option import Some as Present
fn inspect(x: Option[Option[Bool]]) -> Int:
    match x:
        case Present(Present(true)):
            return 1
        case _:
            return 0
fn main():
    print(inspect(none))
"#,
        );
        let f = &p.functions["inspect"];
        let mut block = &f.blocks[0];
        assert!(
            !block
                .insts
                .iter()
                .any(|i| matches!(i.op, Op::Load(_, 24, _)))
        );
        for _ in 0..2 {
            assert!(
                block
                    .insts
                    .iter()
                    .any(|i| matches!(i.op, Op::Load(_, 16, _)))
            );
            let Term::Branch(_, matched, _, _, _) = block.term else {
                panic!("missing tag test")
            };
            block = &f.blocks[matched];
            assert!(
                block
                    .insts
                    .iter()
                    .any(|i| matches!(i.op, Op::Load(_, 24, _)))
            );
        }
    }

    #[test]
    fn guard_releases_owned_binding_on_both_paths_and_joins_mutations() {
        let p = lower(
            r#"enum Token:
    Data(String)
    Empty
fn size(x: Token) -> Int:
    var n = 0
    match x:
        case Token.Data(s) if s == "yes":
            n = 1
        case _:
            n = 2
    return n
fn main():
    print(size(Token.Data("no")))
"#,
        );
        let f = &p.functions["size"];
        let guard = f
            .blocks
            .iter()
            .find(|b| {
                b.insts
                    .iter()
                    .any(|i| matches!(&i.op, Op::Runtime(name, ..) if name == "velo_str_compare"))
            })
            .unwrap();
        let Term::Branch(_, yes, _, no, _) = guard.term else {
            panic!("missing guard")
        };
        for id in [yes, no] {
            assert!(
                f.blocks[id]
                    .insts
                    .iter()
                    .any(|i| matches!(i.op, Op::Release(_)))
            );
        }
        assert!(
            f.blocks
                .iter()
                .any(|b| matches!(b.term, Term::Return(v) if b.params.contains(&v)))
        );
    }

    #[test]
    fn unmatched_error_flows_to_outer_handler() {
        let p = lower(
            r#"fn run(s: String):
    try:
        try:
            raise s
        catch "skip":
            print(1)
    catch err:
        print(err)
fn main():
    run("fail")
"#,
        );
        let f = &p.functions["run"];
        assert!(ops(f).any(|op| matches!(op, Op::Runtime(n, ..) if n == "velo_str_compare")));
        assert!(!f.blocks.iter().any(|b| matches!(b.term, Term::Unreachable)));
    }
}
