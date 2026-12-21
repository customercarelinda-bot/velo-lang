//! Exercise the device backend on typed IR independently of any GPU driver.
use naga::valid::{Capabilities, ValidationFlags, Validator};
use velo_ast::{BinaryOp, UnaryOp};
use velo_gpu::{
    Array, Buffer, Builtin, Expr, ExprKind as K, Kernel, Local, Scalar, Shader, Shared, Stmt, Ty,
    compile,
};

const U: Ty = Ty::scalar(Scalar::U32);
const I: Ty = Ty::scalar(Scalar::I32);
const F: Ty = Ty::scalar(Scalar::F32);
const BOOL: Ty = Ty::scalar(Scalar::Bool);
const IDS: Ty = Ty {
    scalar: Scalar::U32,
    lanes: 3,
};
const OUT: Array = Array::Buffer(1);

fn e(ty: Ty, kind: K) -> Expr {
    Expr { ty, kind }
}
fn u(n: u32) -> Expr {
    e(U, K::U32(n))
}
fn i(n: i32) -> Expr {
    e(I, K::I32(n))
}
fn f(n: f32) -> Expr {
    e(F, K::F32(n))
}
fn component(v: Expr, index: u8) -> Expr {
    e(Ty::scalar(v.ty.scalar), K::Component(v.into(), index))
}
fn binary(ty: Ty, op: BinaryOp, a: Expr, b: Expr) -> Expr {
    e(ty, K::Binary(op, a.into(), b.into()))
}
fn global_x() -> Expr {
    component(e(IDS, K::Builtin(Builtin::GlobalId)), 0)
}
fn kernel(body: Vec<Stmt>) -> Kernel {
    Kernel {
        name: "compute".into(),
        workgroup: [16, 16, 1],
        buffers: vec![
            Buffer {
                name: "input".into(),
                ty: F,
                writable: false,
            },
            Buffer {
                name: "result".into(),
                ty: F,
                writable: true,
            },
        ],
        locals: vec![],
        shared: vec![],
        body,
    }
}

fn validate(k: &Kernel) -> Shader {
    let shader = compile(k).expect("shader compilation");
    assert_eq!(shader, compile(k).expect("deterministic shader"));
    assert_eq!(shader.spirv[0], 0x07230203);
    let wgsl = naga::front::wgsl::parse_str(&shader.wgsl)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&shader.wgsl)));
    let bytes = shader
        .spirv
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect::<Vec<_>>();
    let spv =
        naga::front::spv::parse_u8_slice(&bytes, &Default::default()).expect("SPIR-V decoding");
    for module in [wgsl, spv] {
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|err| panic!("{err:?}\n{}", shader.wgsl));
        assert_eq!(module.entry_points.len(), 1);
        let main = &module.entry_points[0];
        assert_eq!(main.stage, naga::ShaderStage::Compute);
        assert_eq!(main.workgroup_size, k.workgroup);
        assert_eq!(main.name, "main");
    }
    shader
}

#[test]
fn storage_buffers_and_bounds_guard() {
    let idx = global_x();
    let below = binary(BOOL, BinaryOp::Lt, idx.clone(), e(U, K::Len(0)));
    let a = e(F, K::Read(Array::Buffer(0), idx.clone().into()));
    let shader = validate(&kernel(vec![Stmt::If {
        condition: below,
        accept: vec![Stmt::Write(OUT, idx, binary(F, BinaryOp::Add, a, f(1.0)))],
        reject: vec![Stmt::Return],
    }]));
    assert!(shader.wgsl.contains("@group(0) @binding(0)"));
    assert!(shader.wgsl.contains("@group(0) @binding(1)"));
    assert!(shader.wgsl.contains("var<storage, read_write>"));
    assert!(shader.wgsl.contains("global_invocation_id"));
    assert!(shader.wgsl.contains("arrayLength"));
}

#[test]
fn vector_shared_memory_and_swizzle() {
    let idx = e(U, K::Builtin(Builtin::LocalIndex));
    let values = Ty {
        scalar: Scalar::F32,
        lanes: 3,
    };
    let vector = e(values, K::Compose(vec![f(1.), f(2.), f(3.)]));
    let group = e(
        U,
        K::Component(e(IDS, K::Builtin(Builtin::WorkgroupId)).into(), 0),
    );
    let limit = component(e(IDS, K::Builtin(Builtin::NumWorkgroups)), 0);
    let shared = e(values, K::Read(Array::Shared(0), idx.clone().into()));
    let swizzle = e(
        Ty {
            scalar: Scalar::F32,
            lanes: 4,
        },
        K::Swizzle(shared.into(), vec![2, 1, 0, 1]),
    );
    let mut k = kernel(vec![
        Stmt::Write(Array::Shared(0), idx.clone(), vector),
        Stmt::If {
            condition: binary(BOOL, BinaryOp::Lt, group, limit),
            accept: vec![Stmt::Barrier],
            reject: vec![],
        },
        Stmt::Write(OUT, global_x(), component(swizzle, 1)),
    ]);
    k.shared.push(Shared {
        name: "tile".into(),
        ty: values,
        len: 256,
    });
    let shader = validate(&k);
    assert!(shader.wgsl.contains("workgroupBarrier()"));
    assert!(shader.wgsl.contains("array<vec3<f32>, 256>"));
    assert!(shader.wgsl.contains("zyxy"));
}

#[test]
fn for_and_while_control_flow() {
    let index = e(I, K::Local(0));
    let local = component(e(IDS, K::Builtin(Builtin::LocalId)), 1);
    let mut k = kernel(vec![
        Stmt::For {
            index: 0,
            start: i(-2),
            end: i(2),
            inclusive: true,
            body: vec![
                Stmt::If {
                    condition: binary(BOOL, BinaryOp::Eq, index.clone(), i(0)),
                    accept: vec![Stmt::Continue],
                    reject: vec![],
                },
                Stmt::Write(OUT, local.clone(), e(F, K::Cast(index.clone().into()))),
            ],
        },
        Stmt::While {
            condition: binary(BOOL, BinaryOp::Gt, index.clone(), i(0)),
            body: vec![
                Stmt::Set(0, binary(I, BinaryOp::Sub, index, i(1))),
                Stmt::Break,
            ],
        },
        Stmt::Return,
    ]);
    k.locals.push(Local {
        name: "i".into(),
        ty: I,
    });
    let shader = validate(&k);
    assert!(shader.wgsl.contains("continuing"));
    assert!(shader.wgsl.contains("break if"));
    assert!(shader.wgsl.contains("continue;"));
}

#[test]
fn vector_math_and_component_conditions() {
    for width in 2..=4 {
        let v = Ty {
            scalar: Scalar::F32,
            lanes: width,
        };
        let value = e(v, K::Splat(f(2.0).into()));
        let neg = e(v, K::Unary(UnaryOp::Minus, value.clone().into()));
        let positive = binary(
            Ty {
                scalar: Scalar::Bool,
                lanes: width,
            },
            BinaryOp::Ge,
            value.clone(),
            neg.clone(),
        );
        let any = binary(positive.ty, BinaryOp::Or, positive.clone(), positive);
        let product = binary(v, BinaryOp::Mul, value, neg);
        validate(&kernel(vec![Stmt::If {
            condition: component(any, 0),
            accept: vec![Stmt::Write(OUT, global_x(), component(product, width - 1))],
            reject: vec![],
        }]));
    }
}

#[test]
fn entry_name_is_stable_with_source_identifier_collisions() {
    let mut k = kernel(vec![Stmt::Write(
        OUT,
        global_x(),
        e(F, K::Read(Array::Buffer(0), global_x().into())),
    )]);
    k.buffers[0].name = "main".into();
    k.buffers[1].name = "global_id".into();
    validate(&k);
}

#[test]
fn unused_parameters_keep_their_binding_numbers() {
    let mut k = kernel(vec![Stmt::Write(OUT, global_x(), f(1.))]);
    k.buffers[0].name = "var".into();
    let source = validate(&k).wgsl;
    let module = naga::front::wgsl::parse_str(&source).unwrap();
    let bindings = module
        .global_variables
        .iter()
        .map(|(_, g)| {
            let b = g.binding.as_ref().unwrap();
            (b.group, b.binding)
        })
        .collect::<Vec<_>>();
    assert_eq!(bindings, [(0, 0), (0, 1)]);
}

#[test]
fn empty_loops_and_branches() {
    let mut k = kernel(vec![
        Stmt::While {
            condition: e(BOOL, K::Bool(false)),
            body: vec![],
        },
        Stmt::For {
            index: 0,
            start: u(2),
            end: u(2),
            inclusive: false,
            body: vec![],
        },
        Stmt::If {
            condition: e(BOOL, K::Bool(true)),
            accept: vec![],
            reject: vec![],
        },
    ]);
    k.locals.push(Local {
        name: "loop".into(),
        ty: U,
    });
    validate(&k);
}

#[test]
fn integer_vector_arithmetic_and_buffer_casts() {
    let idx = global_x();
    let iv = Ty {
        scalar: Scalar::I32,
        lanes: 4,
    };
    let uv = Ty {
        scalar: Scalar::U32,
        lanes: 4,
    };
    let partial = e(I, K::Read(Array::Buffer(0), idx.clone().into()));
    let value = e(iv, K::Splat(partial.into()));
    let step = e(iv, K::Splat(i(3).into()));
    let quotient = binary(iv, BinaryOp::Div, value.clone(), step.clone());
    let remainder = binary(iv, BinaryOp::Rem, value, step);
    let result = e(
        uv,
        K::Cast(binary(iv, BinaryOp::Add, quotient, remainder).into()),
    );
    let mut k = kernel(vec![Stmt::Write(OUT, idx, component(result, 3))]);
    k.buffers[0].ty = I;
    k.buffers[1].ty = U;
    validate(&k);
}

#[test]
fn reconverging_branches_in_a_uniform_loop() {
    let lane = e(U, K::Builtin(Builtin::LocalIndex));
    let write = |x| Stmt::Write(Array::Shared(0), lane.clone(), f(x));
    let mut k = kernel(vec![Stmt::For {
        index: 0,
        start: u(0),
        end: u(64),
        inclusive: false,
        body: vec![
            Stmt::If {
                condition: binary(BOOL, BinaryOp::Lt, lane.clone(), u(128)),
                accept: vec![write(1.)],
                reject: vec![write(2.)],
            },
            Stmt::Barrier,
            Stmt::Write(
                OUT,
                global_x(),
                e(F, K::Read(Array::Shared(0), lane.clone().into())),
            ),
            Stmt::Barrier,
        ],
    }]);
    k.shared.push(Shared {
        name: "tile".into(),
        ty: F,
        len: 256,
    });
    k.locals.push(Local {
        name: "tile_index".into(),
        ty: U,
    });
    assert_eq!(validate(&k).wgsl.matches("workgroupBarrier()").count(), 2);
}

#[test]
fn reject_non_uniform_barriers_even_for_direct_ir_clients() {
    let branch = |stmt| Stmt::If {
        condition: binary(BOOL, BinaryOp::Lt, global_x(), u(17)),
        accept: vec![stmt],
        reject: vec![],
    };
    for body in [
        vec![branch(Stmt::Barrier)],
        vec![branch(Stmt::Return), Stmt::Barrier],
    ] {
        let error = compile(&kernel(body)).unwrap_err();
        assert!(error.contains("barrier"), "{error}");
    }
}

#[test]
fn reject_invalid_ir_before_serializing() {
    for stmt in [
        Stmt::Write(Array::Buffer(0), u(0), f(1.0)),
        Stmt::Write(OUT, u(0), i(1)),
        Stmt::Write(OUT, u(0), e(F, K::Local(19))),
        Stmt::Write(Array::Shared(4), u(2), f(1.0)),
        Stmt::If {
            condition: u(1),
            accept: vec![Stmt::Barrier],
            reject: vec![],
        },
        Stmt::Continue,
    ] {
        let k = kernel(vec![stmt]);
        assert!(compile(&k).is_err(), "{k:?}");
    }
    let mut k = kernel(vec![]);
    k.workgroup = [0, 1, 1];
    assert!(compile(&k).is_err());
}
