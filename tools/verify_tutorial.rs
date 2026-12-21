//! Run from the repository root. Compile with rustc --edition 2024.
//! This executes programs from the book, so review changes before running it.
use std::{
    collections::HashSet,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug)]
struct Example {
    id: String,
    line: usize,
    files: Vec<(String, String)>,
    input: String,
    expected: String,
}

fn take_block(lines: &[&str], i: &mut usize) -> String {
    let start = *i;
    *i += 1;
    let from = *i;
    while *i < lines.len() && lines[*i].trim() != "```" {
        *i += 1
    }
    assert!(*i < lines.len(), "L{} 缺少结束围栏", start + 1);
    let text = lines[from..*i].join("\n");
    *i += 1;
    assert!(!text.trim().is_empty(), "L{} 空代码块", start + 1);
    text + "\n"
}
fn title<'a>(lines: &[&'a str], i: usize) -> &'a str {
    lines[..i]
        .iter()
        .rev()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .unwrap_or("")
}

fn parse(book: &str) -> Vec<Example> {
    let lines: Vec<_> = book.lines().collect();
    let mut seen = HashSet::new();
    let mut examples = Vec::new();
    let mut stage = 0;
    let mut exercises = [0usize; 8];
    let mut current = None::<Example>;
    let mut i = 0;
    while i < lines.len() {
        let row = lines[i].trim();
        let line = i + 1;
        if row.starts_with("## 第 ") {
            stage += 1;
            assert!(
                stage <= 8 && row.starts_with(&format!("## 第 {stage} 步")),
                "L{line} 步骤序号错误"
            );
        }
        if row.starts_with("### 练习 ") {
            assert!((1..=8).contains(&stage));
            exercises[stage - 1] += 1;
        }
        if let Some(id) = row
            .strip_prefix("<!-- verify: ")
            .and_then(|s| s.strip_suffix(" -->"))
        {
            assert!(current.is_none(), "L{line} 前例缺少输出");
            assert!(
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    && seen.insert(id),
                "L{line} 重复或不合法的示例标识"
            );
            current = Some(Example {
                id: id.into(),
                line,
                files: vec![],
                input: String::new(),
                expected: String::new(),
            });
        }
        let Some(lang) = row.strip_prefix("```") else {
            i += 1;
            continue;
        };
        let caption = title(&lines, i);
        let body = take_block(&lines, &mut i);
        if lang == "powershell" {
            continue;
        }
        let e = current
            .as_mut()
            .unwrap_or_else(|| panic!("L{line} 缺少 verify 行"));
        let has_entry = e.files.iter().any(|(p, _)| p == "main.vl");
        match lang {
            "vlh" | "vl" => {
                let name = caption
                    .strip_prefix("**文件 `")
                    .and_then(|s| s.strip_suffix("`**"))
                    .expect("文件块缺少文件名");
                assert!(
                    !has_entry
                        && name != "main.vl"
                        && !e.files.iter().any(|(p, _)| p == name)
                        && name.ends_with(&format!(".{lang}"))
                        && name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.')),
                    "L{line} 非法文件名"
                );
                e.files.push((name.into(), body));
            }
            "velo" => {
                assert!(!has_entry, "L{line} 两段入口不可合并");
                e.line = line;
                e.files.push(("main.vl".into(), body));
            }
            "text" if caption == "**输入**" && has_entry && e.input.is_empty() => e.input = body,
            "text" if caption == "**输出**" && has_entry => {
                e.expected = body;
                examples.push(current.take().unwrap());
            }
            _ => panic!("L{line} 未识别的围栏 {lang:?} 或输入输出标签 {caption:?}"),
        }
    }
    assert!(current.is_none(), "末例缺少输出");
    assert_eq!(stage, 8);
    assert_eq!(exercises, [2; 8], "每步需要两题");
    assert_eq!(
        examples.len(),
        lines.iter().filter(|s| s.trim() == "```velo").count()
    );
    for stage in 1..=8 {
        for t in 1..=2 {
            assert!(
                seen.contains(format!("s{stage}-q{t}").as_str()),
                "第 {stage} 步第 {t} 题缺少可执行答案"
            );
        }
    }
    examples
}

fn execute(
    program: &Path,
    dir: &Path,
    args: &[&str],
    stdin: &str,
    expected: Option<&str>,
) -> String {
    let mut p = Command::new(program)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("启动 {} 失败，{e}", program.display()));
    p.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let output = p.wait_with_output().unwrap();
    let out = String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n");
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{args:?} 退出 {}，{out}\n{err}",
        output.status
    );
    if let Some(want) = expected {
        assert_eq!(out, want, "{args:?} 标准输出不符，{err}");
    }
    out
}

fn artifacts(velo: &Path, dir: &Path, e: &Example) {
    let run = |args: &[&str]| execute(velo, dir, args, "", None);
    let exe = |file: &str| execute(&dir.join(file), dir, &[], &e.input, Some(&e.expected));
    match e.id.as_str() {
        "s4-header" => {
            run(&["check", "main.vl"]);
            execute(
                velo,
                dir,
                &["run", "main.vl", "--pch-stats"],
                &e.input,
                Some(&e.expected),
            );
            assert!(dir.join("cost.vlh.pch").is_file());
        }
        "s6-tree" => {
            // The second sample in Studio exercises a single node, a negative value and an empty range.
            execute(
                velo,
                dir,
                &["run", "main.vl"],
                "1 4\n-3\n2 0 1\n1 0 1 5\n2 0 1\n2 0 0\n",
                Some("-3\n2\n0\n"),
            );
        }
        "s7-arena" => {
            run(&["build", "main.vl", "-O3", "--emit-ir", "-o", "arena.exe"]);
            exe("arena.exe");
            let ir = fs::read_to_string(dir.join("arena.after.ir")).unwrap();
            assert!(ir.contains("velo_region_enter") && ir.contains("velo_region_exit"));
            for op in [
                "velo_arc_retain",
                "velo_arc_release",
                " = retain ",
                " = release ",
            ] {
                assert!(!ir.contains(op), "@noarc 产生 {op}");
            }
        }
        "s7-kernel" => {
            run(&["build", "main.vl", "--emit-wgsl", "-o", "gpu.exe"]);
            let wgsl = fs::read_to_string(dir.join("gpu.wgsl")).unwrap();
            assert!(wgsl.contains("@compute") && wgsl.contains("global_invocation_id"));
            exe("gpu.exe");
        }
        "s7-profile" => {
            execute(
                velo,
                dir,
                &[
                    "profile",
                    "main.vl",
                    "--mode",
                    "instrument",
                    "-o",
                    "flame.html",
                ],
                &e.input,
                Some(&e.expected),
            );
            let graph = fs::read_to_string(dir.join("flame.html")).unwrap();
            assert!(graph.contains("<svg") && graph.contains("data-name=\"energy\""));
            run(&["build", "main.vl", "--fast", "--emit-asm", "-o", "hot.exe"]);
            exe("hot.exe");
            assert!(dir.join("hot.s").is_file());
        }
        "s8-project" | "s8-q1" | "s8-q2" => {
            run(&["check", "main.vl"]);
            run(&["build", "main.vl", "-O2", "-o", "score.exe"]);
            exe("score.exe");
            if e.id == "s8-project" {
                for input in ["0\n", "3 7 -10 3\n"] {
                    execute(&dir.join("score.exe"), dir, &[], input, Some("0\n"));
                }
            }
            run(&[
                "build",
                "main.vl",
                "--target",
                "wasm32-browser",
                "--emit-web-glue",
                "-o",
                "score.wasm",
            ]);
            assert!(
                fs::read(dir.join("score.wasm"))
                    .unwrap()
                    .starts_with(b"\0asm\x01\0\0\0")
            );
            for path in ["score.html", "score.js"] {
                assert!(dir.join(path).is_file(), "缺少 {path}");
            }
            run(&["doc", "main.vl", "--no-std", "-o", "api"]);
            for path in ["api/index.html", "api/search_index.json"] {
                assert!(dir.join(path).is_file(), "缺少 {path}");
            }
            let index = fs::read_to_string(dir.join("api/search_index.json")).unwrap();
            let doc = e
                .files
                .last()
                .unwrap()
                .1
                .lines()
                .find_map(|s| s.strip_prefix("### "))
                .expect("毕业项目缺少 API 文档");
            assert!(index.contains(doc), "公开函数文档没有出现在搜索索引中");
        }
        _ => {}
    }
}
fn main() {
    let mut compiler =
        PathBuf::from("target/release").join(format!("velo{}", env::consts::EXE_SUFFIX));
    let mut book = PathBuf::from("docs/LEARN_VELO_V4.md");
    let mut extended = false;
    let mut args = env::args_os().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--velo" {
            compiler = PathBuf::from(args.next().expect("--velo 需要编译器路径"))
        } else if flag == "--book" {
            book = PathBuf::from(args.next().expect("--book 需要文档路径"))
        } else if flag == "--artifacts" {
            extended = true
        } else {
            panic!("用法 verify_tutorial [--velo PATH] [--book PATH] [--artifacts]")
        }
    }
    if !compiler.is_absolute() {
        compiler = env::current_dir().unwrap().join(compiler)
    }
    assert!(compiler.is_file(), "找不到编译器 {}", compiler.display());
    let cases = parse(&fs::read_to_string(&book).unwrap());
    let out = env::current_dir()
        .unwrap()
        .join("target/tutorial")
        .join(format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis()
        ));
    fs::create_dir_all(&out).unwrap();
    println!(
        "{} · {} · {}",
        book.display(),
        compiler.display(),
        out.display()
    );
    for e in &cases {
        let path = out.join(&e.id);
        fs::create_dir(&path).unwrap();
        for (file, text) in &e.files {
            fs::write(path.join(file), text).unwrap();
        }
        fs::write(path.join("input.txt"), &e.input).unwrap();
        fs::write(path.join("expected.txt"), &e.expected).unwrap();
        println!("L{}  {}  velo run main.vl", e.line, e.id);
        let actual = execute(
            &compiler,
            &path,
            &["run", "main.vl"],
            &e.input,
            Some(&e.expected),
        );
        fs::write(path.join("actual.txt"), actual).unwrap();
        if extended {
            artifacts(&compiler, &path, e)
        }
    }
    println!(
        "PASS {0}/{0} 个入口，8 步，16 份练习答案，附加产物检查 {extended}",
        cases.len()
    );
}
