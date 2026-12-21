//! Independent integer oracle. No Velo compiler is used to construct expectations.
use fastrand::Rng;
pub struct Case {
    pub family: &'static str,
    pub source: String,
    pub stdout: Vec<u8>,
    pub exit: i32,
}
fn case(family: &'static str, source: String, expected: &[i64]) -> Case {
    let stdout = expected
        .iter()
        .map(|n| format!("{n}\n"))
        .collect::<String>()
        .into_bytes();
    Case {
        family,
        source,
        stdout,
        exit: 0,
    }
}
fn main_case(family: &'static str, body: String, expected: &[i64]) -> Case {
    case(family, format!("fn main():\n    {body}\n"), expected)
}
pub fn generate(seed: u64, count: usize) -> Vec<Case> {
    let mut r = Rng::with_seed(seed);
    (0..count).map(|i| generate_case(&mut r, i)).collect()
}

fn generate_case(r: &mut Rng, i: usize) -> Case {
    let a = r.i64(2..100000);
    let b = r.i64(2..97);
    let scale = r.i64(2..33);
    let max = i64::MAX;
    let min = i64::MIN;
    match i % 20 {
        0 => main_case(
            "signed-edge",
            format!(
                r#"let lo = {min}
    let hi = {max}
    print(lo)
    print(hi)
    print(lo + {a})
    print(hi - {b})"#
            ),
            &[min, max, min + a, max - b],
        ),
        1 => main_case(
            "remainder",
            format!(
                r#"let n = -{a}
    print(n % {b})
    print(n % -{b})
    print({a} % -{b})
    print(n / {b})"#
            ),
            &[-a % b, -a % -b, a % -b, -a / b],
        ),
        2 => {
            let depth = r.i64(200..490);
            case(
                "recursion",
                format!(
                    r#"fn sum(n: Int) -> Int:
    if n == 0:
        return {a}
    return n + sum(n - 1)
fn main():
    print(sum({depth}))
"#
                ),
                &[a + depth * (depth + 1) / 2],
            )
        }
        3 => main_case(
            "lambda",
            format!(
                r#"var bias = {a}
    let add = lambda (n: Int) => n + bias
    bias = {b}
    print(add({scale}))"#
            ),
            &[a + scale],
        ),
        4 => main_case(
            "capture",
            format!(
                r#"var x = {a}
    fn bump(n: Int) -> Int:
        x = x + n
        return x
    print(bump({b}))
    print(bump(-{scale}))"#
            ),
            &[a + b, a + b - scale],
        ),
        5 => case(
            "raii",
            format!(
                r#"struct Guard:
    id: Int
impl Guard:
    fn __drop__(mut self):
        print(self.id)
fn work(n: Int):
    let a = Guard(n)
    if n < {b}:
        return
    try:
        let inner = Guard(n + {scale})
        raise "stop"
    catch err:
        print({a})
fn main():
    work(1)
    work({b})
"#
            ),
            &[1, b + scale, a, b],
        ),
        6 => {
            let at = r.i64(0..=2);
            main_case(
                "slice",
                format!(
                    r#"let values = [{a}, {b}]
    let empty = values[{at}:{at}]
    print(empty.len())
    print(values[0])"#
                ),
                &[0, a],
            )
        }
        7 => case(
            "soa",
            format!(
                r#"@soa
struct Enemy:
    hp: Int
fn main():
    var items = [Enemy({a}), Enemy({b})]
    items.push(Enemy({scale}))
    print(items[2].hp)
    items.pop()
    print(items.len())
    print(items[0].hp)
"#
            ),
            &[scale, 2, a],
        ),
        8..=11 => {
            let (name, x, op, y) = match i % 20 {
                8 => ("overflow-add", max - b, "+", b + 1),
                9 => ("overflow-sub", min + b, "-", b + 1),
                10 => ("overflow-mul", max / scale + 1, "*", scale),
                _ => ("overflow-rem", min, "% ", -1),
            };
            // Operand is a runtime variable. A failed build is never a passing trap.
            let mut c = main_case(
                name,
                format!(
                    r#"let value = {x}
    print({a})
    print(value {op} {y})"#
                ),
                &[a],
            );
            c.exit = 101;
            c
        }
        12 => {
            let n = r.i64(2..48);
            let v = (0..n)
                .map(|j| if j % 2 == 0 { j * b } else { -j })
                .sum::<i64>();
            main_case(
                "loop-phi",
                format!(
                    r#"var total = 0
    for j in 0..{n}:
        if j % 2 == 0:
            total = total + j * {b}
        else:
            total = total - j
    print(total)"#
                ),
                &[v],
            )
        }
        13 => case(
            "branch",
            format!(
                r#"fn eval(x: Int) -> Int:
    if x < 0:
        return x * {scale}
    return x / {b}
fn main():
    print(eval(-{a}))
    print(eval({a}))
"#
            ),
            &[-a * scale, a / b],
        ),
        14 => main_case(
            "min-div",
            format!(
                r#"let x = {min}
    print(x / {b})
    print(x % {b})
    print(x % {scale})"#
            ),
            &[min / b, min % b, min % scale],
        ),
        16 => case(
            "early-drop",
            format!(
                r#"struct Token:
    id: Int
impl Token:
    fn __drop__(mut self):
        print(self.id)
fn take(x: Int) -> Int:
    let outer = Token(x)
    try:
        let first = Token(x + {b})
        let last = Token(x + {scale})
        if x > 0:
            return x - 1
        raise "recover"
    catch err:
        let recovery = Token({a})
        return x + 1
fn main():
    print(take({a}))
    print(take(-{a}))
"#
            ),
            &[a + scale, a + b, a, a - 1, -a + scale, -a + b, a, -a, 1 - a],
        ),
        17 => case(
            "soa-reuse",
            format!(
                r#"@soa
struct UnitData:
    x: Int
    y: Int
fn main():
    var v = [UnitData({a}, {b}), UnitData({b}, {a})]
    v.push(UnitData({scale}, {b}))
    print(v[2].x + v[1].y)
    v.pop()
    v.pop()
    v.push(UnitData({b}, {scale}))
    print(v[0].x + v[1].y + v.len())
"#
            ),
            &[scale + a, a + scale + 2],
        ),
        18 => main_case(
            "nested-capture",
            format!(
                r#"var x = {a}
    fn step(n: Int) -> Int:
        x = x + n
        return x
    fn pair(y: Int) -> Int:
        return step(y) + step(y * 2)
    print(pair(-{b}))
    print(step({scale}))"#
            ),
            &[2 * a - 4 * b, a - 3 * b + scale],
        ),
        19 => {
            let mut c = main_case(
                "overflow-div",
                format!(
                    r#"let n = {min}
    print({a})
    print(n / -1)"#
                ),
                &[a],
            );
            c.exit = 101;
            c
        }
        _ => {
            let mut v = a;
            let mut expr = "x".to_owned();
            for _ in 0..r.usize(3..12) {
                let k = r.i64(2..16);
                let (op, result) = match r.u8(0..5) {
                    0 => ("+", v + k),
                    1 => ("-", v - k),
                    2 => ("*", v * k),
                    3 => ("/", v / k),
                    _ => ("%", v % k),
                };
                expr = format!("({expr} {op} {k})");
                v = result;
            }
            main_case(
                "expression",
                format!(
                    r#"let x = {a}
    print({expr})"#
                ),
                &[v],
            )
        }
    }
}
#[test]
fn randomized_sources_are_legal() {
    let cases = generate(43, 160);
    let unique = cases
        .iter()
        .map(|c| &c.source)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(unique.len(), 160);
    for c in cases {
        let m = velo_parser::parse(&c.source).unwrap();
        let a = velo_sema::analyze(&m);
        assert!(a.diagnostics.is_empty(), "{} {:?}", c.source, a.diagnostics);
        let mut ir = velo_ir::lower_program(&a).unwrap();
        velo_opt::optimize_with_options(
            &mut ir,
            velo_ir::OptLevel::O3,
            velo_opt::Options {
                verify_each: true,
                lto: true,
                unchecked_bounds: true,
                ..Default::default()
            },
        )
        .unwrap();
    }
}
