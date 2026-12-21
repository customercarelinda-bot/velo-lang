//! Verify the source-level std.simd interface independently of the chosen instruction set.
use velo_ir::{Op, OptLevel, Program, SimdKind, SimdOp, lower_program};

fn compile(source: &str) -> Program {
    let module = velo_parser::parse(source).unwrap();
    let program = lower_program(&velo_sema::analyze(&module)).unwrap();
    velo_opt::verify(&program).unwrap();
    program
}

fn ops(program: &Program) -> impl Iterator<Item = &Op> {
    program
        .functions
        .values()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .map(|i| &i.op)
}

#[test]
fn num_reductions_lower_to_simd_without_arc() {
    let program = compile(
        "import std.num\nfn main():\n    print(num.ones(8).sum())\n    print(num.ones32(16).sum())\n",
    );
    for (name, kind) in [
        ("std.num.reduce64", SimdKind::F64x4),
        ("std.num.reduce32", SimdKind::F32x8),
    ] {
        let f = &program.functions[name];
        let mut reduced = false;
        for op in f
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .map(|inst| &inst.op)
        {
            assert!(
                !matches!(op, Op::Retain(_) | Op::Release(_)),
                "{name}: {op:?}"
            );
            assert!(
                !matches!(op, Op::Runtime(n,..) if matches!(n.as_str(), "velo_arc_retain" | "velo_arc_release"))
            );
            reduced |= matches!(op, Op::Simd(k, SimdOp::ReduceSum, _) if *k == kind);
        }
        assert!(reduced, "missing SIMD reduction in {name}");
    }
}

#[test]
fn intrinsic_calls_lower_to_native_values_at_all_levels() {
    let source = include_str!("../../../examples/stdlib_tests/simd.vl");
    let original = compile(source);
    for level in [OptLevel::O0, OptLevel::O1, OptLevel::O2, OptLevel::O3] {
        let mut program = original.clone();
        velo_opt::optimize(&mut program, level).unwrap();
        assert!(!program.functions.keys().any(|s| s.starts_with("std.simd.")));
        for shape in [
            SimdKind::F64x4,
            SimdKind::F32x8,
            SimdKind::I64x4,
            SimdKind::I32x8,
            SimdKind::U8x16,
        ] {
            for op in [SimdOp::Load, SimdOp::Store, SimdOp::ReduceSum] {
                assert!(
                    ops(&program).any(|i| matches!(i,
                        Op::Simd(k, o, args) if *k == shape && *o == op && args.len() == op.arity()
                    )),
                    "{level:?}: {shape:?}.{op:?}"
                );
            }
        }
    }
}

#[test]
fn vector_result_slot_and_copy_use_no_arc_or_heap_abi() {
    let program = compile(
        r#"from std.simd import i64x4
fn double(x: i64x4) -> i64x4:
    return x + x
fn main():
    var x = i64x4.splat(42)
    let original = x
    x = double(x)
    print(original.reduce_sum())
"#,
    );
    let f = &program.functions["double"];
    assert_eq!(f.blocks[0].params.len(), 2, "parameter and return slot");
    assert!(ops(&program).any(|op| matches!(
        op,
        Op::Stack {
            size: 32,
            align: 32
        }
    )));
    assert!(ops(&program).any(|op| matches!(op, Op::Simd(_, SimdOp::Copy, _))));
    for op in ops(&program) {
        assert!(!matches!(op, Op::Retain(_) | Op::Release(_)));
        assert!(
            !matches!(op, Op::Runtime(n,..) if n == "velo_record_new" || n.starts_with("velo_words"))
        );
    }
}

#[test]
fn simd_guards_are_independent_of_single_index_opt_out() {
    let program = compile(
        r#"from std.simd import f64x4
fn read(x: Vec[Float], index: Int) -> Float:
    return f64x4.load_aligned(x, index).reduce_sum()
fn main():
    print(read([1.0, 2.0, 3.0, 4.0], 0))
"#,
    );
    let mut program = program;
    velo_opt::optimize_with_options(
        &mut program,
        OptLevel::O3,
        velo_opt::Options {
            unchecked_bounds: true,
            verify_each: true,
            ..Default::default()
        },
    )
    .unwrap();
    for msg in [
        "SIMD access out of bounds",
        "SIMD offset is not lane-aligned",
    ] {
        assert!(ops(&program).any(|op| matches!(op, Op::Data(s) if s == msg.as_bytes())));
    }
}
