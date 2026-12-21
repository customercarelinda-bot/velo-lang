//! Verify the published, standalone report against actual JIT executions.
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Project(PathBuf);
impl Project {
    fn new(name: &str, src: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("profile {name} {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.vl"), src).unwrap();
        Self(dir)
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .args(["profile", "main.vl"])
            .args(args)
            .output()
            .unwrap()
    }
    fn report(&self, args: &[&str], path: &str) -> String {
        let result = self.run(args);
        assert!(result.status.success(), "{args:?}: {result:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("42"),
            "{result:?}"
        );
        let doc = fs::read_to_string(self.0.join(path)).unwrap();
        for element in [
            "<!doctype html>",
            "Content-Security-Policy",
            "<svg id=\"flamegraph\"",
            "data-self=",
            "data-total=",
            "data-count=",
            "data-source=",
            "data-name=\"main\"",
            "id=\"search\"",
            "function highlight(",
            "function zoom(",
            "classList.toggle('match'",
            "自身耗时",
            "累计耗时",
            "id=\"own-share\"",
            "id=\"inclusive-share\"",
            "</html>",
        ] {
            assert!(doc.contains(element), "missing {element}");
        }
        for external in [
            "https:",
            "http:",
            "<script src=",
            "<link ",
            "fetch(",
            "innerHTML",
        ] {
            assert!(
                !doc.contains(external),
                "unexpected dependency or unsafe sink {external}"
            );
        }
        doc
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn field<'a>(frame: &'a str, key: &str) -> &'a str {
    frame
        .split_once(&format!("data-{key}=\""))
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0
}

#[test]
fn instrument_records_real_recursive_paths_with_self_and_inclusive_time() {
    let p = Project::new(
        "instrument",
        "@inline(never)
fn add(n: Int) -> Int:
    if n == 0:
        return 0
    return n + add(n - 1)
fn main():
    print(add(6) + add(6))
",
    );
    let doc = p.report(
        &["--mode", "instrument", "-o", "traces/nested.html"],
        "traces/nested.html",
    );
    assert!(doc.contains("data-mode=\"instrument\""));
    let nodes: Vec<_> = doc
        .lines()
        .filter(|s| s.starts_with("<g class=\"frame\""))
        .collect();
    let calls: Vec<_> = nodes
        .iter()
        .copied()
        .filter(|s| field(s, "name") == "add")
        .collect();
    assert_eq!(calls.len(), 7);
    for (i, frame) in calls.iter().enumerate() {
        assert_eq!(field(frame, "count"), "2");
        assert_eq!(field(frame, "depth").parse::<usize>().unwrap(), i + 1);
        let parent = field(frame, "parent").parse::<usize>().unwrap();
        assert_eq!(
            field(nodes[parent], "name"),
            if i == 0 { "main" } else { "add" }
        );
    }
    for frame in &nodes {
        let ns = |n: &str, key: &str| field(n, key).parse::<u64>().unwrap();
        let children: u64 = nodes
            .iter()
            .filter(|child| field(child, "parent") == field(frame, "id"))
            .map(|s| ns(s, "total"))
            .sum();
        assert_eq!(ns(frame, "total"), children + ns(frame, "self"));
    }
}

#[test]
fn sample_probes_an_active_stack_even_when_no_other_function_is_entered() {
    let p = Project::new(
        "timer",
        "from std.time import sleep_ms
@inline(never)
fn wait():
    sleep_ms(40)
fn main():
    wait()
    print(42)
",
    );
    let doc = p.report(&[], "flamegraph.html");
    assert!(doc.contains("data-mode=\"sample\""));
    let wait = doc
        .lines()
        .find(|s| s.contains("data-name=\"wait\""))
        .expect("missing suspended frame");
    assert!(field(wait, "count").parse::<usize>().unwrap() > 0);
    assert_eq!(field(wait, "depth"), "1");
}

#[test]
fn short_sample_explicit_mode_and_source_output_protection() {
    let src = "fn main():\n    print(42)\n";
    let p = Project::new("quick", src);
    let doc = p.report(&["--mode", "sample", "-o", "quick.html"], "quick.html");
    assert!(doc.contains("data-mode=\"sample\""));
    assert!(!p.run(&["-o", "main.vl"]).status.success());
    assert_eq!(fs::read_to_string(p.0.join("main.vl")).unwrap(), src);
    assert!(!p.run(&["--mode", "unknown"]).status.success());
}

#[test]
fn runtime_failure_preserves_the_previous_report() {
    let p = Project::new(
        "failed",
        "from std.test import assert\nfn main():\n    assert(false)\n",
    );
    fs::write(p.0.join("flamegraph.html"), "prior").unwrap();
    assert!(!p.run(&["--mode", "instrument"]).status.success());
    assert_eq!(
        fs::read_to_string(p.0.join("flamegraph.html")).unwrap(),
        "prior"
    );
}
