//! Exercise actual Wasm bytes with the pure-Rust interpreter. No host runtime
//! is installed for these exports, including modules containing indirect calls.
use std::collections::BTreeMap;
use velo_ir::{BasicBlock, Bin, Function, Inst, Op, Program, Ret, SimdKind, SimdOp, Term, Width};
use velo_wasm::{Mode, lower, lower_typed};
use wasm_encoder::ValType;
use wasmi::{Engine, Instance, Linker, Module, Store};

fn block(params: &[u32], first: u32, ops: Vec<Op>, term: Term) -> BasicBlock {
    BasicBlock {
        cold: false,
        params: params.to_vec(),
        insts: ops
            .into_iter()
            .enumerate()
            .map(|(i, op)| Inst {
                id: first + i as u32,
                op,
            })
            .collect(),
        term,
    }
}
fn func(blocks: Vec<BasicBlock>) -> Function {
    let next_value = blocks
        .iter()
        .flat_map(|b| b.params.iter().copied().chain(b.insts.iter().map(|i| i.id)))
        .max()
        .unwrap_or(0)
        + 1;
    Function {
        blocks,
        next_value,
        ..Function::default()
    }
}
fn library(f: Function) -> Program {
    Program {
        functions: BTreeMap::from([("compute".into(), f)]),
    }
}
fn exports() -> BTreeMap<String, String> {
    BTreeMap::from([("compute".into(), "answer".into())])
}
fn load(bytes: &[u8]) -> (Store<()>, Instance) {
    let engine = Engine::default();
    let m = Module::new(&engine, bytes).unwrap();
    assert_eq!(m.imports().count(), 0);
    let mut s = Store::new(&engine, ());
    let i = Linker::<()>::new(&engine)
        .instantiate(&mut s, &m)
        .unwrap()
        .start(&mut s)
        .unwrap();
    (s, i)
}
fn instantiate(program: &Program) -> (Store<()>, Instance) {
    let bytes = lower(program, Mode::Standalone, &exports()).unwrap();
    assert_eq!(bytes, lower(program, Mode::Standalone, &exports()).unwrap());
    load(&bytes)
}

#[test]
fn browser_game_yields_before_each_poll_and_keeps_loop_state() {
    let f = func(vec![
        block(
            &[],
            0,
            vec![
                Op::Const(1),
                Op::Stack { size: 8, align: 8 },
                Op::Store(1, 0, 0, Width::I64),
                Op::Runtime("velo_game_init".into(), vec![], Ret::Void),
            ],
            Term::Jump(1, vec![0]),
        ),
        block(
            &[4],
            5,
            vec![Op::Runtime("velo_game_next_frame".into(), vec![], Ret::I64)],
            Term::Branch(5, 2, vec![], 3, vec![]),
        ),
        block(
            &[],
            6,
            vec![
                Op::Load(1, 0, Width::I64),
                Op::Binary(Bin::Add, 4, 6),
                Op::Runtime("velo_game_show".into(), vec![7], Ret::Void),
            ],
            Term::Jump(1, vec![7]),
        ),
        block(&[], 9, vec![], Term::Return(4)),
    ]);
    let program = Program {
        functions: BTreeMap::from([("main".into(), f)]),
    };
    let bytes = lower(&program, Mode::Game, &BTreeMap::new()).unwrap();
    assert!(velo_wasm::validate_game_imports(&bytes, "").is_err());
    let engine = Engine::default();
    let mut linker = Linker::<Vec<i64>>::new(&engine);
    linker
        .func_wrap(
            "game",
            "velo_game_init",
            |mut c: wasmi::Caller<'_, Vec<i64>>| {
                c.data_mut().push(0);
                0i64
            },
        )
        .unwrap();
    linker
        .func_wrap(
            "game",
            "velo_game_next_frame",
            |c: wasmi::Caller<'_, Vec<i64>>| i64::from(c.data().len() < 5),
        )
        .unwrap();
    linker
        .func_wrap(
            "game",
            "velo_game_show",
            |mut c: wasmi::Caller<'_, Vec<i64>>, value: i64| {
                c.data_mut().push(value);
                0i64
            },
        )
        .unwrap();
    let mut store = Store::new(&engine, Vec::new());
    let module = Module::new(&engine, &bytes[..]).unwrap();
    let inst = linker
        .instantiate(&mut store, &module)
        .unwrap()
        .start(&mut store)
        .unwrap();
    let start = inst.get_typed_func::<(), ()>(&store, "_start").unwrap();
    let waiting = inst.get_global(&store, "velo_waiting").unwrap();
    for n in 0..6 {
        start.call(&mut store, ()).unwrap();
        assert_eq!(waiting.get(&store).i32(), Some(i32::from(n < 5)));
        assert_eq!(store.data().len(), (n + 1).min(5));
    }
    assert_eq!(store.data(), &[0, 2, 3, 4, 5]);
    let ptr = inst
        .get_typed_func::<(i64, i64), i64>(&store, "velo_buffer")
        .unwrap()
        .call(&mut store, (14, 8))
        .unwrap() as usize;
    let mem = inst.get_memory(&store, "memory").unwrap().data(&store);
    assert_eq!(&mem[ptr + 8..ptr + 16], &14u64.to_le_bytes());
}

#[test]
fn game_arc_owns_the_nested_host_handle_across_a_suspended_frame() {
    // The browser returns an Ok(Table) created in guest memory. The second
    // reference survives a frame boundary. Dropping the Result must notify
    // the host exactly once, with the inner object rather than the enum.
    let f = func(vec![
        block(
            &[],
            0,
            vec![
                Op::Const(0),
                Op::Runtime("velo_std_csv_try_read".into(), vec![0], Ret::I64),
                Op::Retain(1),
                Op::Release(1),
            ],
            Term::Jump(1, vec![1]),
        ),
        block(
            &[4],
            5,
            vec![
                Op::Runtime("velo_game_next_frame".into(), vec![], Ret::I64),
                Op::Release(4),
            ],
            Term::Return(5),
        ),
    ]);
    let program = Program {
        functions: BTreeMap::from([("main".into(), f)]),
    };
    let bytes = lower(&program, Mode::Game, &BTreeMap::new()).unwrap();
    let engine = Engine::default();
    let mut linker = Linker::<Vec<i64>>::new(&engine);
    linker
        .func_wrap(
            "game",
            "velo_std_csv_try_read",
            |c: wasmi::Caller<'_, Vec<i64>>, _: i64| c.data()[0],
        )
        .unwrap();
    linker
        .func_wrap(
            "game",
            "velo_game_release_host",
            |mut c: wasmi::Caller<'_, Vec<i64>>, id: i64| {
                c.data_mut().push(id);
                0i64
            },
        )
        .unwrap();
    linker
        .func_wrap("game", "velo_game_next_frame", || 0i64)
        .unwrap();
    let mut store = Store::new(&engine, Vec::new());
    let module = Module::new(&engine, &bytes[..]).unwrap();
    let inst = linker
        .instantiate(&mut store, &module)
        .unwrap()
        .start(&mut store)
        .unwrap();
    let create = inst
        .get_typed_func::<(), i64>(&store, "velo_handle")
        .unwrap();
    let wrap = inst
        .get_typed_func::<(i64, i64, i64), i64>(&store, "velo_result")
        .unwrap();
    let start = inst.get_typed_func::<(), ()>(&store, "_start").unwrap();
    let id = create.call(&mut store, ()).unwrap();
    let result = wrap.call(&mut store, (1, id, 1)).unwrap();
    store.data_mut().push(result);
    start.call(&mut store, ()).unwrap();
    assert_eq!(store.data(), &[result]);
    start.call(&mut store, ()).unwrap();
    assert_eq!(store.data(), &[result, id]);
}

#[test]
fn game_target_rejects_missing_or_multiple_frame_boundaries() {
    for count in [0, 2] {
        let mut ops = vec![Op::Const(0)];
        ops.extend(
            (0..count).map(|_| Op::Runtime("velo_game_next_frame".into(), vec![], Ret::I64)),
        );
        let f = func(vec![block(&[], 0, ops, Term::Return(0))]);
        let p = Program {
            functions: BTreeMap::from([("main".into(), f)]),
        };
        assert!(
            lower(&p, Mode::Game, &BTreeMap::new())
                .unwrap_err()
                .contains("frame loop")
        );
    }
}

#[test]
fn parallel_phi_swap_and_back_edge() {
    let p = library(func(vec![
        block(
            &[0],
            1,
            vec![Op::Const(1), Op::Const(2), Op::Const(0)],
            Term::Jump(1, vec![0, 1, 2]),
        ),
        block(
            &[4, 5, 6],
            7,
            vec![Op::Binary(Bin::Gt, 4, 3)],
            Term::Branch(7, 2, vec![], 3, vec![5]),
        ),
        block(
            &[],
            8,
            vec![Op::Binary(Bin::Sub, 4, 1)],
            Term::Jump(1, vec![8, 6, 5]),
        ),
        block(&[9], 10, vec![], Term::Return(9)),
    ]));
    let (mut s, i) = instantiate(&p);
    let f = i.get_typed_func::<i64, i64>(&s, "answer").unwrap();
    assert_eq!(f.call(&mut s, 100).unwrap(), 1);
    assert_eq!(f.call(&mut s, 101).unwrap(), 2);
}

#[test]
fn huge_cfg_uses_bounded_label_depth() {
    let mut blocks = vec![block(&[], 0, vec![Op::Const(1)], Term::Jump(1, vec![0]))];
    for i in 1..=512 {
        let t = if i == 512 {
            Term::Return(2 * i)
        } else {
            Term::Jump(i as usize + 1, vec![2 * i])
        };
        blocks.push(block(
            &[2 * i - 1],
            2 * i,
            vec![Op::Binary(Bin::Add, 2 * i - 1, 0)],
            t,
        ));
    }
    let (mut s, i) = instantiate(&library(func(blocks)));
    assert_eq!(
        i.get_typed_func::<(), i64>(&s, "answer")
            .unwrap()
            .call(&mut s, ())
            .unwrap(),
        513
    );
}

#[test]
fn switch_does_not_truncate_large_or_negative_indices() {
    let p = library(func(vec![
        block(
            &[0],
            1,
            vec![Op::Const(42), Op::Const(24), Op::Const(-1)],
            Term::Switch {
                index: 0,
                targets: vec![1, 2],
                default: 3,
            },
        ),
        block(&[], 4, vec![], Term::Return(1)),
        block(&[], 4, vec![], Term::Return(2)),
        block(&[], 4, vec![], Term::Return(3)),
    ]));
    let (mut s, i) = instantiate(&p);
    let f = i.get_typed_func::<i64, i64>(&s, "answer").unwrap();
    for (input, expected) in [(0, 42), (1, 24), (-1, -1), (2, -1), (1 << 32, -1)] {
        assert_eq!(f.call(&mut s, input).unwrap(), expected);
    }
}

#[test]
fn checked_signed_and_unsigned_arithmetic_traps() {
    for (op, input) in [
        (Bin::Mul, (i64::MIN, -1)),
        (Bin::Mul, (-1, i64::MIN)),
        (Bin::Add, (i64::MAX, 1)),
        (Bin::Sub, (i64::MIN, 1)),
        (Bin::Div, (1, 0)),
        (Bin::Rem, (i64::MIN, -1)),
        (Bin::UDiv, (1, 0)),
        (Bin::UMul, (-1, 2)),
        (Bin::UAdd, (-1, 1)),
        (Bin::USub, (0, 1)),
    ] {
        let (mut s, i) = instantiate(&library(func(vec![block(
            &[0, 1],
            2,
            vec![Op::Binary(op, 0, 1)],
            Term::Return(2),
        )])));
        let f = i.get_typed_func::<(i64, i64), i64>(&s, "answer").unwrap();
        assert!(f.call(&mut s, input).is_err(), "{op:?}");
        assert!(f.call(&mut s, (9, 3)).is_ok(), "{op:?}");
    }
}

#[test]
fn indirect_recursive_call_preserves_aligned_stack_slots() {
    use Op::*;
    let p = library(func(vec![
        block(
            &[0],
            1,
            vec![
                Stack {
                    size: 16,
                    align: 64,
                },
                Store(1, 8, 0, Width::I64),
                Const(1),
                Binary(Bin::Gt, 0, 3),
            ],
            Term::Branch(4, 1, vec![], 2, vec![]),
        ),
        block(
            &[],
            5,
            vec![
                Binary(Bin::Sub, 0, 3),
                FuncAddr("compute".into()),
                Indirect(6, vec![5]),
                Load(1, 8, Width::I64),
                Binary(Bin::Mul, 7, 8),
            ],
            Term::Return(9),
        ),
        block(
            &[],
            10,
            vec![Const(63), Binary(Bin::And, 1, 10), Binary(Bin::Add, 11, 3)],
            Term::Return(12),
        ),
    ]));
    let (mut s, i) = instantiate(&p);
    let f = i.get_typed_func::<i64, i64>(&s, "answer").unwrap();
    for _ in 0..2000 {
        assert_eq!(f.call(&mut s, 10).unwrap(), 3628800);
    }
}

#[test]
fn typed_browser_export_and_dead_host_import_elimination() {
    let mut p = library(func(vec![block(
        &[0, 1],
        2,
        vec![Op::Binary(Bin::FDiv, 0, 1)],
        Term::Return(2),
    )]));
    p.functions.insert(
        "unused".into(),
        func(vec![block(
            &[],
            0,
            vec![Op::Runtime(
                "velo_not_available_on_wasm".into(),
                vec![],
                Ret::I64,
            )],
            Term::Return(0),
        )]),
    );
    let types = BTreeMap::from([(
        "compute".into(),
        (vec![ValType::F64; 2], Some(ValType::F64)),
    )]);
    let bytes = lower_typed(&p, Mode::Browser, &exports(), &types).unwrap();
    let (mut s, i) = load(&bytes);
    let f = i.get_typed_func::<(f64, f64), f64>(&s, "answer").unwrap();
    assert_eq!(f.call(&mut s, (21.0, 0.5)).unwrap(), 42.);
    assert!(f.call(&mut s, (0., 0.)).unwrap().is_nan());
    let bad = BTreeMap::from([("unused".into(), "bad".into())]);
    assert!(
        lower(&p, Mode::Browser, &bad)
            .unwrap_err()
            .contains("velo_not_available_on_wasm")
    );
}

#[test]
fn data_and_width_accesses_with_negative_displacement() {
    use Op::*;
    let p = library(func(vec![block(
        &[],
        0,
        vec![
            Data(vec![0xff, 0, 0, 0x80]),
            Load(0, 0, Width::U32),
            Stack {
                size: 32,
                align: 16,
            },
            Const(8),
            Binary(Bin::Add, 2, 3),
            Store(4, -8, 1, Width::U8),
            Load(2, 0, Width::U8),
            Binary(Bin::Add, 6, 1),
        ],
        Term::Return(7),
    )]));
    let (mut s, i) = instantiate(&p);
    assert_eq!(
        i.get_typed_func::<(), i64>(&s, "answer")
            .unwrap()
            .call(&mut s, ())
            .unwrap(),
        0x800001fe
    );
}

#[test]
fn packed_integer_vector_with_overlap() {
    use Op::*;
    let k = SimdKind::I32x8;
    let p = library(func(vec![block(
        &[],
        0,
        vec![
            Stack {
                size: 64,
                align: 32,
            },
            Const(-8),
            Const(15),
            Simd(k, SimdOp::Splat, vec![0, 1]),
            Stack {
                size: 32,
                align: 32,
            },
            Simd(k, SimdOp::Splat, vec![4, 2]),
            Simd(k, SimdOp::Add, vec![0, 0, 4]),
            Simd(k, SimdOp::Store, vec![0, 0]),
            Simd(k, SimdOp::Load, vec![4, 0]),
            Simd(k, SimdOp::ReduceSum, vec![4]),
        ],
        Term::Return(9),
    )]));
    let (mut s, i) = instantiate(&p);
    assert_eq!(
        i.get_typed_func::<(), i64>(&s, "answer")
            .unwrap()
            .call(&mut s, ())
            .unwrap(),
        56
    );
}

#[test]
fn prefix_and_accumulation_preserve_intermediate_checked_additions() {
    use Op::*;
    for op in [SimdOp::Scan, SimdOp::Accumulate] {
        let args = if op == SimdOp::Scan {
            vec![0, 1, 1]
        } else {
            vec![0, 1]
        };
        let p = library(func(vec![block(
            &[0],
            1,
            vec![
                Stack {
                    size: 32,
                    align: 16,
                },
                Const(1),
                Const(-1),
                Store(1, 0, 2, Width::I64),
                Store(1, 8, 3, Width::I64),
                Store(1, 16, 3, Width::I64),
                Store(1, 24, 2, Width::I64),
                Simd(SimdKind::I64x4, op, args),
                Load(1, 16, Width::I64),
                Binary(Bin::Add, 8, 9),
            ],
            Term::Return(10),
        )]));
        let (mut s, i) = instantiate(&p);
        let f = i.get_typed_func::<i64, i64>(&s, "answer").unwrap();
        assert!(f.call(&mut s, i64::MAX).is_err());
        assert!(f.call(&mut s, i64::MIN).is_err());
        assert_eq!(
            f.call(&mut s, 8).unwrap(),
            if op == SimdOp::Scan { 15 } else { 7 }
        );
    }
}

#[test]
fn optimized_recursive_source_is_executable() {
    let ast=velo_parser::parse("fn compute(x: Int) -> Int:\n    if x < 2:\n        return x\n    return compute(x - 1) + compute(x - 2)\nfn main():\n    print(compute(5))\n").unwrap();
    let a = velo_sema::analyze(&ast);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let mut p = velo_ir::lower_program(&a).unwrap();
    velo_opt::optimize(&mut p, velo_ir::OptLevel::O3).unwrap();
    let (mut s, i) = instantiate(&p);
    assert_eq!(
        i.get_typed_func::<i64, i64>(&s, "answer")
            .unwrap()
            .call(&mut s, 15)
            .unwrap(),
        610
    );
}

#[test]
fn rehash_removal_and_iteration_preserve_live_dictionary_entries() {
    let ast = velo_parser::parse(
        r#"from std.collections import Map

fn compute(n: Int) -> Int:
    var items: Map[Int, Int] = Map.new()
    for x in 0..n:
        items.insert(x, x + 1)
    for x in 0..n:
        if x % 2 == 0:
            match items.remove(x):
                case Some(value):
                    if value != x + 1:
                        return -1
                case none:
                    return -2
    var total = 0
    for key in items.keys():
        match items.get(key):
            case Some(value):
                total = total + value
            case none:
                return -3
    let text = {"甲": "first", "乙": "second"}
    text.insert("甲", "updated")
    let lengths = {k: v for (k, v) in text}
    match lengths.get("甲"):
        case Some(s):
            if s != "updated":
                return -4
        case none:
            return -5
    return total

fn main():
    print(compute(42))
"#,
    )
    .unwrap();
    let a = velo_sema::analyze(&ast);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let mut p = velo_ir::lower_program(&a).unwrap();
    velo_opt::optimize(&mut p, velo_ir::OptLevel::O3).unwrap();
    let (mut s, i) = instantiate(&p);
    let f = i.get_typed_func::<i64, i64>(&s, "answer").unwrap();
    for n in [0, 1, 2, 7, 32, 127, 2048, 8192, 128, 655] {
        let m = n / 2;
        assert_eq!(f.call(&mut s, n).unwrap(), m * (m + 1), "n={n}");
    }
}
