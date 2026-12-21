use velo_ir::{Bin, Op, OptLevel, Program, Term, lower_program};
use velo_opt::{optimize, verify};

fn lower(source: &str) -> Program {
    let module = velo_parser::parse(source).unwrap();
    let result = velo_sema::analyze(&module);
    assert!(result.diagnostics.is_empty(), "{:#?}", result.diagnostics);
    let program = lower_program(&result).unwrap();
    verify(&program).unwrap();
    let mut optimized = program.clone();
    optimize(&mut optimized, OptLevel::O3).unwrap();
    verify(&optimized).unwrap();
    program
}

fn count_calls(program: &Program, name: &str) -> usize {
    program.functions["main"]
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|inst| matches!(&inst.op, Op::Runtime(n, ..) | Op::Call(n, _) if n == name))
        .count()
}

#[test]
fn scalar_repeat_evaluates_both_operands_once_without_a_singleton_list() {
    let p = lower(
        "fn seed() -> Int:\n    return 1\nfn count() -> Int:\n    return 8\nfn main():\n    let xs = [seed()] * count()\n    print(xs.len())",
    );
    assert_eq!(count_calls(&p, "seed"), 1);
    assert_eq!(count_calls(&p, "count"), 1);
    assert_eq!(count_calls(&p, "velo_words_filled"), 1);
    assert_eq!(count_calls(&p, "velo_words_push"), 0);
    assert_eq!(count_calls(&p, "velo_words_with_capacity"), 0);
}

#[test]
fn filtered_comprehensions_emit_direct_preallocated_loops() {
    let p = lower(
        "fn main():\n    let xs = [i * i for i in 1..=8 if i > 2]\n    let d = {i: i * i for i in xs}\n    print(d.len())",
    );
    assert_eq!(p.functions.len(), 1);
    assert_eq!(count_calls(&p, "velo_words_with_capacity"), 1);
    assert_eq!(count_calls(&p, "velo_dict_with_capacity"), 1);
    assert_eq!(count_calls(&p, "velo_words_push"), 1);
    assert_eq!(count_calls(&p, "velo_dict_insert"), 1);
    let blocks = &p.functions["main"].blocks;
    assert!(
        blocks
            .iter()
            .flat_map(|b| &b.insts)
            .all(|i| !matches!(&i.op, Op::Indirect(..) | Op::FuncAddr(_)))
    );
    // 区间长度的空/非空分支也会向编号较小的合流块跳转，只有循环头才接收递增值。
    let back_edges = blocks.iter().enumerate().filter(|(n, b)| {
        let Term::Jump(target, xs) = &b.term else {
            return false;
        };
        *target < *n
            && b.insts.iter().any(|i| {
                matches!(i.op, Op::Binary(Bin::Add, lhs, _)
                if xs.contains(&i.id) && blocks[*target].params.contains(&lhs))
            })
    });
    assert_eq!(back_edges.count(), 2);
}

#[test]
fn ordinary_range_for_needs_no_runtime_iterator_or_vector() {
    let p = lower(
        "fn main():\n    var s = 0\n    for i in 0..=10:\n        if i == 3:\n            continue\n        if i > 6:\n            break\n        s = s + i\n    print(s)",
    );
    assert!(
        p.functions["main"]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .all(|i| !matches!(&i.op, Op::Runtime(name, ..) if name.starts_with("velo_words_")))
    );
}

#[test]
fn map_iteration_unpacks_directly_from_a_cursor() {
    let p = lower(
        "fn main():\n    let items = {1: 2, 3: 4}\n    let d = {v: k for (k, v) in items}\n    print(d.len())",
    );
    assert_eq!(count_calls(&p, "velo_dict_with_capacity"), 2);
    assert_eq!(count_calls(&p, "velo_dict_next"), 1);
    assert_eq!(count_calls(&p, "velo_record_new"), 0);
    assert_eq!(count_calls(&p, "velo_words_with_capacity"), 0);
}
