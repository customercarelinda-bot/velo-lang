use super::{Measurement, references::FLAGS, references::Tools};
use std::{fmt::Write, fs, path::Path};

/// Median of the ordered observations and nearest-rank P95, in milliseconds.
fn stats(values: &[u128]) -> (f64, f64) {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let median = (sorted[(n - 1) / 2] as f64 + sorted[n / 2] as f64) / 2.0;
    let p95 = sorted[(n * 95).div_ceil(100) - 1] as f64;
    (median / 1e6, p95 / 1e6)
}

fn render(
    data: &[Measurement],
    tools: Option<&Tools>,
    warmup: usize,
    runs: usize,
    small: bool,
) -> String {
    let mut out = String::from("# Velo v5.0 性能回归报告\n\n");
    let cpu = std::env::var("PROCESSOR_IDENTIFIER")
        .unwrap_or_else(|_| std::env::consts::ARCH.to_string());
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let scale = if small {
        "缩小规模验证"
    } else {
        "完整规模"
    };
    writeln!(
        out,
        "{scale}，velo-cli 工作区包版本 {}，{} {}，{cpu}，可用逻辑处理器 {workers} 个。",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
    .unwrap();
    writeln!(
        out,
        "\n基线为 `-O0`，优化版为 `-O3 --lto -C target-cpu=native`。"
    )
    .unwrap();
    if let Some(t) = tools {
        writeln!(
            out,
            "对照工具为 `{}` 和 `{}`。原生对照参数为 `{}`，脚本在计时前编译为字节码。",
            t.versions[0],
            t.versions[1],
            FLAGS.join(" ")
        )
        .unwrap();
    }
    writeln!(out,"\n各版本串行轮换，独立进程预热 {warmup} 次后实测 {runs} 次。墙钟时间包含进程启动、输入、计算和输出，排除数据生成、编译和输出校验。每次逐字节核对标准输出及其 MD5。P95 采用最近秩，{runs} 次样本取第 {} 小值。", (runs*95).div_ceil(100)).unwrap();
    out.push_str("\n## 中位数与 P95\n\n时间列均为中位数 / P95，单位为毫秒。加速比为基线中位数除以优化版中位数。");
    if tools.is_some() {
        out.push_str("差距为 (优化版中位数 ÷ 原生对照中位数 − 1) × 100%，正数表示 Velo 用时更长。");
    }
    out.push_str("\n\n| 场景 | Velo O0 | Velo O3 | 加速比 |");
    if tools.is_some() {
        write!(
            out,
            " {0} | {1} | 相对 {0} 的耗时差距 |",
            data[0].versions[2].name, data[0].versions[3].name
        )
        .unwrap();
    }
    out.push_str("\n| --- | ---: | ---: | ---: |");
    if tools.is_some() {
        out.push_str(" ---: | ---: | ---: |");
    }
    out.push('\n');
    for m in data {
        let summary = m
            .versions
            .iter()
            .map(|v| stats(&v.samples))
            .collect::<Vec<_>>();
        let time = |i: usize| format!("{:.3} / {:.3}", summary[i].0, summary[i].1);
        write!(
            out,
            "| {} | {} | {} | {:.3}× |",
            m.case.name(),
            time(0),
            time(1),
            summary[0].0 / summary[1].0
        )
        .unwrap();
        if tools.is_some() {
            write!(
                out,
                " {} | {} | {:+.2}% |",
                time(2),
                time(3),
                100. * (summary[1].0 / summary[2].0 - 1.)
            )
            .unwrap();
        }
        out.push('\n');
    }
    out.push_str("\n## 输入与输出校验\n\n");
    writeln!(out,"生成器使用 SplitMix64，初始状态为 `0x{:016x}`。光追使用固定种子 42。JSON 只覆盖生成器定义的行式记录格式。",super::generate::SEED).unwrap();
    out.push_str("\n| 场景 | 输入 MD5 | 一致的标准输出 MD5 |\n| --- | --- | --- |\n");
    for m in data {
        writeln!(
            out,
            "| {} | `{}` | `{}` |",
            m.case.name(),
            m.input_hash,
            m.output_hash
        )
        .unwrap();
    }
    out.push_str("\n## 每轮原始耗时\n\n单位为纳秒，依次列出实测轮次，未计入预热。\n\n| 场景 | 版本 | 样本 |\n| --- | --- | --- |\n");
    for m in data {
        for v in &m.versions {
            let series = v
                .samples
                .iter()
                .map(u128::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(out, "| {} | {} | {series} |", m.case.name(), v.name).unwrap();
        }
    }
    if tools.is_some() && !small && data.len() == 6 {
        out.push_str("\n在仓库根目录执行 `velo bench --compare-cpp` 可重新测量。见[场景、位宽与方法](suite/README.md)。\n");
    }
    out
}

pub(super) fn write(
    path: &Path,
    data: &[Measurement],
    tools: Option<&Tools>,
    warmup: usize,
    runs: usize,
    small: bool,
) -> Result<(), String> {
    let doc = render(data, tools, warmup, runs, small);
    let temp = path.with_extension(format!("md.{}.tmp", std::process::id()));
    fs::write(&temp, doc)
        .and_then(|_| fs::rename(&temp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[test]
fn median_and_p95_are_order_independent() {
    assert_eq!(
        stats(&[10, 1, 4, 2, 8, 3, 9, 6, 7, 5].map(|x| x * 1_000_000)),
        (5.5, 10.0)
    );
    assert_eq!(
        stats(&(1..=21).map(|x| x * 1_000_000).collect::<Vec<_>>()),
        (11.0, 20.0)
    );
}
