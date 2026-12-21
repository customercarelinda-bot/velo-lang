use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};

pub const WORK: [(&str, &str); 6] = [
    ("sort", "1,000,000 个 i32 范围的整数，i64 排序和顺序校验"),
    ("hash", "1,000,000 次写入 + 1,000,000 次查询"),
    ("graph", "500,000 顶点，1,000,000 无向边，动态插入与 BFS"),
    ("matrix", "512 × 512 双精度稠密矩阵乘法"),
    ("sieve", "埃氏筛至 20,000,000，统计个数和总和"),
    ("text", "100,000 行 ASCII 键值，4,096 种键"),
];

pub fn generate(name: &str, path: &Path) -> io::Result<()> {
    let mut out = io::BufWriter::new(File::create(path)?);
    let mut seed = 29u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 32) as u32
    };
    match name {
        "sort" => {
            writeln!(out, "1000000")?;
            for _ in 0..1_000_000 {
                writeln!(out, "{}", next() as i32)?;
            }
        }
        "hash" => writeln!(out, "1000000 {}", next() % 2147483646 + 1)?,
        "graph" => {
            let (n, m) = (500000, 1000000);
            writeln!(out, "{n} {m}")?;
            // A random recursive spanning tree, then non-self edges.
            // Parallel edges are valid and are processed by every implementation.
            for v in 1..n {
                writeln!(out, "{} {v}", next() % v)?;
            }
            for _ in n - 1..m {
                let u = next() % n;
                let v = (u + 1 + next() % (n - 1)) % n;
                writeln!(out, "{u} {v}")?;
            }
        }
        "matrix" => {
            writeln!(out, "512")?;
            for _ in 0..1024 {
                for col in 0..512 {
                    write!(
                        out,
                        "{}{}",
                        if col == 0 { "" } else { " " },
                        (next() % 17) as i32 - 8
                    )?;
                }
                writeln!(out)?;
            }
        }
        "sieve" => writeln!(out, "20000000")?,
        "text" => {
            writeln!(out, "100000")?;
            for _ in 0..100_000 {
                writeln!(out, "user{:04}:{}", next() % 4096, next() % 999999 + 1)?;
            }
        }
        _ => unreachable!(),
    }
    out.flush()
}
