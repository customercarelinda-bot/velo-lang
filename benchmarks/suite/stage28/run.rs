//! Independent process-level runner. Compile via run.ps1, no Cargo dependency.
#[path = "../../../crates/velo-cli/src/bench/md5.rs"]
mod md5;
use std::{
    env,
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
    process::Command,
    time::Instant,
};

const WORK: &[(&str, &str)] = &[
    ("map", "600000"),
    ("sort", "750000"),
    ("strings", "400000"),
    ("io", "400000"),
    ("stencil", "1500000 3"),
    ("scratch", "256 12000"),
    ("prefix", "1500000 3"),
    ("dot", "400003 96 1.25 2.0"),
    ("matrix", "224 1.25 2.0"),
    ("tail", "5000000"),
];

fn input(path: &Path, name: &str, header: &str) {
    let mut out = BufWriter::new(File::create(path).unwrap());
    writeln!(out, "{header}").unwrap();
    let mut seed = 28_u64;
    if matches!(name, "io" | "sort" | "strings") {
        for i in 0..header.parse::<usize>().unwrap() {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let x = (seed >> 32) as i32;
            if name == "strings" {
                writeln!(out, "v{:08x}-{:06}", x as u32, i).unwrap();
            } else {
                writeln!(out, "{x}").unwrap();
            }
        }
    }
    out.flush().unwrap();
}

fn main() {
    let base = env::args_os().nth(1).expect("output directory");
    let dir = Path::new(&base);
    let smoke = env::args_os().any(|s| s == "--smoke");
    let warm = if smoke { 0 } else { 3 };
    let runs = if smoke { 1 } else { 10 };
    let mut table =
        File::create(dir.join(if smoke { "smoke.tsv" } else { "samples.tsv" })).unwrap();
    writeln!(
        table,
        "case\tvariant\tinput_md5\toutput_md5\tmedian_ms\tp95_ms\traw_ms"
    )
    .unwrap();
    for &(name, header) in WORK {
        let data = dir.join(format!("{name}.in"));
        input(&data, name, header);
        let in_hash = md5::digest(&fs::read(&data).unwrap());
        let mut kinds = vec!["before", "after", "fast", "O2", "O3", "native"];
        if name == "io" {
            kinds.push("stdio");
        }
        let mut samples = vec![Vec::new(); kinds.len()];
        let mut reference = None;
        let mut output_hash = String::new();
        for round in 0..warm + runs {
            for step in 0..kinds.len() {
                let k = (round + step) % kinds.len();
                let kind = kinds[k];
                let mut cmd = if k < 3 {
                    Command::new(
                        dir.join(kind)
                            .join(name)
                            .with_extension(env::consts::EXE_EXTENSION),
                    )
                } else {
                    let stdio = kind == "stdio";
                    let exe = if stdio { "native" } else { kind };
                    let mut c =
                        Command::new(dir.join(exe).with_extension(env::consts::EXE_EXTENSION));
                    c.arg(if stdio { "stdio" } else { name });
                    c
                };
                let output = dir.join("current.out");
                cmd.stdin(File::open(&data).unwrap())
                    .stdout(File::create(&output).unwrap());
                let start = Instant::now();
                let status = cmd.status().expect("execute candidate");
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                assert!(status.success(), "{name} {kind}: {status}");
                let bytes = fs::read(output).unwrap();
                assert!(!bytes.is_empty());
                let hash = md5::digest(&bytes);
                if let Some(expected) = &reference {
                    assert!(
                        expected == &bytes && hash == output_hash,
                        "{name} {kind}: got {hash} instead of {output_hash}: {:?}",
                        String::from_utf8_lossy(&bytes[..bytes.len().min(80)])
                    );
                } else {
                    reference = Some(bytes);
                    output_hash = hash;
                }
                if round >= warm {
                    samples[k].push(ms);
                }
            }
        }
        for (kind, mut values) in kinds.into_iter().zip(samples) {
            let raw = values
                .iter()
                .map(|v| format!("{v:.4}"))
                .collect::<Vec<_>>()
                .join(",");
            values.sort_by(f64::total_cmp);
            let median = (values[(runs - 1) / 2] + values[runs / 2]) * 0.5;
            let p95 = values[(runs * 95).div_ceil(100) - 1];
            writeln!(
                table,
                "{name}\t{kind}\t{in_hash}\t{output_hash}\t{median:.4}\t{p95:.4}\t{raw}"
            )
            .unwrap();
            print!("{kind}={median:.2} ");
        }
        println!("{name} {output_hash}");
    }
}
