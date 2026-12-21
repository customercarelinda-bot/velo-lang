//! Check std.algo against deliberately simple reference implementations.
use std::{
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn scratch() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("algo-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn check(command: &mut Command, input: &str, expected: &str) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let output = std::thread::scope(|scope| {
        let writer = scope.spawn(move || pipe.write_all(input.as_bytes()));
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        writer.join().unwrap().unwrap();
        output
    });
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n")
            .trim_end(),
        expected.replace("\r\n", "\n").trim_end()
    );
}

struct Random(u64);
impl Random {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 32) as usize % n
    }
    fn delta(&mut self) -> i64 {
        self.next(2001) as i64 - 1000
    }
}

// The oracle walks parent links or recursively lists children. It has no
// chain numbering, interval decomposition, or lazy update state.
fn subtree(children: &[Vec<usize>], v: usize, out: &mut Vec<usize>) {
    out.push(v);
    for &child in &children[v] {
        subtree(children, child, out);
    }
}
fn ancestors(parent: &[usize], mut v: usize) -> Vec<usize> {
    let mut path = vec![v];
    while parent[v] != v {
        v = parent[v];
        path.push(v);
    }
    path
}

fn tree_input(rng: &mut Random, n: usize, modulus: i64) -> (String, String) {
    let mut ids: Vec<_> = (0..n).collect();
    for i in (1..n).rev() {
        ids.swap(i, rng.next(i + 1));
    }
    let root = ids[0];
    let mut parent = vec![root; n];
    let mut children = vec![vec![]; n];
    let mut weights: Vec<i64> = (0..n).map(|_| rng.delta()).collect();
    let mut input = format!("{n} 180 {} {modulus}\n", root + 1);
    for w in &weights {
        write!(input, "{w} ").unwrap();
    }
    input.push('\n');
    for i in 1..n {
        let p = ids[rng.next(i)];
        let v = ids[i];
        parent[v] = p;
        children[p].push(v);
        let (a, b) = if i % 2 == 0 { (v, p) } else { (p, v) };
        writeln!(input, "{} {}", a + 1, b + 1).unwrap();
    }
    let mut output = String::new();
    for _ in 0..180 {
        let op = 1 + rng.next(4);
        let u = rng.next(n);
        let mut nodes = vec![];
        write!(input, "{op} {}", u + 1).unwrap();
        if op <= 2 {
            let v = rng.next(n);
            write!(input, " {}", v + 1).unwrap();
            let mut a = ancestors(&parent, u);
            let mut b = ancestors(&parent, v);
            let mut lca = root;
            while !a.is_empty() && a.last() == b.last() {
                lca = a.pop().unwrap();
                b.pop();
            }
            nodes.extend(a);
            nodes.push(lca);
            nodes.extend(b);
        } else {
            subtree(&children, u, &mut nodes);
        }
        if op == 1 || op == 3 {
            let add = rng.delta();
            write!(input, " {add}").unwrap();
            for v in nodes {
                weights[v] += add;
            }
        } else {
            let sum: i64 = nodes.iter().map(|&v| weights[v]).sum();
            writeln!(output, "{}", sum.rem_euclid(modulus)).unwrap();
        }
        input.push('\n');
    }
    (input, output)
}

#[test]
fn hld_sample_and_randomized_paths_match_parent_walks() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hld_segtree_v2.vl");
    assert!(fs::read_to_string(&src).unwrap().lines().count() <= 50);
    let input = fs::read_to_string(src.with_extension("in")).unwrap();
    let expected = fs::read_to_string(src.with_extension("out")).unwrap();
    let cli = env!("CARGO_BIN_EXE_velo");
    check(
        Command::new(cli).args(["run", "-O0"]).arg(&src),
        &input,
        &expected,
    );
    let exe = scratch().join(format!("hld{}", std::env::consts::EXE_SUFFIX));
    let result = Command::new(cli)
        .args(["build", "-O3", "-o"])
        .arg(&exe)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    check(&mut Command::new(&exe), &input, &expected);
    let mut rng = Random(1729);
    for (n, modulus) in [
        (1, 1),
        (1, 11),
        (2, 7),
        (19, 97),
        (32, 256),
        (67, 1_000_000_007),
    ] {
        let (input, expected) = tree_input(&mut rng, n, modulus);
        check(&mut Command::new(&exe), &input, &expected);
    }
    fs::remove_file(exe.with_extension(if cfg!(target_env = "msvc") {
        "obj"
    } else {
        "o"
    }))
    .unwrap();
    fs::remove_file(exe).unwrap();
}

#[test]
fn affine_tags_match_direct_updates_including_negative_and_zero_multipliers() {
    let file = scratch().join("affine.vl");
    fs::write(
        &file,
        r#"from std.algo import SegTree
from std.io import FastScanner, FastWriter

fn main():
    sc = FastScanner.stdin()
    out = FastWriter.stdout()
    n, q = sc.next_i64(2)
    var t = SegTree.new([sc.next_i64() for _ in 0..n])
    for _ in 0..q:
        l, r, k, b = sc.next_i64(4)
        t.range_affine(l, r, k, b)
        x, y = sc.next_i64(2)
        out.writeln_i64(t.range_sum(x, y))
        out.writeln_i64(t.range_min(x, y))
        out.writeln_i64(t.range_max(x, y))
    out.flush()
"#,
    )
    .unwrap();
    let mut rng = Random(20261216);
    let n = 39;
    let mut values: Vec<_> = (0..n).map(|_| rng.delta()).collect();
    let mut input = format!("{n} 240\n");
    for x in &values {
        write!(input, "{x} ").unwrap();
    }
    input.push('\n');
    let mut expected = String::new();
    for step in 0..240 {
        let (l, r) = if step % 13 == 0 {
            (0, n)
        } else {
            let i = rng.next(n);
            (i, i + 1 + rng.next(n - i))
        };
        let k = if step % 13 == 0 {
            0
        } else {
            rng.next(5) as i64 - 2
        };
        let b = rng.delta();
        let x = rng.next(n);
        let y = x + 1 + rng.next(n - x);
        writeln!(input, "{l} {r} {k} {b} {x} {y}").unwrap();
        for v in &mut values[l..r] {
            *v = *v * k + b;
        }
        let range = &values[x..y];
        writeln!(
            expected,
            "{}\n{}\n{}",
            range.iter().sum::<i64>(),
            range.iter().min().unwrap(),
            range.iter().max().unwrap()
        )
        .unwrap();
    }
    check(
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .args(["run", "-O3"])
            .arg(&file),
        &input,
        &expected,
    );
    fs::remove_file(file).unwrap();
}
