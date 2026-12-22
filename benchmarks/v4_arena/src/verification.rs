//! Recompute published metrics from the recorded samples, without trusting
//! the generated Markdown or requiring a second benchmark run.
use super::*;

fn close(actual: &Value, expected: f64) {
    assert!(
        (actual.as_f64().unwrap() - expected).abs() < 1e-7,
        "{actual} vs {expected}"
    );
}

#[test]
fn published_data_matches_inputs_sources_and_samples() {
    verify_data(
        "benchmarks/v4_results.json",
        "benchmarks/V4_BENCHMARK_REPORT.md",
    );
}

#[test]
fn lts_release_checks_outputs_against_the_original_workloads() {
    verify_data(
        "benchmarks/v5_results.json",
        "benchmarks/V5_ARENA_REPORT.md",
    );
}

fn verify_data(results: &str, report: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| -> Value {
        serde_json::from_slice(&fs::read(root.join(path)).unwrap()).unwrap()
    };
    let data = read(results);
    let baseline = read("benchmarks/v4_arena/baseline.json");
    let lts = results == "benchmarks/v5_results.json";
    let suite = if lts { "v5" } else { "v4" };
    let dir = root.join(format!(
        "target/bench47/verify-{suite}-{}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(data["runs"], RUNS);
    assert_eq!(data["warmups"], WARM);
    assert_eq!(data["cases"].as_array().unwrap().len(), input::WORK.len());
    if lts {
        let release = data["release"].as_str().unwrap();
        assert!(release.starts_with("5."));
        assert_eq!(data["compilers"]["velo"], format!("velo {release}"));
        assert_eq!(data["seed"], 29);
    }
    for (index, (id, _)) in input::WORK.iter().enumerate() {
        let row = &data["cases"][index];
        assert_eq!(row["id"], *id);
        if lts {
            assert_eq!(row["input_md5"], baseline["cases"][index]["input_md5"]);
            assert_eq!(row["output_md5"], baseline["cases"][index]["output_md5"]);
            assert_eq!(row["jit_output_md5"], row["output_md5"]);
        }
        let input = dir.join(format!("{id}.in"));
        input::generate(id, &input).unwrap();
        assert_eq!(row["input_md5"], md5::digest(&fs::read(&input).unwrap()));
        fs::remove_file(input).unwrap();
        let digest = md5::digest(row["stdout"].as_str().unwrap().as_bytes());
        assert_eq!(row["output_md5"], digest);
        let cases = &row["variants"];
        let velo = cases["velo"]["median_ms"].as_f64().unwrap();
        for lane in LANES {
            let v = &cases[lane];
            assert_eq!(v["source"], source(id, lane));
            assert!(v["source_md5"].get(source(id, lane)).is_some());
            let mut total = 0;
            for (file, expected) in v["source_md5"].as_object().unwrap() {
                let code = fs::read_to_string(root.join(file)).unwrap();
                assert_eq!(md5::digest(code.as_bytes()), expected.as_str().unwrap());
                let lines = loc(&code, matches!(lane, "cpp" | "tuned"));
                if v["source"] == *file {
                    assert_eq!(v["main_loc"], lines);
                }
                total += lines;
            }
            assert_eq!(v["loc"], total);
            if v["available"] == false {
                assert!(v.get("samples_ms").is_none() && v.get("median_ms").is_none());
                continue;
            }
            assert_eq!(v["verified_runs"], 1 + WARM + RUNS);
            assert_eq!(v["output_md5"], digest);
            let mut ms: Vec<_> = v["samples_ms"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect();
            assert_eq!(ms.len(), RUNS);
            ms.sort_by(f64::total_cmp);
            assert!(ms[0] > 0.);
            let median = (ms[4] + ms[5]) / 2.;
            close(&v["median_ms"], median);
            close(&v["speedup_vs_velo"], median / velo);
            close(&v["p95_ms"], ms[9]);
            let peaks = v["samples_peak_bytes"].as_array().unwrap();
            assert_eq!(peaks.len(), RUNS);
            let peak = peaks
                .iter()
                .map(|x| x.as_u64().unwrap())
                .inspect(|&n| assert!(n > 0))
                .max()
                .unwrap();
            close(&v["peak_mb"], peak as f64 / 1e6);
        }
        if let Some(old) = row["baseline_ms"].as_f64() {
            close(&row["optimization_speedup"], old / velo);
            if baseline["hardware"] == data["hardware"]
                && baseline["cases"][index]["variants"]["velo"]["median_ms"] == row["baseline_ms"]
            {
                assert_eq!(row["input_md5"], baseline["cases"][index]["input_md5"]);
                assert_eq!(row["output_md5"], baseline["cases"][index]["output_md5"]);
            }
        }
    }
    fs::remove_dir(dir).unwrap();
    let published = fs::read_to_string(root.join(report)).unwrap();
    assert_eq!(published.replace("\r\n", "\n"), report::render(&data));
}

#[test]
fn missing_tools_have_no_synthetic_timings() {
    let data = json!({"cases":[{"id":"sort","variants":{
        "velo":{"source":"sort.vl","median_ms":1.0,"available":true},
        "cpp":{"source":"sort.cpp","available":false},
        "tuned":{"source":"sort_fast.cpp","available":false},
        "python":{"source":"sort.py","available":false}
    }}]});
    let md = report::render(&data);
    assert_eq!(md.matches("未运行 |").count(), 3);
    assert!(md.contains("没有可用的常规 C++"));
}

#[test]
fn loc_keeps_directives_and_braces() {
    assert_eq!(
        loc("#include <cstdio>\n\n// note\nint main() {\n}\n", true),
        3
    );
    assert_eq!(loc("  # note\n\nprint(x) # inline\n", false), 1);
}
