//! Human-readable benchmark results. No timings are read from disk.
use serde_json::Value;
use std::fmt::Write;

const VARIANTS: [(&str, &str); 4] = [
    ("velo", "Velo"),
    ("cpp", "常规 C++"),
    ("tuned", "手调 C++"),
    ("python", "Python 3"),
];

fn title(id: &str) -> &str {
    match id {
        "sort" => "读取与排序",
        "hash" => "哈希表读写",
        "graph" => "建图与 BFS",
        "matrix" => "矩阵乘法",
        "sieve" => "素数筛",
        "text" => "文本聚合",
        _ => id,
    }
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or("未检测到")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

fn number(value: &Value) -> String {
    value
        .as_f64()
        .map_or_else(|| "—".into(), |x| format!("{x:.2}"))
}

fn ratio(value: Option<f64>) -> String {
    match value {
        Some(x) if x > 0.0 && x < 0.005 => "＜0.01×".into(),
        Some(x) if x.is_finite() && x > 0.0 => format!("{x:.2}×"),
        _ => "—".into(),
    }
}

fn elapsed(variant: &Value) -> Option<f64> {
    variant["median_ms"]
        .as_f64()
        .filter(|&ms| ms > 0.0 && variant["available"] == true)
}

fn loc_diff(variants: &Value) -> Option<i64> {
    Some(variants["velo"]["main_loc"].as_i64()? - variants["python"]["main_loc"].as_i64()?)
}

fn summary(out: &mut String, cases: &[Value], lts: bool) {
    let mut shorter = 0;
    let mut compared = 0;
    for case in cases {
        let v = &case["variants"];
        if let Some(lines) = loc_diff(v) {
            compared += 1;
            shorter += usize::from(lines < 0);
        }
    }
    let controls = if lts { &VARIANTS[1..] } else { &VARIANTS[1..2] };
    for &(lane, label) in controls {
        let mut paired = 0;
        let mut faster = 0;
        for v in cases.iter().map(|c| &c["variants"]) {
            if let (Some(velo), Some(other)) = (elapsed(&v["velo"]), elapsed(&v[lane])) {
                paired += 1;
                faster += usize::from(velo < other);
            }
        }
        if paired > 0 {
            writeln!(
                out,
                "在 {paired} 项有{label} 对照的测试中，Velo 的中位耗时有 {faster} 项更低。"
            )
            .unwrap();
        } else {
            writeln!(out, "本轮没有可用的{label} 配对成绩。").unwrap();
        }
    }
    if compared > 0 {
        writeln!(out, "按主文件有效行数衡量，{compared} 组源码中有 {shorter} 组的 Velo 代码短于 Python。行数只反映这组写法的篇幅。").unwrap();
    }
    if lts {
        out.push_str("\n## 端到端中位耗时（ms）\n\n| 场景 | Velo | 常规 C++ | 手调 C++ | Python |\n|---|---:|---:|---:|---:|\n");
        for case in cases {
            let v = &case["variants"];
            write!(out, "| {} |", title(case["id"].as_str().unwrap())).unwrap();
            for (id, _) in VARIANTS {
                write!(out, " {} |", number(&v[id]["median_ms"])).unwrap();
            }
            out.push('\n');
        }
        out.push_str(
            "\n[原始样本与机器数据](v5_results.json) · [复现方法与计算口径](v4_arena/LTS.md)\n",
        );
        return;
    }
    out.push_str("\n## 调优前后与代码长度\n\n时间为进程端到端中位数，单位 ms。初轮与本轮之比大于 1 表示调优后更快。行数差取 Velo 主文件行数减去 Python 主文件行数。\n\n");
    out.push_str("| 场景 | 初轮 Velo | 本轮 Velo | 初轮 / 本轮 | 常规 C++ | 手调 C++ | 行数差 |\n|---|---:|---:|---:|---:|---:|---:|\n");
    for case in cases {
        let v = &case["variants"];
        let time = |id: &str| elapsed(&v[id]).map_or_else(|| "—".into(), |ms| format!("{ms:.2}"));
        let gain = case["baseline_ms"]
            .as_f64()
            .zip(elapsed(&v["velo"]))
            .map(|(initial, current)| initial / current);
        let diff = loc_diff(v).map_or_else(|| "—".into(), |d| format!("{d:+}"));
        writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {diff} |",
            title(case["id"].as_str().unwrap_or("")),
            number(&case["baseline_ms"]),
            time("velo"),
            ratio(gain),
            time("cpp"),
            time("tuned")
        )
        .unwrap();
    }
    out.push_str("\n[瓶颈定位和调优记录](v4_arena/TUNING.md) · [原始样本与机器数据](v4_results.json) · [一键复现](v4_arena/README.md)\n");
}

fn environment(out: &mut String, data: &Value) {
    let hw = &data["hardware"];
    let ram = hw["ram_bytes"].as_u64().filter(|n| *n > 0).map_or_else(
        || "内存容量未知".into(),
        |n| format!("{:.2} GiB 内存", n as f64 / 1073741824.0),
    );
    let cpus = hw["logical_cpus"].as_u64().filter(|n| *n > 0).map_or_else(
        || "逻辑处理器数量未知".into(),
        |n| format!("{n} 个逻辑处理器"),
    );
    writeln!(
        out,
        "\n## 环境与口径\n\n{}，{}，{cpus}，{ram}。\n",
        text(&hw["os"]),
        text(&hw["cpu"])
    )
    .unwrap();
    out.push_str("| 实现 | 检测到的工具链 | 编译或运行参数 |\n|---|---|---|\n");
    for (id, label) in VARIANTS {
        let tool = &data["compilers"][if id == "tuned" { "cpp" } else { id }];
        let flags = if tool.is_null() || data["flags"][id].is_null() {
            "—".to_owned()
        } else {
            format!("`{}`", text(&data["flags"][id]))
        };
        writeln!(out, "| {label} | {} | {flags} |", text(tool)).unwrap();
    }
    let warm = data["warmups"].as_u64().unwrap_or(3);
    let runs = data["runs"].as_u64().unwrap_or(10);
    writeln!(out, "\n- 各实现读取同一份[确定性输入](v4_arena/src/input.rs)。计时前先核对输出。每次运行都检查标准输出字节与 MD5。校验范围为各任务输出的摘要。").unwrap();
    writeln!(out, "- 每个可用版本预热 {warm} 次、正式运行 {runs} 次。各轮轮换执行顺序，计时包含进程启动、输入、计算与输出。小幅差异可能受调度和文件缓存影响。").unwrap();
    out.push_str("- 峰值取正式运行中最大的进程驻留内存，含解释器或运行时。Windows 读取 PeakWorkingSetSize，Unix 读取 ru_maxrss，按 1 MB = 1,000,000 字节换算。[采集代码](v4_arena/src/meter.rs)\n");
    out.push_str("- LOC 排除空行与整行注释。C++ 预处理指令和只含括号的行计入。含头文件列额外计入实际引用的本地辅助代码，见 [输出设置](suite/v4_arena/output.hpp) 和 [快速输入](suite/v4_arena/fast.hpp)。源码行数可以独立于工具链可用性统计。\n");
    out.push_str("- 本轮只比较给定机器、编译参数和源码。Velo 的 `--fast` 会跳过部分下标检查，只适合已验证输入。未运行的版本不参与耗时比较。破折号表示无数据。\n");
}

fn detail(out: &mut String, case: &Value) {
    let name = title(case["id"].as_str().unwrap_or(""));
    writeln!(out, "\n### {name}\n\n{}。\n", text(&case["description"])).unwrap();
    out.push_str("| 实现与源码 | 中位数 ms | P95 ms | 峰值 MB | 相对耗时 | 主文件 LOC | 含头文件 LOC |\n|---|---:|---:|---:|---:|---:|---:|\n");
    for (id, label) in VARIANTS {
        let v = &case["variants"][id];
        let path = text(&v["source"]).replace('\\', "/");
        let path = path.strip_prefix("benchmarks/").unwrap_or(&path);
        let loc = |key: &str| {
            v[key]
                .as_u64()
                .map_or_else(|| "—".into(), |n| n.to_string())
        };
        let main = loc("main_loc");
        let all = loc("loc");
        if elapsed(v).is_some() {
            writeln!(
                out,
                "| [{label}]({path}) | {} | {} | {} | {} | {main} | {all} |",
                number(&v["median_ms"]),
                number(&v["p95_ms"]),
                number(&v["peak_mb"]),
                ratio(v["speedup_vs_velo"].as_f64())
            )
            .unwrap();
        } else {
            writeln!(
                out,
                "| [{label}]({path}) | 未运行 | — | — | — | {main} | {all} |"
            )
            .unwrap();
        }
    }
    writeln!(
        out,
        "\n输入 MD5 `{}` · 输出 MD5 `{}`",
        text(&case["input_md5"]),
        text(&case["output_md5"])
    )
    .unwrap();
}

pub fn render(data: &Value) -> String {
    let lts = data["release"].is_string();
    let mut out = if let Some(version) = data["release"].as_str() {
        let channel = if version.contains("-rc.") { "RC" } else { "LTS" };
        format!("# Velo {version} {channel} 跨语言性能实测\n\n")
    } else {
        String::from("# Velo v4 · 跨语言运行速度与代码长度实测\n\n")
    };
    if data["generated_at"].is_string() {
        writeln!(out, "测试开始于 {}。\n", text(&data["generated_at"])).unwrap();
    }
    let cases = data["cases"].as_array().map_or(&[][..], Vec::as_slice);
    summary(&mut out, cases, lts);
    environment(&mut out, data);
    if let Some(preset) = data["preset_expansion"].as_str() {
        if lts {
            writeln!(out, "\n`--fast` 展开为 `{preset}`。编译器版本取自 `velo --version`。原始数据含编译器、静态库和源码指纹。").unwrap();
        } else {
            writeln!(out,"\n本轮编译器由仓库 Release 源码构建。版本号直接取自命令输出，开发阶段沿用包版本号。`--fast` 展开为 `{preset}`。JSON 同时记录编译器和静态库指纹。").unwrap();
        }
    }
    out.push_str("\n## 分项实测\n\n相对耗时为该版本中位耗时除以本轮 Velo 中位耗时。大于 1 表示 Velo 更快，小于 1 表示该版本更快。\n");
    for case in cases {
        detail(&mut out, case);
    }
    out
}
