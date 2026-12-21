//! A parse error cannot pass an ABI test.
use std::collections::BTreeMap;
use velo_gpu::{Scalar, Shared, Ty};
use velo_wasm::{Mode, ValType as V, lower_typed};

fn invalid(source: &str, expected: &str) {
    let module = velo_parser::parse(source).expect("syntax must reach the signature checker");
    let error = velo_sema::check(module).unwrap_err();
    assert!(error.message.contains(expected), "{source}\n{error:?}");
    assert!(!error.help.is_empty() && source.get(error.span).is_some());
}

#[test]
fn reject_bad_source_signatures() {
    let mut rng = fastrand::Rng::with_seed(0x4304);
    for ty in ["String", "Vec[Int]", "Option[Int]", "(Int, Int)"] {
        invalid(
            &format!("@export(\"identity\")\nfn f(x: {ty}) -> {ty}:\n    return x\n"),
            "Invalid export signature",
        );
    }
    for ty in [
        "Buffer[i64]",
        "Buffer[vec4]",
        "Buffer[bool]",
        "Vec[f32]",
        "Float",
    ] {
        invalid(
            &format!("@kernel\nfn f(x: {ty}):\n    return\n"),
            "buffer parameter",
        );
    }
    invalid(
        "@kernel\nfn f(x: Buffer[u32]) -> u32:\n    return 1\n",
        "kernel signature",
    );
    for _ in 0..32 {
        let x = rng.u32(129..=256);
        invalid(
            &format!("@kernel(workgroup = [{x}, 2, 1])\nfn f():\n    return\n"),
            "workgroup dimensions",
        );
    }
}

#[test]
fn typed_wasm_exports_never_fall_back_on_misspelled_symbols() {
    let src = "@export(\"answer\")\nfn f(x: Int) -> Int:\n    return x\n";
    let a = velo_sema::analyze(&velo_parser::parse(src).unwrap());
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let ir = velo_ir::lower_program(&a).unwrap();
    let mut rng = fastrand::Rng::with_seed(0x43_5741);
    for mode in [Mode::Wasi, Mode::Browser] {
        let emit = |symbol: &str, params: Vec<V>, result: Option<V>| {
            let types = BTreeMap::from([(symbol.to_owned(), (params, result))]);
            lower_typed(&ir, mode, &a.exports, &types)
        };
        let bytes = emit("f", vec![V::I64], Some(V::I64)).unwrap();
        velo_wasm::validate(&bytes, false).unwrap();
        for _ in 0..16 {
            let n = rng.usize(2..=128);
            assert!(
                emit("f", vec![V::I32; n], None)
                    .unwrap_err()
                    .contains("arity")
            );
            let name = format!("stale_{n}");
            assert!(emit(&name, vec![V::F64], None).unwrap_err().contains(&name));
        }
        for bad in [V::V128, V::EXTERNREF, V::FUNCREF] {
            assert!(
                emit("f", vec![bad], None)
                    .unwrap_err()
                    .contains("argument type")
            );
            assert!(
                emit("f", vec![V::I64], Some(bad))
                    .unwrap_err()
                    .contains("result type")
            );
        }
        for label in ["", "a\0b", "memory", "_start"] {
            let labels = BTreeMap::from([("f".into(), label.into())]);
            assert!(
                velo_wasm::lower(&ir, mode, &labels)
                    .unwrap_err()
                    .contains("export name")
            );
        }
    }
}

#[test]
fn direct_gpu_ir_checks_portable_limits_before_naga() {
    let src = "@kernel(workgroup = [16, 16, 1])\nfn f(mut a: Buffer[u32]):\n    a[0] = 1\n";
    let a = velo_sema::analyze(&velo_parser::parse(src).unwrap());
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let k = &a.kernels["f"].ir;
    let shader = velo_gpu::compile(k).unwrap();
    assert!(shader.wgsl.contains("@compute"));
    assert_eq!(shader.spirv[0], 0x07230203);
    for group in [[0, 1, 1], [1, 1, 65], [16, 16, 2], [u32::MAX; 3]] {
        let mut bad = k.clone();
        bad.workgroup = group;
        assert!(
            velo_gpu::compile(&bad)
                .unwrap_err()
                .contains("workgroup dimensions")
        );
    }
    let mut bad = k.clone();
    bad.buffers.push(k.buffers[0].clone());
    assert!(velo_gpu::compile(&bad).unwrap_err().contains("duplicate"));
    bad.buffers.resize(9, k.buffers[0].clone());
    assert!(velo_gpu::compile(&bad).unwrap_err().contains("maximum 8"));
    for lanes in [0, 2, 4, 5, 128, 255] {
        let mut bad = k.clone();
        bad.buffers[0].ty.lanes = lanes;
        assert!(velo_gpu::compile(&bad).unwrap_err().contains("buffer type"));
    }
    let mut tile = k.clone();
    tile.shared.push(Shared {
        name: "tile".into(),
        ty: Ty {
            scalar: Scalar::F32,
            lanes: 3,
        },
        len: 1024,
    });
    velo_gpu::compile(&tile).unwrap();
    tile.shared.push(Shared {
        name: "extra".into(),
        ty: Ty::scalar(Scalar::I32),
        len: 1,
    });
    assert!(velo_gpu::compile(&tile).unwrap_err().contains("16 KiB"));
    tile.shared[0].len = u32::MAX;
    assert!(
        velo_gpu::compile(&tile)
            .unwrap_err()
            .contains("workgroup array")
    );
}
