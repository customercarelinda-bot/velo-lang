//! Strict executable fences in the books and lexer-recognized ### comments.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use velo_lexer::{TokenKind, lex};

pub const BOOKS: [&str; 3] = [
    "docs/SPEC_V5_LTS.md",
    "docs/LEARN_VELO_V5.md",
    "docs/GAME_DEV_MASTERCLASS_V5.md",
];

#[derive(Debug)]
pub struct Case {
    pub file: String,
    pub line: usize,
    pub code: String,
    pub group: Option<String>,
    pub input: String,
    pub expected: Option<String>,
}

fn decode(text: &str) -> Result<String, String> {
    let mut decoded = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        decoded.push(if c == '\\' {
            match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('\\') => '\\',
                _ => return Err(format!("无效转义 {text:?}")),
            }
        } else {
            c
        });
    }
    Ok(decoded)
}

fn marker(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim();
    let c = line.chars().next()?;
    if !matches!(c, '~' | '`') {
        return None;
    }
    let info = line.trim_start_matches(c);
    let n = line.len() - info.len();
    (n >= 3).then_some((c, n, info.trim()))
}

fn scan(file: &str, lines: &[&str], offset: usize, book: bool) -> Result<Vec<Case>, String> {
    let mut cases = vec![];
    let mut metadata = BTreeMap::new();
    let mut i = 0;
    while i < lines.len() {
        let at = format!("{file}:{}", offset + i + 1);
        let line = lines[i].trim();
        i += 1;
        if let Some((key, val)) = line
            .strip_prefix("<!--")
            .and_then(|t| t.strip_suffix("-->"))
            .and_then(|t| t.trim().split_once(':'))
            .filter(|(key, _)| matches!(*key, "stdin" | "expect" | "group"))
        {
            if metadata.insert(key, val.trim()).is_some() {
                return Err(format!("{at} 重复的 {key} 标记"));
            }
            continue;
        }
        let Some((c, n, info)) = marker(line) else {
            if !line.is_empty() && !metadata.is_empty() {
                return Err(format!("{at} 元数据没有对应的围栏"));
            }
            continue;
        };
        let first = i;
        while i < lines.len()
            && !matches!(marker(lines[i]), Some((ch,count,"")) if ch==c && count>=n)
        {
            i += 1;
        }
        if i == lines.len() {
            return Err(format!("{at} 围栏未闭合"));
        }
        let body = &lines[first..i];
        i += 1;
        let lang = info
            .split([' ', '\t', ','])
            .next()
            .unwrap_or("")
            .trim_start_matches('.')
            .to_ascii_lowercase();
        if !matches!(lang.as_str(), "vl" | "velo" | "test" | "@test" | "") {
            if !metadata.is_empty() {
                return Err(format!("{at} 标记后的代码语言不是 Velo ({lang})"));
            }
            continue;
        }
        let width = body
            .iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.len() - s.trim_start_matches([' ', '\t']).len())
            .min()
            .ok_or_else(|| format!("{at} Velo 示例为空"))?;
        let mut code = body
            .iter()
            .map(|s| if s.trim().is_empty() { "" } else { &s[width..] })
            .collect::<Vec<_>>()
            .join("\n");
        code.push('\n');
        let expected = metadata.remove("expect").map(decode).transpose()?;
        if book && expected.is_none() {
            return Err(format!(
                "{at} 必须给出 <!-- expect: ... -->，非代码请显式标记 text"
            ));
        }
        let group = metadata.remove("group").map(String::from);
        if group.as_deref().is_some_and(|label| {
            label.is_empty()
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }) {
            return Err(format!("{at} 非法分组名"));
        }
        let input = decode(metadata.remove("stdin").unwrap_or_default())?;
        cases.push(Case {
            file: file.into(),
            line: offset + first + 1,
            code,
            group,
            input,
            expected,
        });
    }
    if !metadata.is_empty() {
        return Err(format!("{file} 存在没有对应示例的元数据"));
    }
    Ok(cases)
}

fn comments(file: &str, text: &str) -> Result<Vec<Case>, String> {
    let parsed = lex(text);
    if let Some(d) = parsed.diagnostics.first() {
        return Err(format!("{file} {}", d.message));
    }
    let mut cases = vec![];
    let starts = text.match_indices('\n').map(|(i, _)| i).collect::<Vec<_>>();
    let mut offset = 0;
    let mut lines = vec![];
    for tok in parsed
        .tokens
        .into_iter()
        .filter(|t| t.kind == TokenKind::DocComment)
    {
        let line = starts.partition_point(|&pos| pos < tok.span.start);
        if line != offset + lines.len() {
            cases.extend(scan(file, &lines, offset, false)?);
            offset = line;
            lines.clear();
        }
        let raw = &text[tok.span.start + 3..tok.span.end];
        lines.push(raw.strip_prefix(' ').unwrap_or(raw));
    }
    cases.extend(scan(file, &lines, offset, false)?);
    Ok(cases)
}

fn sources(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for e in fs::read_dir(dir).map_err(|e| format!("{} {e}", dir.display()))? {
        let e = e.map_err(|e| e.to_string())?;
        let kind = e.file_type().map_err(|e| e.to_string())?;
        let path = e.path();
        if kind.is_dir()
            && !matches!(
                e.file_name().to_str(),
                Some("target" | "dist" | "node_modules")
            )
        {
            sources(&path, files)?;
        } else if kind.is_file()
            && matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("vl" | "vlh")
            )
        {
            files.push(path);
        }
    }
    Ok(())
}

pub fn collect() -> Result<(Vec<Case>, usize), String> {
    let mut cases = vec![];
    for file in BOOKS {
        let text = fs::read_to_string(file).map_err(|e| format!("{file} {e}"))?;
        let group = scan(file, &text.lines().collect::<Vec<_>>(), 0, true)?;
        if group.is_empty() {
            return Err(format!("{file} 缺少可执行示例"));
        }
        cases.extend(group);
    }
    let dir = Path::new("stdlib");
    let mut files = vec![];
    sources(dir, &mut files)?;
    files.sort();
    // Keep the native @test driver, but execute ordinary display examples too.
    let mut drivers = BTreeMap::new();
    for ex in velo_doc::examples(&velo_db::VeloDb::new(), dir)? {
        drivers.insert((ex.path, ex.line), ex.source);
    }
    let old = cases.len();
    for path in &files {
        let file = path.to_string_lossy().replace('\\', "/");
        let abs = path.canonicalize().map_err(|e| e.to_string())?;
        let text = fs::read_to_string(path).map_err(|e| format!("{file} {e}"))?;
        for mut case in comments(&file, &text)? {
            if let Some(driver) = drivers.remove(&(abs.clone(), case.line)) {
                case.code = driver;
            }
            cases.push(case);
        }
    }
    if cases.len() == old || !drivers.is_empty() {
        return Err(format!(
            "标准库示例缺失或未匹配的 @test 行号 {:?}",
            drivers.keys()
        ));
    }
    Ok((cases, files.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_input_output_indentation_and_origin() {
        let text = "~~~ebnf\nskip\n~~~\n<!-- group: demo -->\n<!-- stdin: 4\\n -->\n<!-- expect: 4\\n5 -->\n~~~~.vl\n  fn main():\n      print(4)\n~~~~";
        let cases = scan("test", &text.lines().collect::<Vec<_>>(), 0, true).unwrap();
        assert_eq!(cases.len(), 1);
        let e = &cases[0];
        assert_eq!(
            (e.line, e.code.as_str(), e.input.as_str()),
            (8, "fn main():\n    print(4)\n", "4\n")
        );
        assert_eq!(e.expected.as_deref(), Some("4\n5"));
        assert_eq!(e.group.as_deref(), Some("demo"));
    }

    #[test]
    fn rejects_truncated_empty_mislabeled_or_unsafe_examples() {
        for body in [
            "~~~vl\nx",
            "~~~vl\n~~~",
            "~~~vl\nx\n~~~",
            "<!-- expect: x -->\n~~~vll\nx\n~~~",
            "<!-- group: ../escape -->\n<!-- expect: x -->\n~~~vl\nx\n~~~",
        ] {
            assert!(scan("test", &body.lines().collect::<Vec<_>>(), 0, true).is_err());
        }
    }

    #[test]
    fn counts_all_doc_fences_not_just_marked_tests() {
        let body = "let a = \"### ~~~vl\"\n### ~~~velo\n### print(1)\n### ~~~\n\n### ~~~vl @test\n### print(2)\n### ~~~";
        let cases = comments("test", body).unwrap();
        assert_eq!(cases.iter().map(|c| c.line).collect::<Vec<_>>(), [3, 7]);
        assert!(comments("test", "### ~~~vl\nlet x = 1\n### ~~~").is_err());
    }
}
