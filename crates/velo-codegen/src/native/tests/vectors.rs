use super::*;
use velo_ir::{SimdKind, SimdKind::*, SimdOp::*};

const CPUS: [TargetCpu; 2] = [TargetCpu::Generic, TargetCpu::Native];

fn stack(kind: SimdKind) -> Op {
    Op::Stack {
        size: kind.bytes(),
        align: 16,
    }
}

fn listing(p: &Program, cpu: TargetCpu) -> String {
    let mut listings = Listings::new(false, true);
    let bytes = emit_object_for_build(p, OptLevel::O3, &SourceMap::new(), &mut listings, cpu, None)
        .unwrap();
    assert!(object::File::parse(bytes.as_slice()).is_ok());
    listings.assembly.unwrap()
}

#[test]
fn cpu_selection_uses_the_supported_isa() {
    let p = single(vec![Op::Const(0)]);
    for cpu in CPUS {
        let text = listing(&p, cpu);
        let header = text.lines().next().unwrap();
        assert!(header.contains(&format!("{cpu:?}")));
        #[cfg(target_arch = "x86_64")]
        for (name, supported) in [
            ("avx2", std::is_x86_feature_detected!("avx2")),
            ("fma", std::is_x86_feature_detected!("fma")),
            ("bmi2", std::is_x86_feature_detected!("bmi2")),
        ] {
            assert_eq!(
                header.contains(name),
                cpu == TargetCpu::Native && supported,
                "{header}"
            );
        }
        #[cfg(target_arch = "aarch64")]
        assert!(header.contains("neon"));
    }
}

fn bits(f: f64) -> i64 {
    f.to_bits() as i64
}

#[test]
fn packed_arithmetic_slot_conversion_and_store() {
    for cpu in CPUS {
        for kind in [F64x4, F32x8, I64x4, I32x8, U8x16] {
            let float = matches!(kind, F64x4 | F32x8);
            let slot = |x: i64| if float { bits(x as f64) } else { x };
            let n = kind.lanes();
            // Offset the input and output by a slot to cover addresses without SIMD alignment.
            let input: Vec<_> = (0..=n).map(|i| slot(4 * i as i64 - 7)).collect();
            let mut out = vec![-99i64; n * 5 + 3];
            let mut ops = vec![
                Op::Const(input[1..].as_ptr() as i64), // 0
                Op::Const(slot(3)),
                stack(kind), // 2
                stack(kind),
                stack(kind),
                stack(kind),
                Op::Simd(kind, Load, vec![2, 0]),
                Op::Simd(kind, Splat, vec![3, 1]),
                Op::Simd(kind, Copy, vec![4, 2]),
            ];
            for (i, op) in [Add, Sub, Mul, Div, Fma].into_iter().enumerate() {
                let id = ops.len() as u32;
                ops.push(Op::Const(out.as_mut_ptr().wrapping_add(1 + i * n) as i64));
                let args = if op == Fma {
                    vec![5, 4, 3, 3]
                } else {
                    vec![5, 4, 3]
                };
                ops.push(Op::Simd(kind, op, args));
                ops.push(Op::Simd(kind, Store, vec![id, 5]));
            }
            let p = single(ops);
            let asm = listing(&p, cpu);
            #[cfg(target_arch = "x86_64")]
            if kind == F64x4 {
                assert!(
                    asm.contains("mulpd") && asm.contains("addpd") && asm.contains("divpd"),
                    "{asm}"
                );
                assert_eq!(
                    asm.contains("vfmadd"),
                    cpu == TargetCpu::Native && std::is_x86_feature_detected!("fma"),
                    "{asm}"
                );
            }
            // SAFETY: All buffers have room for a full vector and live across the synchronous JIT call.
            unsafe { run_jit_for_cpu(&p, &SourceMap::new(), cpu) }.unwrap();
            assert_eq!(out[0], -99);
            assert_eq!(&out[1 + n * 5..], &[-99, -99]);
            for i in 0..n {
                let x = 4 * i as i64 - 3;
                let x = if kind == U8x16 { x & 255 } else { x };
                for (j, expected) in [x + 3, x - 3, x * 3, x / 3, x * 3 + 3]
                    .into_iter()
                    .enumerate()
                {
                    let expected = match (kind, j) {
                        (F64x4, 3) => bits(x as f64 / 3.0),
                        (F32x8, 3) => bits((x as f32 / 3.0) as f64),
                        (U8x16, _) => expected & 255,
                        _ => slot(expected),
                    };
                    assert_eq!(
                        out[1 + j * n + i],
                        expected,
                        "{cpu:?} {kind:?} operation {j} lane {i}"
                    );
                }
            }
        }
    }
}

#[test]
fn fused_rounding_and_wide_integer_reductions() {
    for cpu in CPUS {
        for kind in [F64x4, F32x8, I64x4, I32x8, U8x16] {
            let mut result = -1i64;
            let (x, y, z, expected) = match kind {
                F64x4 | F32x8 => {
                    let eps = if kind == F64x4 {
                        f64::EPSILON
                    } else {
                        f32::EPSILON as f64
                    };
                    (
                        bits(1.0 + eps),
                        bits(1.0 - eps),
                        bits(-1.0),
                        bits(-eps * eps * kind.lanes() as f64),
                    )
                }
                I64x4 => (i64::MAX, 2, 1, -4),
                I32x8 => (i32::MAX as i64, 1, 1, i32::MIN as i64 * 8),
                U8x16 => (255, 2, 1, 255 * 16),
            };
            let p = single(vec![
                Op::Const(x),
                Op::Const(y),
                Op::Const(z),
                Op::Const((&raw mut result) as i64),
                stack(kind),
                stack(kind),
                stack(kind),
                Op::Simd(kind, Splat, vec![4, 0]),
                Op::Simd(kind, Splat, vec![5, 1]),
                Op::Simd(kind, Splat, vec![6, 2]),
                Op::Simd(kind, Fma, vec![4, 4, 5, 6]),
                Op::Simd(kind, ReduceSum, vec![4]),
                Op::Store(3, 0, 11, Width::I64),
            ]);
            // SAFETY: The result slot is live and all SIMD temporaries have sufficient space.
            unsafe { run_jit_for_cpu(&p, &SourceMap::new(), cpu) }.unwrap();
            assert_eq!(result, expected, "{cpu:?} {kind:?}");
        }
    }
}

#[test]
fn dot_preserves_the_input_accumulator_and_lane_order() {
    let v = [bits(-1e20), bits(2.0), bits(3.0), bits(4.0)];
    let p = single(vec![
        Op::Const(bits(1e20)),
        Op::Const(v.as_ptr() as i64),
        Op::Const(bits(1.0)),
        stack(F64x4),
        Op::Simd(F64x4, Splat, vec![3, 2]),
        Op::Simd(F64x4, Dot, vec![0, 1, 3]),
    ]);
    assert_eq!(eval(&p), bits(9.0));
}

#[test]
fn checked_i32_fast_path_tests_all_eight_slots() {
    for lane in 0..8 {
        for x in [-32768i64, 32767, -32769, 32768, i64::MAX, i64::MIN] {
            let mut data = [1i64; 8];
            data[lane] = x;
            for cpu in CPUS {
                let mut slot = -1i64;
                let p = single(vec![
                    Op::Const(data.as_ptr() as i64),
                    Op::Simd(I32x8, FitsI16, vec![0]),
                    Op::Const((&raw mut slot) as i64),
                    Op::Store(2, 0, 1, Width::I64),
                ]);
                // SAFETY: 机器码只读取完整的八元素数组并写入存活的单字结果槽。
                unsafe { run_jit_for_cpu(&p, &SourceMap::new(), cpu) }.unwrap();
                assert_eq!(slot, i16::try_from(x).is_ok() as i64, "lane {lane}, x={x}");
            }
        }
    }
}

#[test]
fn promoted_accumulator_is_loop_carried_and_preserves_zero_trip() {
    for count in [0, 17] {
        let mut p = single(vec![
            Op::Const(count),
            Op::Const(0),
            Op::Const(1),
            Op::Const(bits(1.0)),
            stack(F64x4),
            stack(F64x4),
            stack(F64x4),
            Op::Simd(F64x4, Splat, vec![4, 1]),
            Op::Simd(F64x4, Splat, vec![5, 3]),
        ]);
        let f = p.functions.get_mut("main").unwrap();
        f.blocks[0].term = Term::Jump(1, vec![1]);
        f.blocks.extend([
            block(
                &[9],
                10,
                vec![Op::Binary(Bin::Lt, 9, 0)],
                Term::Branch(10, 2, vec![], 3, vec![]),
            ),
            block(
                &[],
                11,
                vec![
                    Op::Simd(F64x4, Fma, vec![6, 5, 5, 4]),
                    Op::Simd(F64x4, Copy, vec![4, 6]),
                    Op::Binary(Bin::Add, 9, 2),
                ],
                Term::Jump(1, vec![13]),
            ),
            block(
                &[],
                14,
                vec![Op::Simd(F64x4, ReduceSum, vec![4])],
                Term::Return(14),
            ),
        ]);
        f.next_value = 15;
        let mut func = cranelift_codegen::ir::Function::new();
        let mut ctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut func, &mut ctx);
        let vars = super::super::simd::declare(&mut b, f);
        assert_eq!(vars.len(), 3);
        assert_eq!(vars[&4].len(), 2);
        assert_eq!(eval(&p), bits(4.0 * count as f64));
    }
}

#[test]
fn escaped_simd_result_address_keeps_memory_identity() {
    let p = single(vec![
        stack(I64x4),
        Op::Const(37),
        Op::Simd(I64x4, Splat, vec![0, 1]),
        Op::Const(9),
        Op::Store(2, 16, 3, Width::I64),
        Op::Simd(I64x4, ReduceSum, vec![0]),
    ]);
    assert_eq!(eval(&p), 37 * 3 + 9);
}

#[test]
fn integer_division_handles_signed_min_and_reports_division_by_zero() {
    const CHILD: &str = "VELO_SIMD_ZERO_DIVISOR_TEST";
    let divide = |kind, min, rhs| {
        single(vec![
            stack(kind),
            stack(kind),
            Op::Const(min),
            Op::Const(rhs),
            Op::Simd(kind, Splat, vec![0, 2]),
            Op::Simd(kind, Splat, vec![1, 3]),
            Op::Simd(kind, Div, vec![0, 0, 1]),
            Op::Load(0, 0, Width::I64),
        ])
    };
    if std::env::var_os(CHILD).is_some() {
        // SAFETY: 所有输入和输出均为足量的栈槽，零除应在进入机器除法前调用 velo_panic。
        unsafe { run_jit_with_frames(&divide(I32x8, 1, 0), &source()) }.unwrap();
        panic!("SIMD division by zero must fail");
    }
    assert_eq!(eval(&divide(I64x4, i64::MIN, -1)), i64::MIN);
    assert_eq!(
        eval(&divide(I32x8, i32::MIN as i64, -1)) as u64,
        0x8000_0000_8000_0000
    );
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "native::tests::vectors::integer_division_handles_signed_min_and_reports_division_by_zero", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(101), "{stderr}");
    assert!(
        stderr.contains("integer division by zero") && stderr.contains("at main (src/test.vl:2:5)"),
        "{stderr}"
    );
}
