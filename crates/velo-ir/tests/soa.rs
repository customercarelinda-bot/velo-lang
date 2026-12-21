use velo_ir::{Op, OptLevel, Program};

fn lower(source: &str) -> Program {
    let m = velo_parser::parse(source).unwrap();
    let a = velo_sema::analyze(&m);
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let p = velo_ir::lower_program(&a).unwrap();
    velo_opt::verify(&p).unwrap();
    p
}

#[test]
fn hot_scalar_access_uses_column_storage_without_materializing_rows() {
    let p = lower(
        r#"struct Point:
    x: Float
    y: Float

@soa
struct Enemy:
    position: Point
    hp: Int

fn hp_at(enemies: Vec[Enemy], i: Int) -> Int:
    return enemies[i].hp

fn main():
    let units = [Enemy(Point(1.0, 0.0), 5)]
    print(hp_at(units, 0))
"#,
    );
    let calls = |p: &Program, name: &str, symbol: &str| {
        p.functions[name]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter(|i| matches!(&i.op, Op::Runtime(n, ..) if n == symbol))
            .count()
    };
    // The vector owns three independent Words buffers. Point is flattened.
    assert_eq!(calls(&p, "main", "velo_words_with_capacity"), 3);
    assert_eq!(calls(&p, "main", "velo_words_push"), 3);
    for level in [OptLevel::O0, OptLevel::O3] {
        let mut p = p.clone();
        velo_opt::optimize(&mut p, level).unwrap();
        velo_opt::verify(&p).unwrap();
        assert_eq!(calls(&p, "hp_at", "velo_words_data"), 1);
        assert_eq!(calls(&p, "hp_at", "velo_record_new"), 0);
        assert_eq!(calls(&p, "hp_at", "velo_words_get"), 0);
        for i in p.functions["hp_at"].blocks.iter().flat_map(|b| &b.insts) {
            assert!(!matches!(i.op, Op::Retain(_) | Op::Release(_)));
        }
    }
}

#[test]
fn float_column_loop_vectorizes_with_a_checked_scalar_tail() {
    let mut p = lower(
        r#"@soa
struct Body:
    x: Float
    velocity: Float

@inline(never)
fn advance(mut bodies: Vec[Body], n: Int):
    for i in 0..n:
        bodies[i].x = bodies[i].x + bodies[i].velocity

fn main():
    var bodies = [Body(1.0, 0.5)] * 35
    advance(bodies, 35)
    print(bodies[34].x)
"#,
    );
    velo_opt::optimize(&mut p, OptLevel::O3).unwrap();
    velo_opt::verify(&p).unwrap();
    let fun = &p.functions["advance"];
    assert!(
        fun.blocks.iter().flat_map(|b| &b.insts).any(|i| matches!(
            i.op,
            Op::Simd(velo_ir::SimdKind::F64x4, velo_ir::SimdOp::Add, _)
        )),
        "{fun:#?}"
    );
    assert!(fun.blocks.iter().flat_map(|b| &b.insts).any(
        |i| matches!(&i.op, Op::Data(data) if data == velo_ir::SOA_BOUNDS_MESSAGE.as_bytes())
    ));
}

#[test]
fn noarc_columnar_comprehension_and_update_are_unique() {
    let p = lower(
        r#"@soa
struct Body:
    x: Int
    dx: Int

@noarc
fn advance(mut bodies: Vec[Body]):
    for i in 0..bodies.len():
        bodies[i].x = bodies[i].x + bodies[i].dx

@noarc
fn main():
    var bodies = [Body(1, 3) for i in 0..33]
    advance(bodies)
    print(bodies[32].x)
"#,
    );
    for fun in ["main", "advance"] {
        for i in p.functions[fun].blocks.iter().flat_map(|b| &b.insts) {
            assert!(!matches!(i.op, Op::Retain(_) | Op::Release(_)));
            assert!(!matches!(&i.op, Op::Runtime(n, ..)
                if matches!(n.as_str(), "velo_arc_retain" | "velo_arc_release")));
        }
    }
}

#[test]
fn incompatible_layouts_are_reported_before_lowering() {
    for decl in [
        "@soa\nclass A:\n    x: Int\n",
        "@soa\n@repr(C)\nstruct A:\n    x: Int\n",
        "@soa\n@soa\nstruct A:\n    x: Int\n",
    ] {
        assert!(velo_parser::parse(decl).is_err(), "{decl}");
    }
    for source in [
        "@soa\nstruct E:\n    items: Vec[Int]\n",
        "@soa\nstruct E:\n    x: Int\nimpl E:\n    fn __drop__(mut self):\n        print(self.x)\n",
    ] {
        let m = velo_parser::parse(source).unwrap();
        let a = velo_sema::analyze(&m);
        assert!(
            a.diagnostics.iter().any(|d| d.message.contains("@soa")),
            "{:?}",
            a.diagnostics
        );
    }
}

#[test]
fn paired_benchmarks_only_differ_in_storage() {
    let soa = include_str!("../../../examples/phase42/soa.vl");
    let aos = include_str!("../../../examples/phase42/aos.vl");
    assert_eq!(soa.replace("@soa\n", ""), aos);
    for source in [aos, soa] {
        let mut program = lower(source);
        velo_opt::optimize(&mut program, OptLevel::O3).unwrap();
        velo_opt::verify(&program).unwrap();
    }
}
