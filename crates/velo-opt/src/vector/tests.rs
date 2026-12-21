use super::*;
use crate::testing::{block, main, run};
use Op::*;
use Term::*;

#[test]
fn malformed_simd_is_rejected_before_codegen() {
    for op in [
        Simd(SimdKind::I32x8, SimdOp::Dot, vec![0; 3]),
        Simd(SimdKind::I32x8, SimdOp::Scan, vec![0; 3]),
        Simd(SimdKind::F32x8, SimdOp::Accumulate, vec![0; 2]),
        Simd(SimdKind::I64x4, SimdOp::Scan, vec![0; 2]),
        Simd(SimdKind::F64x4, SimdOp::Add, vec![0; 2]),
    ] {
        let p = main(vec![block(&[], [(0, Const(0)), (1, op)], Return(1))]);
        assert!(crate::verify(&p).unwrap_err().contains("invalid SIMD"));
    }
}

fn lower(src: &str) -> Program {
    let ast = velo_parser::parse(src).unwrap_or_else(|e| panic!("{}", e.render("simd.vl", src)));
    let analysis = velo_sema::analyze(&ast);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let mut p = velo_ir::lower_program(&analysis).unwrap();
    // Keep the compiler's real cleanup path, including releases after the call.
    let entry = &mut p.functions.get_mut("main").unwrap();
    let v = entry
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| matches!(&i.op,Call(n,_) if n=="answer"))
        .unwrap()
        .id;
    for b in &mut entry.blocks {
        if matches!(b.term, Return(_)) {
            b.term = Return(v);
        }
    }
    p
}
fn snapshot(p: &Program, name: &str) -> Vec<(SimdKind, SimdOp)> {
    p.functions[name]
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| {
            if let Simd(k, op, _) = i.op {
                Some((k, op))
            } else {
                None
            }
        })
        .collect()
}
fn compile(p: &Program) -> Program {
    let mut q = p.clone();
    crate::optimize(&mut q, OptLevel::O3).unwrap();
    q
}

#[test]
fn dynamic_local_vec_prefix_after_bounds_elimination() {
    let p = lower(
        r#"@inline(never)
fn total(n: Int) -> Int:
    var values = [1] * n
    for i in 1..n:
        values[i] = values[i-1] + values[i]
    return sum(values)
fn answer() -> Int:
    return total(0) + total(2) + total(13)
fn main():
    answer()
"#,
    );
    for unchecked_bounds in [false, true] {
        let mut q = p.clone();
        crate::optimize_with_options(
            &mut q,
            OptLevel::O3,
            crate::Options {
                unchecked_bounds,
                ..Default::default()
            },
        )
        .unwrap();
        let ops = snapshot(&q, "total");
        assert!(
            ops.contains(&(SimdKind::I64x4, SimdOp::Scan)),
            "{ops:?}, unchecked={unchecked_bounds}"
        );
        assert!(
            ops.contains(&(SimdKind::I64x4, SimdOp::Accumulate)),
            "{ops:?}, unchecked={unchecked_bounds}"
        );
        assert_eq!(run(&q), run(&p));
        assert_eq!(run(&q), 94);
    }
}

#[test]
fn checked_scan_and_prelude_sum_cover_every_tail() {
    for n in [0, 1, 3, 4, 5, 6, 7, 8, 9, 11] {
        let p = lower(&format!(
            r#"@inline(never)
fn prefix(mut x: Vec[Int], n: Int) -> Int:
    var acc = -17
    for i in 0..n:
        acc = acc + x[i]
        x[i] = acc
    return acc
@inline(never)
fn total(x: Vec[Int]) -> Int:
    return sum(x)
fn answer() -> Int:
    var values = [1, -3, 8, 7, -2, 12, 17, -5, 0, 1, 2]
    carry = prefix(values, {n})
    return total(values) + carry
fn main():
    answer()
"#
        ));
        let q = compile(&p);
        assert!(snapshot(&q, "prefix").contains(&(SimdKind::I64x4, SimdOp::Scan)));
        assert!(snapshot(&q, "total").contains(&(SimdKind::I64x4, SimdOp::Accumulate)));
        assert_eq!(run(&q), run(&p), "n={n}");
    }
}

#[test]
fn checked_scan_traps_on_any_lane_even_if_the_final_sum_fits() {
    const LANE: &str = "VELO_TEST_SCAN_OVERFLOW_LANE";
    if let Ok(value) = std::env::var(LANE) {
        let lane: usize = value.parse().unwrap();
        let mut words = [0_i64; 4];
        words[lane] = 1;
        if lane < 3 {
            words[lane + 1] = -1;
        }
        let ptr = words.as_mut_ptr() as i64;
        let p = main(vec![block(
            &[],
            [
                (0, Const(i64::MAX)),
                (1, Const(ptr)),
                (2, Simd(SimdKind::I64x4, SimdOp::Scan, vec![0, 1, 1])),
            ],
            Return(2),
        )]);
        // The four input/output words remain alive until the synchronous JIT returns.
        run(&p);
        return;
    }
    for lane in 0..4 {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "vector::tests::checked_scan_traps_on_any_lane_even_if_the_final_sum_fits",
                "--nocapture",
            ])
            .env(LANE, lane.to_string())
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(101), "lane {lane}: {error}");
        assert!(error.contains("integer overflow"), "lane {lane}: {error}");
    }
}

#[test]
fn signed_scan_checks_only_actual_scalar_prefixes() {
    // MAX + 1 overflows if the carry -1 is dropped when forming a pair.
    let p = lower(
        r#"@inline(never)
fn total(xs: Vec[Int]) -> Int:
    var acc = -1
    for i in 0..xs.len():
        acc = acc + xs[i]
    return acc
fn answer() -> Int:
    return total([9223372036854775807, 1, -9223372036854775807, 42])
fn main():
    answer()
"#,
    );
    let q = compile(&p);
    assert!(snapshot(&q, "total").contains(&(SimdKind::I64x4, SimdOp::Accumulate)));
    assert_eq!(run(&q), 42);
}

#[test]
fn dependent_scan_with_previous_element_keeps_float_order() {
    let p = lower(
        r#"@inline(never)
fn prefix(mut x: Vec[f64], n: Int):
    for i in 1..n:
        x[i] = x[i-1] + x[i]
fn answer() -> f64:
    var x = [1e20, 1.0, -1e20, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
    prefix(x, 11)
    return x[10] + x[8] + x[4]
fn main():
    answer()
"#,
    );
    let q = compile(&p);
    assert!(snapshot(&q, "prefix").contains(&(SimdKind::F64x4, SimdOp::Scan)));
    assert_eq!(run(&q), run(&p));
    assert_eq!(f64::from_bits(run(&q) as u64), 60.);
}

#[test]
fn matrix_rows_broadcast_one_value_and_keep_the_scalar_tail() {
    let p = lower(
        r#"@inline(never)
fn mat(mut c: Vec[f64], a: Vec[f64], b: Vec[f64], n: Int):
    for i in 0..n:
        for k in 0..n:
            t = a[i*n + k]
            for j in 0..n:
                c[i*n + j] = c[i*n + j] + t * b[k*n + j]
fn answer() -> f64:
    var c = [0.0] * 25
    var a = [1.5] * 25
    var b = [2.0] * 25
    a[13] = 2.0
    b[16] = -3.0
    mat(c,a,b,5)
    return c[11] + c[24] + c[9]
fn main():
    answer()
"#,
    );
    let q = compile(&p);
    let ops = snapshot(&q, "mat");
    for op in [SimdOp::Splat, SimdOp::Mul, SimdOp::Add] {
        assert!(ops.contains(&(SimdKind::F64x4, op)), "{ops:?}");
    }
    assert_eq!(run(&q), run(&p));
    assert_eq!(f64::from_bits(run(&q) as u64), 36.);
}

#[test]
fn dot_has_an_ordered_vector_prefix_and_every_scalar_tail() {
    for n in [0, 1, 3, 4, 5, 6, 7, 8, 11, 16] {
        let p = lower(&format!(
            r#"@inline(never)
fn dot(a: Vec[f64], b: Vec[f64], n: Int) -> f64:
    var acc = 0.0
    for i in 0..n:
        acc = acc + a[i] * b[i]
    return acc
fn answer() -> f64:
    let a = [1.0e20, 1.0, -1.0e20, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0]
    let b = [1.0] * 16
    return dot(a,b,{n})
fn main():
    answer()
"#
        ));
        assert_eq!(snapshot(&p, "dot"), vec![]);
        let q = compile(&p);
        // Two ordered 4-lane packs in the main body, one in its remainder.
        assert_eq!(snapshot(&q, "dot"), [(SimdKind::F64x4, SimdOp::Dot); 3]);
        assert!(q.functions["dot"].blocks.iter().any(|b| {
            b.insts
                .iter()
                .filter(|op| matches!(op.op, Simd(_, SimdOp::Dot, _)))
                .count()
                == 2
        }));
        assert_eq!(run(&q), run(&p), "n={n}");
        if n == 4 {
            assert_eq!(f64::from_bits(run(&q) as u64), 2.0);
        }
        let mut disabled = p;
        crate::optimize_with_options(
            &mut disabled,
            OptLevel::O3,
            crate::Options {
                no_vectorize: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(snapshot(&disabled, "dot").is_empty());
    }
}

#[test]
fn narrow_int_map_returns_to_scalar_before_a_wide_pack() {
    for wide in [3, 32767, 32768, -32768, -32769, 1000000000] {
        let p = lower(&format!(
            r#"@inline(never)
fn update(mut dst: Vec[Int], a: Vec[Int], b: Vec[Int]):
    for i in 0..a.len():
        dst[i] = a[i] * b[i] + b[i]
fn answer() -> Int:
    var x = [3] * 19
    x[12] = {wide}
    let y = [7] * 19
    var dst = [0] * 19
    update(dst,x,y)
    return dst[0] + dst[12] + dst[18]
fn main():
    answer()
"#
        ));
        let q = compile(&p);
        assert!(snapshot(&p, "update").is_empty());
        let ops = snapshot(&q, "update");
        assert!(ops.iter().all(|(k, _)| *k == SimdKind::I32x8));
        use SimdOp as S;
        assert_eq!(
            ops.iter().map(|p| p.1).collect::<Vec<_>>(),
            [
                S::FitsI16,
                S::FitsI16,
                S::Load,
                S::Load,
                S::Mul,
                S::Load,
                S::Add,
                S::Store
            ]
        );
        assert_eq!(run(&q), wide * 7 + 63);
        assert_eq!(run(&p), run(&q));
    }
}

#[test]
fn fixed_array_multiply_add_keeps_the_remainder_and_rounding() {
    let p = lower(
        r#"@inline(never)
fn transform(mut c: Array[f64, 9], a: Array[f64, 9], b: Array[f64, 9]):
    for i in 0..9:
        c[i] = a[i] * b[i] + a[i]
fn answer() -> f64:
    var c: Array[f64, 9] = [0.0] * 9
    let a: Array[f64, 9] = [2.0] * 9
    let b: Array[f64, 9] = [4.0] * 9
    transform(c, a, b)
    return c[0] + c[4] + c[8]
fn main():
    answer()
"#,
    );
    let q = compile(&p);
    assert!(snapshot(&p, "transform").is_empty());
    assert_eq!(
        snapshot(&q, "transform"),
        [
            (SimdKind::F64x4, SimdOp::Mul),
            (SimdKind::F64x4, SimdOp::Add)
        ]
    );
    assert_eq!(f64::from_bits(run(&q) as u64), 30.0);
    assert_eq!(run(&q), run(&p));
}

#[test]
fn true_loop_carried_dependency_stays_scalar() {
    let p = lower(
        r#"@inline(never)
fn prefix(mut x: Vec[f64]):
    for i in 0..8:
        x[i+1] = x[i] + x[i+1]
fn answer() -> f64:
    var values = [1.0] * 9
    prefix(values)
    return values[8]
fn main():
    answer()
"#,
    );
    let q = compile(&p);
    assert!(snapshot(&q, "prefix").is_empty());
    assert_eq!(f64::from_bits(run(&q) as u64), 9.0);
}

fn columns() -> Vec<(Value, Op)> {
    let mut ops = vec![
        (
            0,
            Stack {
                size: 32,
                align: 16,
            },
        ),
        (
            1,
            Stack {
                size: 32,
                align: 16,
            },
        ),
        (2, Const(2f64.to_bits() as i64)),
        (3, Const(3f64.to_bits() as i64)),
    ];
    for i in 0..4u32 {
        ops.push((4 + i, Store(0, i as i32 * 8, 2, Width::I64)));
        ops.push((8 + i, Store(1, i as i32 * 8, 3, Width::I64)));
    }
    for i in 0..4u32 {
        ops.push((12 + i, Load(0, i as i32 * 8, Width::I64)));
        ops.push((16 + i, Load(1, i as i32 * 8, Width::I64)));
        ops.push((20 + i, Binary(Bin::FMul, 12 + i, 16 + i)));
    }
    ops
}

#[test]
fn slp_two_columns_to_one_pack_snapshot() {
    let mut ops = columns();
    ops.extend([
        (24, Binary(Bin::FAdd, 20, 21)),
        (25, Binary(Bin::FAdd, 22, 23)),
        (26, Binary(Bin::FAdd, 24, 25)),
    ]);
    let before = block(&[], ops, Return(26));
    let mut expected = before.clone();
    let mut replacement = vec![
        Inst {
            id: 27,
            op: Stack {
                size: 32,
                align: 16,
            },
        },
        Inst {
            id: 28,
            op: Simd(SimdKind::F64x4, SimdOp::Mul, vec![27, 0, 1]),
        },
    ];
    replacement.extend((0..4).map(|i| Inst {
        id: 20 + i,
        op: Load(27, i as i32 * 8, Width::I64),
    }));
    expected.insts.splice(12..24, replacement);
    crate::testing::check_pass(slp, vec![before], vec![expected], 24.0f64.to_bits() as i64);
}

#[test]
fn slp_recognizes_real_fixed_array_code_across_folded_guards() {
    let p = lower(
        r#"@inline(never)
fn pack(a: Array[f64,4], b: Array[f64,4]) -> f64:
    let p = a[0] * b[0]
    let q = a[1] * b[1]
    let r = a[2] * b[2]
    let s = a[3] * b[3]
    return p + q + r + s
fn answer() -> f64:
    let a: Array[f64,4] = [1.0,2.0,3.0,4.0]
    let b: Array[f64,4] = [2.0] * 4
    return pack(a,b)
fn main():
    answer()
"#,
    );
    let q = compile(&p);
    assert!(snapshot(&p, "pack").is_empty());
    assert_eq!(snapshot(&q, "pack"), [(SimdKind::F64x4, SimdOp::Mul)]);
    assert_eq!(f64::from_bits(run(&q) as u64), 20.0);
    assert_eq!(run(&q), run(&p));
}

#[test]
fn slp_does_not_delay_a_read_past_a_store() {
    let mut ops = columns();
    ops.insert(18, (24, Store(0, 0, 3, Width::I64)));
    let before = block(&[], ops, Return(20));
    crate::testing::check_pass(
        slp,
        vec![before.clone()],
        vec![before],
        6.0f64.to_bits() as i64,
    );
}
