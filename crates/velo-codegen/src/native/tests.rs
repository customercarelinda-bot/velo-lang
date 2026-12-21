use super::*;
mod bitwise;
mod cache;
mod vectors;
use cranelift_module::FuncOrDataId;
use object::{Object, ObjectSymbol};
use velo_ir::{BasicBlock, Bin, Function, Inst, Op, Ret, Term, Value, Width};

fn block(params: &[Value], first: Value, ops: Vec<Op>, term: Term) -> BasicBlock {
    let insts = (first..).zip(ops).map(|(id, op)| Inst { id, op }).collect();
    BasicBlock {
        cold: false,
        params: params.to_owned(),
        insts,
        term,
    }
}

fn function(blocks: Vec<BasicBlock>) -> Function {
    let last = blocks
        .iter()
        .flat_map(|b| {
            b.params
                .iter()
                .copied()
                .chain(b.insts.iter().map(|ins| ins.id))
        })
        .max();
    Function {
        module: String::new(),
        inline: false,
        hints: Default::default(),
        blocks,
        next_value: last.map_or(0, |v| v + 1),
    }
}

fn single(ops: Vec<Op>) -> Program {
    let result = (ops.len() - 1) as Value;
    let main = function(vec![block(&[], 0, ops, Term::Return(result))]);
    Program {
        functions: BTreeMap::from([("main".into(), main)]),
    }
}

// 测试直接调用返回 i64 的内部 main，验证结果而不依赖 stdout。
fn eval(program: &Program) -> i64 {
    let mut builder = JITBuilder::new(default_libcall_names()).unwrap();
    builder.symbols(velo_rt::runtime_symbols());
    let mut module = JITModule::new(builder);
    compile(
        &mut module,
        program,
        &SourceMap::new(),
        &mut Listings::default(),
        None,
    )
    .unwrap();
    module.finalize_definitions().unwrap();
    let pos = program.functions.keys().position(|s| s == "main").unwrap();
    let Some(FuncOrDataId::Func(id)) = module.get_name(&format!("velo_fn_{pos}")) else {
        panic!("missing main")
    };
    // SAFETY: 以下用例构造的 main 均为无参数、返回单字的受信函数，未保留指针。
    unsafe {
        let entry: unsafe extern "C" fn() -> i64 =
            std::mem::transmute(module.get_finalized_function(id));
        velo_rt::velo_error_clear();
        let out = entry();
        module.free_memory();
        assert_eq!(velo_rt::take_error(), None);
        out
    }
}

fn binary(op: Bin, x: i64, y: i64) -> Program {
    single(vec![Op::Const(x), Op::Const(y), Op::Binary(op, 0, 1)])
}

#[test]
fn signed_and_unsigned_words() {
    use Bin::*;
    for (op, x, y, expected) in [
        (Add, 33, -2, 31),
        (Sub, -9, 20, -29),
        (Mul, -6, 7, -42),
        (Div, -7, 2, -3),
        (Rem, -7, 2, -1),
        (UAdd, i64::MAX, 1, i64::MIN),
        (USub, i64::MIN, 1, i64::MAX),
        (UMul, i64::MAX, 2, -2),
        (UDiv, -1, 2, i64::MAX),
        (URem, -1, 2, 1),
        (Lt, -1, 0, 1),
        (Ult, -1, 0, 0),
        (Uge, -1, 0, 1),
        (And, 0x15, 0x37, 0x15),
        (Or, 0x80, 0x37, 0xb7),
    ] {
        assert_eq!(eval(&binary(op, x, y)), expected, "{op:?}");
    }
}

#[test]
fn ieee_float_bits_and_nan_comparisons() {
    use Bin::*;
    let bits = |n: f64| n.to_bits() as i64;
    for (op, x, y, expected) in [
        (FAdd, 3.5, 2.0, bits(5.5)),
        (FSub, -1.25, 3.0, bits(-4.25)),
        (FMul, 0.0, -2.0, bits(-0.0)),
        (FDiv, 1.0, 0.0, bits(f64::INFINITY)),
        (FEq, -0.0, 0.0, 1),
        (FNe, f64::NAN, 0.0, 1),
        (FLe, f64::NAN, 0.0, 0),
        (FGt, 2.0, 1.0, 1),
    ] {
        assert_eq!(eval(&binary(op, bits(x), bits(y))), expected, "{op:?}");
    }
}

#[test]
fn recursive_direct_calls_reuse_imports() {
    use Op::*;
    let mut p = single(vec![Const(15), Call("fib".into(), vec![0])]);
    let fib = function(vec![
        block(
            &[0],
            1,
            vec![Const(2), Binary(Bin::Lt, 0, 1)],
            Term::Branch(2, 1, vec![], 2, vec![]),
        ),
        block(&[], 0, vec![], Term::Return(0)),
        block(
            &[],
            3,
            vec![
                Const(1),
                Binary(Bin::Sub, 0, 3),
                Call("fib".into(), vec![4]),
                Binary(Bin::Sub, 0, 1),
                Call("fib".into(), vec![6]),
                Binary(Bin::Add, 5, 7),
            ],
            Term::Return(8),
        ),
    ]);
    p.functions.insert("fib".into(), fib);
    assert_eq!(eval(&p), 610);
    let mut frames = source();
    frames.insert(
        "fib".into(),
        velo_rt::Frame {
            function: "fib".into(),
            file: "src/test.vl".into(),
            line: 11,
            column: 1,
        },
    );
    unsafe { run_jit_with_frames(&p, &frames) }.unwrap();
}

#[test]
fn floating_point_runtime_abi_round_trip() {
    use Op::*;
    let bits = 42.25f64.to_bits() as i64;
    let p = single(vec![
        Data(b"answer".to_vec()),
        Const(6),
        Runtime("velo_str_new".into(), vec![0, 1], Ret::I64),
        Runtime("velo_map_str_f64_new".into(), vec![], Ret::I64),
        Const(bits),
        Runtime("velo_map_str_f64_insert".into(), vec![3, 2, 4], Ret::I32),
        Stack { size: 8, align: 8 },
        Runtime("velo_map_str_f64_get".into(), vec![3, 2, 6], Ret::I32),
        Release(2),
        Release(3),
        Load(6, 0, Width::I64),
    ]);
    assert_eq!(eval(&p), bits);
}

#[test]
fn indirect_method_with_stack_environment() {
    use Op::*;
    let mut p = single(vec![
        Stack {
            size: 16,
            align: 32,
        },
        FuncAddr("对象::加法[i64]".into()),
        Store(0, 0, 1, Width::I64),
        Const(40),
        Store(0, 8, 3, Width::I64),
        Load(0, 0, Width::I64),
        Const(2),
        Indirect(5, vec![0, 6]),
    ]);
    let method = function(vec![block(
        &[0, 1],
        2,
        vec![Load(0, 8, Width::I64), Binary(Bin::Add, 2, 1)],
        Term::Return(3),
    )]);
    p.functions.insert("对象::加法[i64]".into(), method);
    assert_eq!(eval(&p), 42);
    emit_object(&p, OptLevel::O2).unwrap();
}

#[test]
fn stack_overalignment_and_zero_extension() {
    use Op::*;
    let p = single(vec![
        Stack {
            size: 8192,
            align: 4096,
        },
        Const(4095),
        Binary(Bin::And, 0, 1),
        Const(-1),
        Store(0, 8191, 3, Width::U8),
        Store(0, 4, 3, Width::U32),
        Load(0, 8191, Width::U8),
        Load(0, 4, Width::U32),
        Binary(Bin::Add, 6, 7),
        Binary(Bin::Add, 8, 2),
    ]);
    assert_eq!(eval(&p), 255 + u32::MAX as i64);
    unsafe { run_jit(&p) }.unwrap();
}

#[test]
fn phi_loop_out_of_order_with_dead_block() {
    use Op::*;
    let main = function(vec![
        block(
            &[],
            0,
            vec![Const(0), Const(10), Const(1)],
            Term::Jump(3, vec![0, 0]),
        ),
        block(
            &[],
            6,
            vec![Binary(Bin::Add, 3, 2), Binary(Bin::Add, 4, 6)],
            Term::Jump(3, vec![6, 7]),
        ),
        block(&[], 0, vec![], Term::Return(4)),
        block(
            &[3, 4],
            5,
            vec![Binary(Bin::Lt, 3, 1)],
            Term::Branch(5, 1, vec![], 2, vec![]),
        ),
        block(&[], 0, vec![], Term::Unreachable),
    ]);
    let p = Program {
        functions: BTreeMap::from([("main".into(), main)]),
    };
    assert_eq!(eval(&p), 55);
}

#[test]
fn switch_checks_full_word_before_narrowing() {
    let mut p = single(vec![Op::Const(0), Op::Call("select".into(), vec![0])]);
    let select = function(vec![
        block(
            &[0],
            1,
            vec![],
            Term::Switch {
                index: 0,
                targets: vec![1, 2, 1, 2],
                default: 3,
            },
        ),
        block(&[], 1, vec![Op::Const(42)], Term::Return(1)),
        block(&[], 2, vec![Op::Const(17)], Term::Return(2)),
        block(&[], 3, vec![Op::Const(-1)], Term::Return(3)),
    ]);
    p.functions.insert("select".into(), select);
    for (index, expected) in [(0, 42), (3, 17), (4, -1), (-1, -1), (1 << 32, -1)] {
        p.functions.get_mut("main").unwrap().blocks[0].insts[0].op = Op::Const(index);
        assert_eq!(eval(&p), expected);
    }
    emit_object(&p, OptLevel::O3).unwrap();
}

fn arc_program() -> Program {
    use Op::*;
    single(vec![
        Data(vec![]),
        Const(0),
        Runtime("velo_str_new".into(), vec![0, 1], Ret::I64),
        Retain(2),
        Runtime("velo_arc_strong_count".into(), vec![2], Ret::I64),
        Release(2),
        Release(2),
        Binary(Bin::Add, 4, 6),
    ])
}

#[test]
fn runtime_arc_and_empty_data() {
    let p = arc_program();
    assert_eq!(eval(&p), 2);
    unsafe { run_jit(&p) }.unwrap();
}

#[test]
fn all_runtime_symbols_require_matching_abi() {
    for (name, _) in velo_rt::runtime_symbols() {
        assert!(abi::contract(name).is_some(), "{name}");
    }
    for (name, ret) in [
        ("velo_unregistered", Ret::I64),
        ("velo_arc_retain", Ret::I32),
        ("velo_error_code", Ret::I64),
        ("velo_words_len", Ret::I64),
    ] {
        let p = single(vec![Op::Runtime(name.into(), vec![], ret)]);
        assert!(emit_object(&p, OptLevel::O0).unwrap_err().contains(name));
    }
    let wrong_width = single(vec![
        Op::Const(1),
        Op::Runtime("velo_words_len".into(), vec![0], Ret::I32),
    ]);
    assert!(
        emit_object(&wrong_width, OptLevel::O3)
            .unwrap_err()
            .contains("velo_words_len")
    );
}

fn source() -> SourceMap {
    [("main", 2), ("fail", 7)]
        .into_iter()
        .map(|(name, line)| {
            (
                name.into(),
                velo_rt::Frame {
                    function: name.into(),
                    file: "src/test.vl".into(),
                    line,
                    column: 5,
                },
            )
        })
        .collect()
}

#[test]
fn enabling_diagnostics_does_not_change_native_text_sections() {
    use object::{ObjectSection, SectionKind};
    let text = |bytes: &[u8]| {
        object::File::parse(bytes)
            .unwrap()
            .sections()
            .filter(|s| s.kind() == SectionKind::Text)
            .flat_map(|s| s.data().unwrap().to_vec())
            .collect::<Vec<_>>()
    };
    let p = arc_program();
    let frames = source();
    for level in [OptLevel::O0, OptLevel::O3] {
        let regular = emit_object_with_frames(&p, level, &frames).unwrap();
        let mut listings = Listings::new(true, true);
        listings.capture_ir(&p, level, &frames);
        let verbose =
            emit_object_for_build(&p, level, &frames, &mut listings, TargetCpu::Generic, None)
                .unwrap();
        let expected = text(&regular);
        assert!(!expected.is_empty());
        assert_eq!(expected, text(&verbose));
        assert!(listings.clif.unwrap().contains("@0002"));
        assert!(listings.assembly.unwrap().contains("# @0002 "));
    }
}

#[test]
fn aot_exports_entry_and_imports_static_runtime_at_all_levels() {
    for level in [OptLevel::O0, OptLevel::O1, OptLevel::O2, OptLevel::O3] {
        let bytes = emit_object_with_frames(&arc_program(), level, &source()).unwrap();
        let file = object::File::parse(bytes.as_slice()).unwrap();
        assert!(
            file.symbols()
                .any(|s| s.is_definition() && matches!(s.name(), Ok("velo_main" | "_velo_main")))
        );
        for name in ["velo_frame_push", "velo_frame_pop", "velo_arc_release"] {
            assert!(
                file.symbols().any(|s| s.is_undefined()
                    && s.name()
                        .ok()
                        .is_some_and(|n| n.trim_start_matches('_') == name)),
                "{name}"
            );
        }
    }
}

#[test]
fn runtime_errors_capture_frames_and_pop_before_next_execution() {
    let mut p = single(vec![Op::Call("fail".into(), vec![])]);
    let fail = single(vec![
        Op::Const(-2),
        Op::Data(b"oops".to_vec()),
        Op::Const(4),
        Op::Runtime("velo_error_set".into(), vec![0, 1, 2], Ret::I32),
    ]);
    p.functions
        .insert("fail".into(), fail.functions["main"].clone());
    for _ in 0..2 {
        let error = unsafe { run_jit_with_frames(&p, &source()) }.unwrap_err();
        assert_eq!(
            error,
            "Velo Bounds (-2): oops\n    at fail (src/test.vl:7:5)\n    at main (src/test.vl:2:5)"
        );
    }
}

#[test]
fn checked_integer_traps_use_velo_panic() {
    const CASE: &str = "VELO_NATIVE_TRAP_CASE";
    let cases = [
        (Bin::Add, i64::MAX, 1, "overflow"),
        (Bin::Rem, i64::MIN, -1, "overflow"),
        (Bin::UDiv, 9, 0, "division by zero"),
    ];
    if let Ok(n) = std::env::var(CASE) {
        let (op, x, y, _) = cases[n.parse::<usize>().unwrap()];
        unsafe { run_jit_with_frames(&binary(op, x, y), &source()) }.unwrap();
        panic!("expected Velo trap");
    }
    for (n, (_, _, _, message)) in cases.iter().enumerate() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "native::tests::checked_integer_traps_use_velo_panic",
                "--nocapture",
            ])
            .env(CASE, n.to_string())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(101), "{stderr}");
        assert!(
            stderr.contains(&format!("Velo Panic (-10): integer {message}")),
            "{stderr}"
        );
        assert!(stderr.contains("at main (src/test.vl:2:5)"), "{stderr}");
    }
}
