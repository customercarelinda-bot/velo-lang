//! Independent Stage 0 oracle. The executable receives only the input path.
use host::decode_source;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};
use velo_cli::{formatter, manifest};
use velo_lexer::{Token, TokenKind as K};
#[path = "differential/ast.rs"]
mod ast;
#[path = "differential/equivalence.rs"]
mod equivalence;
#[path = "differential/host.rs"]
mod host;
#[allow(dead_code)]
#[path = "../src/package.rs"]
mod package;
#[path = "../src/pch.rs"]
mod pch;
#[allow(dead_code)]
#[path = "../src/project.rs"]
mod project;

fn kind(t: &Token, source: &str) -> usize {
    let word = &source[t.span.start..t.span.end];
    match t.kind {
        K::Keyword(k) => 100 + velo_lexer::KEYWORDS.iter().position(|s| *s == k).unwrap(),
        K::Ident => velo_lexer::CONTEXTUAL_KEYWORDS
            .iter()
            .copied()
            .chain(["noarc", "module", "extern"])
            .position(|s| s == word)
            .map_or(0, |i| 200 + i),
        K::Integer => 2,
        K::Float => 3,
        K::Char => 4,
        K::String => 5,
        K::RawString => 6,
        K::MultilineString => 7,
        K::FStart => 8,
        K::FText => 9,
        K::InterpStart => 10,
        K::InterpEnd => 11,
        K::FEnd => 12,
        K::DocComment => 13,
        K::Newline => 14,
        K::Indent => 15,
        K::Dedent => 16,
        K::Eof => 17,
        K::LParen => 18,
        K::RParen => 19,
        K::LBracket => 20,
        K::RBracket => 21,
        K::LBrace => 22,
        K::RBrace => 23,
        K::Dot => 24,
        K::DotDot => 25,
        K::DotDotEq => 26,
        K::At => 27,
        K::IncludePath => 28,
        K::Bang => 29,
        K::Comma => 30,
        K::Colon => 31,
        K::Arrow => 32,
        K::FatArrow => 33,
        K::Pipe => 34,
        K::Question => 35,
        K::Plus => 36,
        K::Minus => 37,
        K::Star => 38,
        K::Slash => 39,
        K::Percent => 40,
        K::Eq => 41,
        K::EqEq => 42,
        K::Ne => 43,
        K::Lt => 44,
        K::Le => 45,
        K::Gt => 46,
        K::Ge => 47,
        K::Invalid => 48,
        K::Coalesce => 49,
    }
}
#[derive(Default, Debug, Clone, Copy)]
struct Counts {
    files: usize,
    tokens: usize,
    nodes: usize,
    types: usize,
    missing: usize,
    mismatch: usize,
    host_errors: usize,
    ir: usize,
    unsupported: usize,
    errors: usize,
}
// A module may be elided at the use site. Two different explicit
// qualifiers must never be collapsed to the same terminal identifier.
fn same_type(left: &str, right: &str) -> bool {
    let a = left.replace(' ', "");
    let b = right.replace(' ', "");
    let mut right = b.split_inclusive(['[', ']', '(', ')', ',', '>']);
    for x in a.split_inclusive(['[', ']', '(', ')', ',', '>']) {
        let Some(y) = right.next() else {
            return false;
        };
        if x != y
            && (x.contains('.') && y.contains('.') || x.rsplit('.').next() != y.rsplit('.').next())
        {
            return false;
        }
    }
    right.next().is_none()
}
#[test]
fn function_qualifiers_and_dimension_comparisons() {
    assert!(same_type(
        "fn(std.net.HttpRequest) -> std.net.HttpResponse",
        "fn(HttpRequest) -> HttpResponse"
    ));
    assert!(!same_type("fn(a.X) -> b.X", "fn(a.X) -> c.X"));
    assert!(!same_type("Matrix[Int, 3, 2]", "Matrix[Int, 2, 3]"));
    assert!(!same_type("fn(Int) -> String", "fn(Int) -> Int"));
}

fn unescape(s: &str) -> String {
    s.replace("%09", "\t")
        .replace("%0A", "\n")
        .replace("%0D", "\r")
        .replace("%25", "%")
}
struct Snapshot {
    tree: Vec<i64>,
    constants: BTreeMap<usize, String>,
    types: BTreeMap<usize, String>,
}
fn parse(dump: &str, tokens: &[Token], source: &str) -> Result<Snapshot, String> {
    let mut tree = vec![0; 8];
    let mut types = BTreeMap::new();
    let mut constants = BTreeMap::new();
    let mut i = 0;
    for line in dump.lines() {
        let parts: Vec<_> = line.split('\t').collect();
        let number = |idx: usize| {
            parts
                .get(idx)
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or_else(|| format!("bad record {line}"))
        };
        match parts[0] {
            "T" => {
                let t = tokens
                    .get(i)
                    .ok_or_else(|| format!("unexpected token {i} {line}"))?;
                if parts.len() != 5
                    || (
                        kind(t, source),
                        t.span.start,
                        t.span.end,
                        t.value.as_deref().unwrap_or(""),
                    ) != (number(1)?, number(2)?, number(3)?, &unescape(parts[4]))
                {
                    return Err(format!("token {i}: {t:?} vs {line}"));
                }
                i += 1;
            }
            "A" => tree[7] = number(1)? as i64,
            "N" if parts.len() == 10 && number(1)? == tree.len() => {
                for j in 2..10 {
                    tree.push(number(j)? as i64);
                }
            }
            "Y" if parts.len() >= 6 => {
                types.insert(number(1)?, unescape(parts[2]));
                if number(4)? == 1 {
                    constants.insert(number(1)?, parts[5].into());
                }
            }
            "D" => return Err(format!("diagnostic {line}")),
            "F" | "I" | "B" | "Z" | "G" => {}
            _ => return Err(format!("unknown record {line}")),
        }
    }
    if i != tokens.len() || tree[7] == 0 {
        return Err(format!("incomplete dump ({i}/{} tokens)", tokens.len()));
    }
    Ok(Snapshot {
        tree,
        types,
        constants,
    })
}

fn compare_types(
    path: &Path,
    source: &str,
    tokens: &[Token],
    s: &Snapshot,
    checked: &velo_db::Checked,
    c: &mut Counts,
) {
    let mut defs = BTreeMap::new();
    let mut returns = BTreeMap::new();
    let specialized: std::collections::BTreeSet<_> = s
        .tree
        .chunks_exact(8)
        .filter(|r| r[0] == 69)
        .map(|r| r[7])
        .collect();
    let mut consts = BTreeMap::new();
    let mut expr = BTreeMap::new();
    for (i, n) in s.tree.chunks_exact(8).enumerate().skip(1) {
        if n[3] as usize >= tokens.len() - 1 {
            continue;
        }
        let ty = s.types.get(&(i * 8)).map_or("", String::as_str);
        let at = tokens[n[3] as usize].span.start;
        if n[0] == 3 {
            returns.insert(at, ty);
        }
        if matches!(n[0], 5 | 20 | 50) {
            defs.entry(at).or_insert(ty);
        }
        if let Some(v) = s
            .constants
            .get(&(i * 8))
            .filter(|_| n[0] == 20 && n[6] == 102)
        {
            consts.insert(&source[at..tokens[n[3] as usize].span.end], v.clone());
        }
        if (n[0] >= 50 || n[0] == 41 || n[0] == 6 && specialized.contains(&((i * 8) as i64)))
            && n[2] > n[1]
        {
            let span = (
                tokens[n[1] as usize].span.start,
                tokens[n[2] as usize - 1].span.end,
            );
            expr.insert(span, ty);
            if n[0] == 41 {
                let mut end = n[2] as usize;
                while end > n[1] as usize && matches!(tokens[end - 1].kind, K::Newline | K::Dedent)
                {
                    end -= 1;
                }
                expr.insert((span.0, tokens[end - 1].span.end), ty);
            }
        }
    }
    for f in checked.instances.values() {
        if f.span.end > source.len() || f.external.is_some() {
            continue;
        }
        // Compare at the same instantiation. Substitute only whole formal
        // names, and resolve named constants from the Velo evaluator itself.
        let mut check =
            |a: usize, b: usize, expected: &velo_sema::Ty, actual: Option<&&str>, what: &str| {
                let raw = actual.copied().unwrap_or("");
                let mut actual = String::new();
                for part in raw.split_inclusive(['[', ']', '(', ')', ',', ' ']) {
                    let key = part.trim_end_matches(['[', ']', '(', ')', ',', ' ']);
                    if let Some(arg) = f
                        .substitutions
                        .get(key)
                        .or_else(|| f.substitutions.get(&format!("#{key}")))
                    {
                        actual.push_str(&arg.to_string());
                    } else if let Some(value) = consts.get(key) {
                        actual.push_str(value);
                    } else if key == "Range" && raw == "Range" {
                        actual.push_str("Iterator[Int]");
                    } else {
                        actual.push_str(key)
                    }
                    actual.push_str(&part[key.len()..]);
                }
                if actual.is_empty() || actual.contains('?') {
                    c.missing += 1;
                    eprintln!(
                        "MISSING {} {what} {a} {:?} {expected} vs {actual}",
                        path.display(),
                        &source[a..b]
                    );
                } else if !same_type(&expected.to_string(), &actual) {
                    c.mismatch += 1;
                    eprintln!(
                        "TYPE {} {what} {a} {:?} {expected} vs {actual}",
                        path.display(),
                        &source[a..b]
                    );
                } else {
                    c.types += 1;
                }
            };
        let result = returns.range(f.span.clone()).next().map(|(_, ty)| ty);
        check(f.span.start, f.span.end, &f.result, result, "result");
        for local in &f.locals {
            let a = local.name.span.start;
            let b = local.name.span.end;
            if b <= source.len() && a < b {
                check(a, b, &local.ty, defs.get(&a), "local");
            }
        }
        for (&(a, b), ty) in &f.expressions {
            if b <= source.len() && a < b {
                check(a, b, ty, expr.get(&(a, b)), "expr");
            }
        }
    }
}

fn run(exe: &Path, path: &Path, c: &mut Counts) -> Result<(), String> {
    let source = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let lexer = velo_lexer::lex(&source);
    let result = Command::new(exe)
        .args(["--dump", "--no-color"])
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    let dump = String::from_utf8(result.stdout).map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(format!(
            "{} {} {:?}",
            result.status,
            String::from_utf8_lossy(&result.stderr),
            dump.lines()
                .filter(|l| l.starts_with("D\t") || !l.contains('\t'))
                .take(5)
                .collect::<Vec<_>>()
        ));
    }
    let s = parse(&dump, &lexer.tokens, &source)?;
    c.tokens += lexer.tokens.len();
    let parsed = velo_parser::parse_recovering(&source);
    if !parsed.diagnostics.is_empty() {
        return Err(format!("Stage 0 syntax: {:?}", parsed.diagnostics));
    }
    c.nodes += ast::compare(&parsed.module, &lexer.tokens, &s.tree, &source)?;
    let (checked, program) = match host::check(path) {
        Ok(pair) => pair,
        Err(e) => {
            c.host_errors += 1;
            eprintln!("STAGE0 {} {e}", path.display());
            return Ok(());
        }
    };
    compare_types(path, &source, &lexer.tokens, &s, &checked, c);
    let (covered, unsupported) = equivalence::compare(&program, &dump, &source)?;
    if unsupported > 0 {
        eprintln!(
            "PARTIAL {} {covered} fully probed, {unsupported} without complete execution probes",
            path.display()
        );
    }
    c.ir += covered;
    c.unsupported += unsupported;
    Ok(())
}

fn collect(dir: &Path, list: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if dir.is_file() {
        if dir.extension().is_some_and(|s| s == "vl") {
            list.push(dir.to_owned());
        }
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let e = entry?;
        if !e.file_type()?.is_symlink() {
            collect(&e.path(), list)?;
        }
    }
    Ok(())
}
fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let exe = PathBuf::from(args.next().expect("differential <velo-self> [paths...]"));
    let mut allow_partial_ir = false;
    let mut report = None;
    let mut paths = Vec::new();
    for arg in args {
        if arg == "--allow-partial-ir" {
            allow_partial_ir = true;
        } else if let Some(p) = arg.to_str().and_then(|s| s.strip_prefix("--report=")) {
            report = Some(PathBuf::from(p));
        } else {
            paths.push(PathBuf::from(arg));
        }
    }
    if paths.is_empty() {
        paths.extend([PathBuf::from("examples"), PathBuf::from("stdlib")]);
    }
    let mut files = Vec::new();
    for p in paths {
        collect(&p, &mut files).unwrap();
    }
    files.sort();
    let mut c = Counts::default();
    let mut rows = String::from(
        "source\ttokens\tast_nodes\ttypes\ttype_missing\ttype_mismatch\tir_probed\tir_incomplete\terrors\n",
    );
    for path in files {
        let old = c;
        c.files += 1;
        if let Err(e) = host::with_dependencies(&path, |p| run(&exe, p, &mut c)) {
            c.errors += 1;
            eprintln!("FAIL {} {e}", path.display());
        }
        rows.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            path.display()
                .to_string()
                .replace('\\', "/")
                .replace(['\t', '\r', '\n'], " "),
            c.tokens - old.tokens,
            c.nodes - old.nodes,
            c.types - old.types,
            c.missing - old.missing,
            c.mismatch - old.mismatch,
            c.ir - old.ir,
            c.unsupported - old.unsupported,
            c.host_errors - old.host_errors + c.errors - old.errors
        ));
    }
    if let Some(path) = report {
        if let Err(e) = std::fs::write(&path, rows) {
            eprintln!("cannot write {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    println!("{c:?}");
    if c.unsupported > 0 {
        println!(
            "INCOMPLETE IR coverage: {} graphs were not fully probed",
            c.unsupported
        );
    }
    if c.files == 0
        || c.errors + c.host_errors + c.missing + c.mismatch > 0
        || (!allow_partial_ir && c.unsupported > 0)
    {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
