//! Build the real Velo frontend with Stage 0, then feed independent sources to
//! that native executable. Neither the test nor the child needs an installed CLI.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Frontend(PathBuf);

impl Frontend {
    fn build() -> Self {
        let parent = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(parent).unwrap();
        let dir = parent
            .canonicalize()
            .unwrap()
            .join(format!("stage25 {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let frontend = Self(dir);
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compiler/velo_self");
        // Keep caches and object files local even when tests run concurrently.
        fs::copy(source.join("velo.toml"), frontend.0.join("velo.toml")).unwrap();
        for subdir in ["include", "src", "include/backend", "src/backend"] {
            let dest = frontend.0.join(subdir);
            fs::create_dir(&dest).unwrap();
            for item in fs::read_dir(source.join(subdir)).unwrap() {
                let file = item.unwrap();
                if matches!(
                    file.path().extension().and_then(|s| s.to_str()),
                    Some("vlh" | "vl")
                ) {
                    fs::copy(file.path(), dest.join(file.file_name())).unwrap();
                }
            }
        }
        let out = Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&frontend.0)
            .args(["build", ".", "--emit-ir", "--no-pch", "-O1", "-o"])
            .arg(frontend.exe())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        frontend
    }

    fn exe(&self) -> PathBuf {
        self.0
            .join(format!("velo-self{}", std::env::consts::EXE_SUFFIX))
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }

    fn run(&self, args: &[&str], expected: i32) -> String {
        let out: Output = Command::new(self.exe())
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
    }
}

impl Drop for Frontend {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check_parser_ownership(frontend: &Frontend) {
    for phase in ["before", "after"] {
        let source = fs::read_to_string(frontend.0.join(format!("velo-self.{phase}.ir"))).unwrap();
        let bodies: BTreeMap<_, _> = source
            .split("\nfn ")
            .skip(1)
            .map(|f| f.split_once(" {").unwrap())
            .filter(|(name, _)| {
                name.starts_with("p_")
                    || matches!(
                        *name,
                        "boot_parse" | "parse" | "parse_unit" | "parse_source"
                    )
            })
            .collect();
        for name in [
            "boot_parse",
            "parse",
            "parse_unit",
            "parse_source",
            "p_expr",
            "p_node",
            "p_link",
        ] {
            assert!(bodies.contains_key(name), "missing {name} in {phase}.ir");
        }
        for (name, body) in &bodies {
            for op in [
                "velo_arc_retain",
                "velo_arc_release",
                " = retain ",
                " release ",
            ] {
                assert!(!body.contains(op), "{phase}.ir: {name} contains {op}");
            }
        }
        let parser = bodies["boot_parse"];
        for op in [
            "velo_region_enter(",
            "velo_region_words_new(",
            "velo_region_exit(",
        ] {
            assert!(parser.contains(op), "{phase}.ir: boot_parse missing {op}");
        }
    }
}

fn check_diagnostics(frontend: &Frontend) {
    frontend.write(
        "invalid.vl",
        "fn broken():\n    let sample = \"你好\" +\n    let later =\n    return 3\n",
    );
    let report = frontend.run(&["--no-color", "invalid.vl"], 1);
    for part in [
        "invalid.vl:2:24",
        "invalid.vl:3:16",
        "Unexpected token",
        "let sample = \"你好\" +",
        "~",
        "建议 / help",
    ] {
        assert!(report.contains(part), "{report}");
    }
    assert!(!report.contains('\x1b'));
    let colored = frontend.run(&["invalid.vl"], 1);
    assert!(colored.contains("\x1b[1;31m") && colored.contains("\x1b[0m"));
    frontend.write("cycle.vl", "include \"a.vlh\"\nfn main():\n    return\n");
    frontend.write("a.vlh", "include \"b.vlh\"\n");
    frontend.write("b.vlh", "include \"a.vlh\"\n");
    let cycle = frontend.run(&["--no-color", "cycle.vl"], 1);
    assert!(
        cycle.contains("include cycle") && cycle.contains("a.vlh -> b.vlh -> a.vlh"),
        "{cycle}"
    );
}

// Records are grouped by F <token position> <name> <noarc> ... Z.
fn graph<'a>(text: &'a str, name: &str) -> &'a str {
    text.split("\nZ\n")
        .find(|part| part.lines().next().and_then(|line| line.split('\t').nth(2)) == Some(name))
        .unwrap_or_else(|| panic!("missing function {name} in {text}"))
}

fn check_semantics(frontend: &Frontend) {
    frontend.write(
        "typed.vl",
        r#"const K: Int = 6 * 7
fn identity[T](x: T) -> T:
    return x

fn main():
    let arr = Vec.new()
    arr.push(identity(K))
"#,
    );
    let out = frontend.run(&["--types", "typed.vl"], 0);
    for item in ["\tVec[Int]\t", "G\tidentity[Int]\n", "\tInt\t0\t1\t42\t42"] {
        assert!(out.contains(item), "{out}");
    }
    frontend.write(
        "bad-types.vl",
        "fn main():\n    let x = 1\n    x = 2\n    let y: Int = false\n    print(unknown)\n",
    );
    let bad = frontend.run(&["--no-color", "bad-types.vl"], 1);
    for (location, reason) in [
        ("3:5", "cannot assign to immutable 'x'"),
        ("4:18", "expected Int, found Bool"),
        ("5:11", "undefined name 'unknown'"),
    ] {
        assert!(
            bad.lines().any(
                |line| line.starts_with(&format!("bad-types.vl:{location} "))
                    && line.contains(reason)
            ),
            "{bad}"
        );
    }
}

fn check_optimizer(frontend: &Frontend) {
    frontend.write(
        "fold.vl",
        r#"fn twice(x: Int) -> Int:
    return x * 2

fn answer() -> Int:
    if 1 < 2:
        return twice(21)
    else:
        return 999

fn main():
    print(answer())
"#,
    );
    let raw = frontend.run(&["--raw-ir", "fold.vl"], 0);
    let before = graph(&raw, "answer");
    assert!(
        before.contains("\tcall\ttwice\t") && before.contains("\tbranch\t"),
        "{raw}"
    );
    let optimized = frontend.run(&["--ir", "fold.vl"], 0);
    let after = graph(&optimized, "answer");
    assert!(
        !after.contains("\tcall\t") && !after.contains("\tbranch\t") && !after.contains("\t999\t"),
        "{optimized}"
    );
    let id = after
        .lines()
        .find(|l| l.contains("\tconst\t\t42\t"))
        .and_then(|line| line.split('\t').nth(1))
        .unwrap_or_else(|| panic!("expected folded answer in {optimized}"));
    assert!(after.contains(&format!("\treturn\t{id}\t")), "{optimized}");
}

fn check_region(frontend: &Frontend) {
    frontend.write(
        "region.vl",
        r#"fn share() -> Int:
    let values = [42]
    let alias = values
    return alias[0]

@noarc
fn first(x: Int) -> Int:
    region slots:
        let values = slots.alloc(Vec.new[Int]())
        values.push(x)
        return values[0]
"#,
    );
    for mode in ["--raw-ir", "--ir"] {
        let out = frontend.run(&[mode, "region.vl"], 0);
        let local = graph(&out, "first");
        assert!(
            local.starts_with("F\t") && local.contains("\tfirst\ttrue\n"),
            "{out}"
        );
        assert!(
            local.contains("\tregion.enter\t") && local.contains("\tregion.leave\t"),
            "{out}"
        );
        for op in [
            "\tretain\t",
            "\trelease\t",
            "velo_arc_retain",
            "velo_arc_release",
        ] {
            assert!(!local.contains(op), "{out}");
        }
        let shared = graph(&out, "share");
        assert!(
            shared.contains("\tretain\t") && shared.contains("\trelease\t"),
            "{out}"
        );
    }
}

#[test]
fn native_self_hosted_frontend() {
    let frontend = Frontend::build();
    check_parser_ownership(&frontend);
    check_diagnostics(&frontend);
    check_semantics(&frontend);
    check_optimizer(&frontend);
    check_region(&frontend);
}
