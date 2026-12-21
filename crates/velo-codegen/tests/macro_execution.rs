//! 同一棵宏展开后的 AST 经过类型检查、SSA 验证及原生执行。
use velo_ir::OptLevel;

#[test]
fn hygienic_macros_before_and_after_optimization() {
    let source = r#"from std.test import assert_eq

const BASE: Int = 40

macro add_base(x) = x + BASE
macro twice(x) = x + x
macro swap(a, b):
    let temp = a
    a = b
    b = temp

macro nested(a, b):
    let temp = 3
    swap!(a, b)
    assert_eq(temp, 3)

macro fill(x) = [x + i for i in 0..3]
macro make_adder(v) = lambda (i: Int) => i + v
macro transform(value, dest):
    fn helper(value: Int) -> Int:
        return add_base!(value)
    dest = helper(value: value)

fn main():
    let BASE = 10
    var temp, other = 17, 25
    nested!(temp, other)
    assert_eq(temp, 25)
    assert_eq(other, 17)
    swap!(temp, other)
    assert_eq(temp, 17)
    assert_eq(other, 25)
    assert_eq(add_base!(2), 42)
    assert_eq(twice(twice!(BASE + 1)), 44)
    let i = 10
    let values = fill!(i)
    assert_eq(values[2], 12)
    let add = make_adder!(i)
    assert_eq(add(2), 12)
    let use_macro = lambda (n: Int) => twice!(n + i)
    assert_eq(use_macro(1), 22)
    let helper = 99
    transform!(2, other)
    assert_eq(other, 42)
    assert_eq(helper, 99)
"#;
    let mut m =
        velo_parser::parse(source).unwrap_or_else(|d| panic!("{}", d.render("macros.vl", source)));
    let errors = velo_sema::macros::expand(&mut m);
    assert!(errors.is_empty(), "{errors:?}");
    let analysis = velo_sema::analyze(&m);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let program = velo_ir::lower_program(&analysis).unwrap();
    velo_opt::verify(&program).unwrap();
    for level in [OptLevel::O0, OptLevel::O3] {
        let mut optimized = program.clone();
        velo_opt::optimize(&mut optimized, level).unwrap();
        velo_opt::verify(&optimized).unwrap();
        // SAFETY: 源码是受控的测试数据；完整的类型检查与优化后 SSA 验证已通过。
        unsafe { velo_codegen::run_jit(&optimized) }.unwrap();
    }
}
