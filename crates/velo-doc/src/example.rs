//! Read fenced examples from lexer-provided doc spans, preserving indentation
//! that the display text of DocComment intentionally strips.
use crate::{Example, model::Page};
use std::{collections::BTreeMap, path::Path};
use velo_ast::{Diagnostic, DocComment, ItemKind, Module};
use velo_db::VeloDb;

pub(crate) enum Part {
    Text(String),
    Code { body: String, checked: bool },
}

pub(crate) fn plain(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|p| match p {
            Part::Text(s) => s.as_str(),
            Part::Code { body, .. } => body.as_str(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn dedent(lines: &[&str]) -> String {
    let width = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() {
                ""
            } else {
                &line[width..]
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// A line that looks like a decorator inside a multiline string is just data.
fn has_marker(body: &str) -> bool {
    use velo_lexer::TokenKind as K;
    body.contains("@test")
        && velo_lexer::lex(body).tokens.windows(2).any(|pair| {
            pair[0].kind == K::At
                && pair[1].kind == K::Ident
                && &body[pair[1].span.clone()] == "test"
        })
}

/// A runnable program may be supplied verbatim. Short statements are wrapped
/// in main, leaving their imports at module scope. Named tests get a driver.
fn program(db: &VeloDb, body: &str) -> Result<String, &'static str> {
    let id = db.set_source("<doc-example>.vl", body);
    let parsed = db.parse_file(&id);
    let mut has_main = false;
    let mut implicit_main = false;
    let mut declarations = false;
    let mut tests = Vec::new();
    for item in &parsed.module.items {
        if let ItemKind::Function(f) = &item.kind {
            let name = &f.signature.name.text;
            if name == "main" {
                // A synthesized entry has no source spelling. Keep the explicit
                // doctest driver for snippets, without nesting module items.
                implicit_main |= f.signature.name.span.is_empty();
                has_main |= !f.signature.name.span.is_empty();
            } else if f.test {
                tests.push(format!("    {name}()"));
            } else {
                declarations = true;
            }
        } else if !matches!(
            item.kind,
            ItemKind::Import { .. } | ItemKind::FromImport { .. }
        ) {
            declarations = true;
        }
    }
    if (has_main || implicit_main) && !tests.is_empty() {
        return Err(
            "请把 main 与 @test 函数放进不同示例 / Separate main and @test functions into distinct examples",
        );
    }
    if has_main || (implicit_main && declarations) {
        return Ok(format!("{body}\n"));
    }
    if !tests.is_empty() {
        return Ok(format!("{body}\n\nfn main():\n{}\n", tests.join("\n")));
    }
    let mut imports = String::new();
    let mut lines = String::from("fn main():\n");
    for line in body.lines() {
        if line.starts_with("from ") || line.starts_with("import ") || line.starts_with("include ")
        {
            imports.push_str(line);
            imports.push('\n');
        } else {
            lines.push_str("    ");
            lines.push_str(line);
            lines.push('\n');
        }
    }
    Ok(imports + &lines)
}

fn error(comment: &DocComment, source: &str, file: &Path, msg: &'static str) -> String {
    Diagnostic {
        span:comment.span.clone(),
        message:msg.into(),
        help:"用配对的三反引号标记非空 Velo 示例 / Use matching fences around a non-empty Velo example",
    }.render(&file.to_string_lossy(),source)
}

fn blocks(comments: &[DocComment], src: &str, path: &Path) -> Result<Vec<(usize, Part)>, String> {
    let lines = comments
        .iter()
        .map(|d| {
            let raw = &src[d.span.start + 3..d.span.end];
            raw.strip_prefix(' ').unwrap_or(raw)
        })
        .collect::<Vec<_>>();
    let mut parts = vec![];
    let mut cursor = 0;
    while cursor < lines.len() {
        let start = cursor;
        let marker = lines[cursor].trim() == "@test"
            && lines
                .get(cursor + 1)
                .is_some_and(|l| l.trim().starts_with("```"));
        if marker {
            cursor += 1;
        }
        if let Some(info) = lines[cursor].trim().strip_prefix("```") {
            let fence = cursor;
            cursor += 1;
            let first = cursor;
            while cursor < lines.len() && lines[cursor].trim() != "```" {
                cursor += 1;
            }
            let explicit = marker
                || info
                    .split([' ', '\t', ','])
                    .any(|s| matches!(s, "@test" | "test"));
            let body = dedent(&lines[first..cursor]);
            let velo = matches!(
                info.split([' ', '\t', ',']).next(),
                Some("velo" | "vl" | "" | "@test" | "test")
            );
            let checked = explicit || (velo && has_marker(&body));
            if checked && (!velo || cursor == lines.len() || body.trim().is_empty()) {
                return Err(error(
                    &comments[fence],
                    src,
                    path,
                    "文档测试代码块不完整 / Invalid Velo test fence",
                ));
            }
            parts.push((
                comments.get(first).unwrap_or(&comments[fence]).span.start,
                Part::Code { body, checked },
            ));
            cursor += 1;
        } else {
            cursor += 1;
            while cursor < lines.len()
                && !lines[cursor].trim().starts_with("```")
                && lines[cursor].trim() != "@test"
            {
                cursor += 1;
            }
            let body = lines[start..cursor].join("\n");
            if !body.trim().is_empty() {
                parts.push((comments[start].span.start, Part::Text(body)));
            }
        }
    }
    Ok(parts)
}

fn adjacent(gap: &str) -> bool {
    gap.trim().is_empty() && gap.bytes().filter(|b| *b == b'\n').count() == 1
}

impl Page {
    pub fn read_comments(
        &mut self,
        db: &VeloDb,
        module: &Module,
        path: &Path,
        text: &str,
        tests: &mut Vec<Example>,
    ) -> Result<(), String> {
        let lines = text.match_indices('\n').map(|(n, _)| n).collect::<Vec<_>>();
        let mut counts = BTreeMap::new();
        let mut cursor = 0;
        while cursor < module.docs.len() {
            let start = cursor;
            cursor += 1;
            let first = module.docs[start].span.start;
            let line_start = text[..first].rfind('\n').map_or(0, |n| n + 1);
            if !text[line_start..first].trim().is_empty() {
                continue;
            }
            while cursor < module.docs.len()
                && adjacent(&text[module.docs[cursor - 1].span.end..module.docs[cursor].span.start])
            {
                cursor += 1;
            }
            let end = module.docs[cursor - 1].span.end;
            let index = self.items.partition_point(|e| e.start < end);
            let item = self
                .items
                .get_mut(index)
                .filter(|item| adjacent(&text[end..item.start]));
            let page_intro = text[..first].trim().is_empty()
                && (module.items.first().is_none_or(|i| {
                    !adjacent(&text[end..i.span.start.max(end)])
                        || matches!(
                            i.kind,
                            ItemKind::Module(_)
                                | ItemKind::Import { .. }
                                | ItemKind::FromImport { .. }
                        )
                }));
            let name = item.as_ref().map_or_else(
                || self.name.clone(),
                |it| format!("{}.{}", self.name, it.qualified()),
            );
            let blocks = blocks(&module.docs[start..cursor], text, path)?;
            for (offset, part) in &blocks {
                if let Part::Code {
                    body,
                    checked: true,
                } = part
                {
                    let ordinal = counts.entry(name.clone()).or_insert(0);
                    *ordinal += 1;
                    let source = program(db, body)
                        .map_err(|msg| error(&module.docs[start], text, path, msg))?;
                    tests.push(Example {
                        path: path.to_owned(),
                        line: 1 + lines.partition_point(|&o| o < *offset),
                        name: format!("{name}#{ordinal}"),
                        source,
                    });
                }
            }
            let content = blocks.into_iter().map(|(_, part)| part);
            if let Some(item) = item {
                item.docs.extend(content);
            } else if page_intro {
                self.description.extend(content);
            }
        }
        Ok(())
    }
}
