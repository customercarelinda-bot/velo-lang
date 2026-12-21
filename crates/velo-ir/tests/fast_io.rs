use velo_ir::{Bin, Op, Width, lower_program};

#[test]
fn prelude_scan_uses_the_shared_stream_and_direct_unpack() {
    let ast = velo_parser::parse(
        "fn main():\n    a, b = scan.i64(2)\n    n = scan.i64()\n    print(a + b + n)",
    )
    .unwrap();
    let analysis = velo_sema::analyze(&ast);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let p = lower_program(&analysis).unwrap();
    velo_opt::verify(&p).unwrap();
    let ops = p.functions["main"].blocks.iter().flat_map(|b| &b.insts);
    let pack = ops
        .clone()
        .find_map(|i| match &i.op {
            Op::Runtime(name, args, _) if name == "velo_scanner_pack" => Some(args),
            _ => None,
        })
        .unwrap();
    assert!(
        ops.clone()
            .any(|i| i.id == pack[0] && matches!(i.op, Op::Const(0)))
    );
    assert!(
        ops.clone()
            .any(|i| i.id == pack[1] && matches!(i.op, Op::Stack { size: 8, .. }))
    );
    assert!(ops.clone().any(
        |i| matches!(&i.op, Op::Runtime(n, args, _) if n=="velo_std_input_int" && args.is_empty())
    ));
    assert!(!ops.clone().any(|i| matches!(&i.op, Op::Runtime(n,..) if n=="velo_record_new" || n.starts_with("velo_words"))));
}

#[test]
fn batch_scanner_unpack_uses_one_call_and_three_output_slots() {
    let ast = velo_parser::parse(
        r#"from std.io import FastScanner
fn main():
    sc = FastScanner.stdin()
    a, b, c, d = sc.next_i64(2 * 2)
    x = sc.next_i64()
    print(a + b + c + d + x)"#,
    )
    .unwrap();
    let analysis = velo_sema::analyze(&ast);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let p = lower_program(&analysis).unwrap();
    velo_opt::verify(&p).unwrap();
    let ops = p.functions["main"].blocks.iter().flat_map(|b| &b.insts);
    let mut calls = ops.clone().filter_map(|i| match &i.op {
        Op::Runtime(name, args, _) if name == "velo_scanner_pack" => Some(args),
        _ => None,
    });
    let args = calls.next().unwrap();
    assert!(calls.next().is_none());
    assert_eq!(args.len(), 3);
    assert!(
        !ops.clone()
            .any(|i| matches!(i.op, Op::Binary(Bin::Mul, ..)))
    );
    assert!(
        ops.clone()
            .any(|i| i.id == args[2] && matches!(i.op, Op::Const(4)))
    );
    assert!(
        ops.clone()
            .any(|i| i.id == args[1] && matches!(i.op, Op::Stack { size: 24, align: 8 }))
    );
    assert_eq!(
        ops.clone()
            .filter(|i| matches!(i.op,Op::Load(ptr,_,Width::I64) if ptr==args[1]))
            .count(),
        3
    );
    assert!(!ops.clone().any(|i| matches!(&i.op, Op::Runtime(n,..) if n=="velo_record_new" || n.starts_with("velo_words"))));
    assert!(
        ops.clone()
            .any(|i| matches!(&i.op,Op::Runtime(n,..) if n=="velo_std_scanner_int"))
    );
}
