//! Verify module policy propagation, including repeated CLI processes sharing a cache.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn write(&self, path: &str, value: &str) {
        fs::write(self.0.join(path), value).unwrap();
    }

    fn check(&self, prefix: &str) -> String {
        self.write("main.vl",&format!("{prefix}mod graph\nmod ordinary\nfn main():\n    print(graph.run() + ordinary.other())\n"));
        let output = Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .args(["check", "main.vl", "--sema", "--timings"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
fn parent_policy_applies_to_the_whole_subtree_and_leaves_siblings_alone() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("ownership modules {}", std::process::id()));
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    fs::create_dir(&root).unwrap();
    let p = Project(root);
    fs::create_dir(p.0.join("graph")).unwrap();
    p.write("graph.vl","mod nodes\ninclude \"extra.vlh\"\npub fn run() -> Int:\n    return nodes.count() + one()\n");
    p.write("extra.vlh", "fn one() -> Int\n");
    p.write("extra.vl", "fn one() -> Int:\n    return 1\n");
    p.write("graph/nodes.vl", "pub fn count() -> Int:\n    return 41\n");
    p.write("ordinary.vl", "pub fn other() -> Int:\n    return 0\n");

    let ordinary = p.check("");
    assert!(!ordinary.contains("@noarc"));
    let enabled = p.check("@noarc\n");
    for name in ["graph.run", "graph.nodes.count", "graph.one"] {
        assert!(enabled.contains(&format!("@noarc {name}:")), "{enabled}");
    }
    assert!(
        enabled.lines().any(|l| l.starts_with("ordinary.other:")),
        "{enabled}"
    );
    assert!(enabled.lines().any(|l| l.starts_with("main:")), "{enabled}");
    let whole = p.check("@noarc module\n");
    assert_eq!(
        whole.lines().filter(|l| l.starts_with("@noarc ")).count(),
        5,
        "{whole}"
    );
    let reverted = p.check("");
    assert!(!reverted.contains("@noarc"), "{reverted}");
}
