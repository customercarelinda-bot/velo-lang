//! 通过真正的 velo 进程验证跨文件解析、缓存和机器码结果。
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "vlh {}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn set(&self, path: &str, text: &str) -> PathBuf {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        file
    }
    fn cmd(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&self.0)
            .args(["--lang", "en", "--color", "never"])
            .args(args)
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> (String, String) {
        let r = self.cmd(args);
        assert!(r.status.success(), "{args:?}: {r:?}");
        (
            String::from_utf8(r.stdout).unwrap().replace('\r', ""),
            String::from_utf8(r.stderr).unwrap(),
        )
    }
    fn fail(&self, args: &[&str]) -> String {
        let r = self.cmd(args);
        assert!(!r.status.success(), "{args:?}: {r:?}");
        let d = String::from_utf8(r.stderr).unwrap();
        assert!(d.contains('~') && !d.contains("panicked"), "{d}");
        d
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn pch_keeps_extern_and_repr_and_discards_pre_ffi_payloads() {
    let p = Fixture::new();
    let src = "@repr(C) struct Point:\n    x: i32\nextern \"C\" fn translate(p: Point)\n";
    p.set("native.vlh", src);
    p.set(
        "m.vl",
        "include \"native.vlh\"\nfn main():\n    unsafe:\n        translate(Point(1))\n",
    );
    let cmd = ["check", "m.vl", "--pch-stats"];
    assert!(p.ok(&cmd).1.contains("PCH miss"));
    assert!(p.ok(&cmd).1.contains("PCH hit"));
    let cache = p.0.join("native.vlh.pch");
    let mut bytes = fs::read(&cache).unwrap();
    assert!(bytes.starts_with(b"VELO-PCH\0v9\0"));
    bytes[b"VELO-PCH\0v".len()] = b'6';
    fs::write(&cache, &bytes).unwrap();
    assert!(p.ok(&cmd).1.contains("PCH miss"));
    assert!(p.ok(&cmd).1.contains("PCH hit"));
    p.set(
        "m.vl",
        "include \"native.vlh\"\nfn main():\n    translate(Point(1))\n",
    );
    let diag = p.fail(&cmd);
    assert!(
        diag.contains("PCH hit") && diag.contains("unsafe block"),
        "{diag}"
    );
}

#[test]
fn header_preserves_implicit_imports_across_cache_hits_and_rejects_v7() {
    let p = Fixture::new();
    p.set(
        "util.vlh",
        "@inline\nfn total() -> Int:\n    return sum(range(4))\n",
    );
    p.set("main.vl", "include \"util.vlh\"\nprintln(total())\n");
    let run = ["run", "main.vl", "--pch-stats"];
    for expected in ["PCH miss", "PCH hit"] {
        let (output, log) = p.ok(&run);
        assert_eq!(output, "6\n");
        assert!(log.contains(expected), "{log}");
    }
    let cache = p.0.join("util.vlh.pch");
    let mut bytes = fs::read(&cache).unwrap();
    bytes[b"VELO-PCH\0v".len()] = b'7';
    fs::write(cache, bytes).unwrap();
    assert!(p.ok(&run).1.contains("PCH miss"));
}

#[test]
fn demo_cold_warm_reconfigured_and_linked() {
    let p = Fixture::new();
    for f in [
        "src/main.vl",
        "src/geometry.vl",
        "include/geometry.vlh",
        "velo.toml",
    ] {
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/header_demo")
            .join(f);
        p.set(f, &fs::read_to_string(src).unwrap());
    }
    let (out, cold) = p.ok(&["run", ".", "--pch-stats"]);
    assert_eq!(out, "25\n7\n28\nscalar\n");
    assert_eq!(cold.matches("PCH miss").count(), 1, "{cold}");
    assert!(!cold.contains("PCH hit"));
    let cache = p.0.join("include/geometry.vlh.pch");
    let bytes = fs::read(&cache).unwrap();
    assert!(bytes.starts_with(b"VELO-PCH"));
    let (warm, hits) = p.ok(&["run", "src/main.vl", "-Dsimd", "--pch-stats"]);
    assert_eq!(warm, "25\n7\n28\nsimd\n");
    assert_eq!(hits.matches("PCH hit").count(), 1);
    assert_eq!(fs::read(&cache).unwrap(), bytes);
    let (_, log) = p.ok(&[
        "build",
        "-O3",
        "-D",
        "simd",
        "--pch-stats",
        "--emit-asm",
        "-o",
        "output",
    ]);
    assert!(log.contains("PCH hit"));
    let exe = p.0.join(format!("output{}", std::env::consts::EXE_SUFFIX));
    let native = Command::new(exe).output().unwrap();
    assert!(native.status.success());
    assert_eq!(native.stdout, warm.as_bytes());
    assert!(p.0.join("output.s").is_file());
    assert!(p.ok(&["test", ".", "-D", "simd"]).0.contains("1 passed"));
    p.ok(&["check", "include/geometry.vlh"]);
}

#[test]
fn hash_and_mtime_and_corruption_are_independently_checked() {
    let p = Fixture::new();
    p.set("m.vl", "include \"c.vlh\"\nfn main():\n    print(C)\n");
    let path = p.set("c.vlh", "const C: Int = 1\n");
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    let run = ["run", "m.vl", "--pch-stats"];
    assert!(p.ok(&run).1.contains("PCH miss"));
    assert!(p.ok(&run).1.contains("PCH hit"));
    p.set("c.vlh", "const C: Int = 2\n");
    let set_time = |t: SystemTime| {
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(t)
            .unwrap()
    };
    set_time(stamp);
    let (out, log) = p.ok(&run);
    assert!(log.contains("PCH miss"));
    assert_eq!(out, "2\n");
    set_time(stamp - Duration::from_secs(5));
    assert!(p.ok(&run).1.contains("PCH miss"));
    let cache = p.0.join("c.vlh.pch");
    let mut bytes = fs::read(&cache).unwrap();
    *bytes.last_mut().unwrap() ^= 3;
    fs::write(&cache, bytes).unwrap();
    assert!(p.ok(&run).1.contains("PCH miss"));
    assert!(p.ok(&run).1.contains("PCH hit"));
    fs::remove_file(&cache).unwrap();
    assert_eq!(p.ok(&["run", "m.vl", "--no-pch"]).0, "2\n");
    assert!(!cache.exists());
}

#[test]
fn search_order_and_conditionals_use_the_actual_target_and_opt_level() {
    let p = Fixture::new();
    p.set(
        "velo.toml",
        "[package]\nname='path_test'\nversion='1'\n[build]\ninclude_dirs=['headers']\n",
    );
    p.set("headers/c.vlh", "const C: Int = 1\n");
    p.set("src/c.vlh", "const C: Int = 2\n");
    p.set("third party/c.vlh", "const C: Int = 3\n");
    p.set(
        "src/main.vl",
        "include <c.vlh>\ninclude \"config.vlh\"\nfn main():\n    print(C + N)\n",
    );
    p.set("src/config.vlh",&format!("@cfg(os = {:?})\n@cfg(arch = {:?})\n@cfg(opt = \"O3\")\n@cfg(feature = \"demo\")\nconst N: Int = 40\n@cfg(not(opt = \"O3\"))\nconst N: Int = 0\n@cfg(feature = \"missing\")\ninclude <missing.vlh>\n",std::env::consts::OS,std::env::consts::ARCH));
    assert_eq!(p.ok(&["run"]).0, "1\n");
    assert_eq!(
        p.ok(&["run", "-I", "third party", "-O3", "-Ddemo"]).0,
        "43\n"
    );
    p.set(
        "src/main.vl",
        "include \"c.vlh\"\nfn main():\n    print(C)\n",
    );
    assert_eq!(p.ok(&["run", "-I", "third party"]).0, "2\n");
}

#[test]
fn diamond_graph_reuses_nodes_and_transitive_changes_are_visible() {
    let p = Fixture::new();
    p.set(
        "main.vl",
        "include \"a.vlh\"\ninclude \"b.vlh\"\nfn main():\n    print(X)\n",
    );
    p.set("a.vlh", "include \"dir/leaf.vlh\"\n");
    p.set("b.vlh", "include \"dir/../dir/leaf.vlh\"\n");
    p.set("dir/leaf.vlh", "const X: Int = 4\n");
    let run = ["run", "main.vl", "--pch-stats"];
    assert_eq!(p.ok(&run).1.matches("PCH miss").count(), 3);
    p.set("dir/leaf.vlh", "const X: Int = 99\n");
    let (out, log) = p.ok(&run);
    assert_eq!(out, "99\n");
    assert_eq!(log.matches("PCH hit").count(), 2);
    assert_eq!(log.matches("PCH miss").count(), 1);
}

#[test]
fn cycles_report_the_edge_and_chain_even_from_warm_cache() {
    let p = Fixture::new();
    p.set("main.vl", "include \"a.vlh\"\n");
    p.set("a.vlh", "include \"b.vlh\"\n");
    p.set("b.vlh", "# 返回上游\ninclude \"a.vlh\"\n");
    for _ in 0..2 {
        let d = p.fail(&["check", "main.vl"]);
        assert!(
            d.contains("b.vlh:2:")
                && d.contains("Include cycle")
                && d.matches("a.vlh").count() >= 2
                && d.matches(" -> ").count() >= 2,
            "{d}"
        );
    }
}
#[test]
fn signatures_are_checked_on_warm_cache_before_codegen() {
    let p = Fixture::new();
    p.set("main.vl", "include \"api.vlh\"\nfn main():\n    return\n");
    p.set("api.vlh", "fn work(x: Int) -> Int\n");
    let err = p.fail(&["check", "main.vl"]);
    assert!(
        err.contains("Missing implementation") && err.contains("api.vlh:1:"),
        "{err}"
    );
    p.set("api.vl", "fn work(x: String) -> Int:\n    return 4\n");
    let err = p.fail(&["build", "main.vl", "--pch-stats", "-o", "bad"]);
    assert!(
        err.contains("PCH hit") && err.contains("api.vl:1:") && err.contains("signature mismatch"),
        "{err}"
    );
    assert!(
        !p.0.join(format!("bad{}", std::env::consts::EXE_SUFFIX))
            .exists()
    );
}

#[test]
fn shifted_header_and_macro_diagnostics_map_to_original_lines() {
    let p = Fixture::new();
    p.set("a.vlh", "# 中文\nconst C: Int = true\n");
    let args = ["check", "m.vl", "--pch-stats"];
    for prefix in ["", "# 不同长度\n# 二\n"] {
        p.set("m.vl", &format!("{prefix}include \"a.vlh\"\n"));
        let d = p.fail(&args);
        assert!(
            d.contains("a.vlh:2:") && d.contains("const C: Int = true"),
            "{d}"
        );
    }
    p.set("a.vlh", "macro plus(x) = x + 1\n");
    p.set(
        "m.vl",
        "include \"a.vlh\"\nfn main():\n    print(plus!(true))\n",
    );
    let d = p.fail(&args);
    assert!(
        d.contains("m.vl:3:") && d.contains("print(plus!(true))"),
        "{d}"
    );
}

#[test]
fn included_modules_share_cache_but_not_symbol_scopes() {
    let p = Fixture::new();
    p.set(
        "m.vl",
        "mod math\ninclude \"c.vlh\"\nfn main():\n    print(math.value() + C)\n",
    );
    p.set(
        "math.vl",
        "include \"c.vlh\"\npub fn value() -> Int:\n    return C\n",
    );
    p.set("c.vlh", "const C: Int = 21\n");
    let (out, d) = p.ok(&["run", "m.vl", "--pch-stats"]);
    assert_eq!(out, "42\n");
    assert!(d.contains("PCH hit") && d.contains("PCH miss"), "{d}");
}

#[test]
fn test_workers_inherit_include_dirs_and_feature_flags() {
    let p = Fixture::new();
    p.set("velo.toml", "[package]\nname='flags'\nversion='1'\n");
    p.set("src/main.vl", "include <lib.vlh>\nfn main():\n    return\n");
    p.set(
        "other/lib.vlh",
        "@cfg(feature = \"verify\")\n@test\nfn verify_header():\n    print(1)\n",
    );
    assert!(
        p.ok(&["test", "-Iother", "-Dverify"])
            .0
            .contains("1 passed")
    );
}
