use super::*;

/// Keep the operands dynamic inside the tested function even when the
/// caller has constant inputs. This also exercises passing all 64 bits.
fn intrinsic(symbol: &str, xs: &[i64]) -> Program {
    let ids: Vec<Value> = (0..xs.len() as Value).collect();
    let result = ids.len() as Value;
    let mut caller: Vec<Op> = xs.iter().copied().map(Op::Const).collect();
    caller.push(Op::Call("bits".into(), ids.clone()));
    let mut program = single(caller);
    program.functions.insert(
        "bits".into(),
        function(vec![block(
            &ids,
            result,
            vec![Op::Runtime(symbol.into(), ids.clone(), Ret::I64)],
            Term::Return(result),
        )]),
    );
    program
}

#[test]
fn native_bit_operations_keep_word_semantics_and_avoid_runtime_imports() {
    let cases: &[(&str, &[i64], i64)] = &[
        ("bit_and", &[-2, 7], 6),
        ("bit_or", &[i64::MIN, 3], i64::MIN + 3),
        ("bit_xor", &[-1, i64::MIN], i64::MAX),
        ("bit_not", &[0], -1),
        ("shl", &[1, 63], i64::MIN),
        ("shl", &[i64::MIN, 1], 0),
        ("shr", &[i64::MIN, 63], -1),
        ("shr", &[-3, 1], -2),
        ("shr", &[i64::MIN, 0], i64::MIN),
        ("clz", &[0], 64),
        ("clz", &[3], 62),
        ("ctz", &[0], 64),
        ("ctz", &[i64::MIN], 63),
        ("popcount", &[-1], 64),
        ("popcount", &[i64::MIN + 1], 2),
    ];
    for &(name, xs, expected) in cases {
        let symbol = format!("velo_std_{name}");
        let p = intrinsic(&symbol, xs);
        assert_eq!(eval(&p), expected, "{name}({xs:?})");
        let bytes = emit_object(&p, OptLevel::O3).unwrap();
        let file = object::File::parse(bytes.as_slice()).unwrap();
        assert!(
            !file
                .symbols()
                .any(|s| s.is_undefined()
                    && s.name().is_ok_and(|n| n.trim_start_matches('_') == symbol)),
            "unexpected runtime dependency on {symbol}"
        );
    }
}

#[test]
fn invalid_intrinsic_abi_is_not_hidden_by_inlining() {
    for (symbol, count, ret) in [
        ("velo_std_shl", 1, Ret::I64),
        ("velo_std_ctz", 0, Ret::I64),
        ("velo_std_bit_not", 2, Ret::I64),
        ("velo_std_bit_and", 2, Ret::I32),
    ] {
        let p = single(vec![
            Op::Const(1),
            Op::Runtime(symbol.into(), vec![0; count], ret),
        ]);
        let error = emit_object(&p, OptLevel::O3).unwrap_err();
        assert!(error.contains(symbol), "{error}");
    }
}

#[test]
fn invalid_shifts_preserve_the_runtime_panic_and_frame() {
    const CASE: &str = "VELO_NATIVE_BAD_SHIFT_TEST";
    let cases = [("shl", -1), ("shr", 64), ("shl", 1_i64 << 32)];
    if let Ok(i) = std::env::var(CASE) {
        let (name, count) = cases[i.parse::<usize>().unwrap()];
        let p = intrinsic(&format!("velo_std_{name}"), &[1, count]);
        // SAFETY: a trusted program with scalar arguments and no pointers.
        unsafe { run_jit_with_frames(&p, &source()) }.unwrap();
        panic!("expected a checked shift error");
    }
    for i in 0..cases.len() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "native::tests::bitwise::invalid_shifts_preserve_the_runtime_panic_and_frame",
                "--nocapture",
            ])
            .env(CASE, i.to_string())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(101), "{stderr}");
        assert!(
            stderr.contains("Velo Panic (-10): shift count must be in 0..64"),
            "{stderr}"
        );
        assert!(stderr.contains("at main (src/test.vl:2:5)"), "{stderr}");
    }
}
