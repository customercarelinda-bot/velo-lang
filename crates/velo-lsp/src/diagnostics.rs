use crate::analysis::Snapshot;
use std::collections::BTreeSet;
use tower_lsp::lsp_types::*;
use velo_ast::{ItemKind, Language};

fn diagnostic(range: Range, error: &velo_ast::Diagnostic, language: Language) -> Diagnostic {
    Diagnostic {
        range,
        severity: Some(DiagnosticSeverity::ERROR),
        source: Some("velo".into()),
        message: format!(
            "{}\n{}{}",
            language.select(&error.message),
            language.select("建议： / Help: "),
            language.select(error.help)
        ),
        ..Default::default()
    }
}

pub fn collect(s: &Snapshot, language: Language) -> Vec<Diagnostic> {
    let file = s.file();
    let local = |d: &&velo_ast::Diagnostic| s.at(d.span.start).uri == file.uri;
    let present = |d: &velo_ast::Diagnostic| diagnostic(file.range(d.span.clone()), d, language);
    let syntax = s
        .syntax
        .iter()
        .filter(local)
        .map(present)
        .collect::<Vec<_>>();
    if !syntax.is_empty() {
        return syntax;
    }
    // 尚未命名的缓冲区没有目录上下文，无法判定相对模块路径。
    if file.uri.scheme() != "file"
        && (s.module.items.iter().any(|item| match &item.kind {
            ItemKind::Module(_) => true,
            ItemKind::FromImport { path, .. } | ItemKind::Import { path, .. } => {
                path.first().is_some_and(|n| n.text != "std")
            }
            _ => false,
        }) || velo_lexer::lex(&file.source)
            .tokens
            .iter()
            .any(|t| t.kind == velo_lexer::TokenKind::Keyword("super")))
    {
        return vec![];
    }
    let mut reports = s
        .analysis
        .diagnostics
        .iter()
        .filter(local)
        .map(present)
        .collect::<Vec<_>>();
    if !reports.is_empty() {
        return reports;
    }
    // 只警告从未引用的 var 声明。参数、模式绑定、同名内层变量及显式 _ 前缀均不误报。
    let mut emitted = BTreeSet::new();
    for instance in s.analysis.instances.values() {
        if s.at(s.source_span(&instance.span).start).uri != file.uri {
            continue;
        }
        let used: BTreeSet<_> = instance.names.values().copied().collect();
        for var in &instance.locals {
            let span = s.source_span(&var.name.span);
            if !var.mutable
                || var.name.text.starts_with('_')
                || used.contains(&var.name.span.start)
                || !emitted.insert(span.start)
            {
                continue;
            }
            let Some(prefix) = span
                .start
                .checked_sub(file.base)
                .and_then(|i| file.source.get(..i))
            else {
                continue;
            };
            if prefix
                .lines()
                .last()
                .is_none_or(|line| line.trim() != "var")
            {
                continue;
            }
            reports.push(Diagnostic{
                severity: Some(DiagnosticSeverity::WARNING),
                range:file.range(span.clone()),
                source:Some("velo".into()),
                tags:Some(vec![DiagnosticTag::UNNECESSARY]),
                message: language.select("未使用的可变变量\n建议：使用该变量或在名称前加下划线 / Unused mutable variable\nHelp: Use the variable or prefix its name with _").into(),
                ..Default::default()
            });
        }
    }
    reports
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyword_completions;
    use velo_lexer::{CONTEXTUAL_KEYWORDS, KEYWORDS};

    fn check_document(source: &str, language: Language) -> Vec<Diagnostic> {
        collect(&Snapshot::single(source), language)
    }

    fn diagnostics(
        source: &str,
        errors: Vec<velo_ast::Diagnostic>,
        language: Language,
    ) -> Vec<Diagnostic> {
        let lines = crate::text::Lines::new(source);
        errors
            .iter()
            .map(|d| diagnostic(lines.range(source, d.span.clone()), d, language))
            .collect()
    }

    #[test]
    fn positions_use_utf16_after_crlf_and_non_bmp_text() {
        let text = "a\r\n中💡x\r\n";
        let start = text.find('💡').unwrap();
        let errors = vec![velo_ast::Diagnostic {
            span: start..start + 4,
            message: "非法字符 / Invalid character".into(),
            help: "移除字符 / Remove this character",
        }];
        let results = diagnostics(text, errors, Language::English);
        assert_eq!(
            results[0].range,
            Range::new(Position::new(1, 1), Position::new(1, 3))
        );
        assert_eq!(
            results[0].message,
            "Invalid character\nHelp: Remove this character"
        );
    }

    #[test]
    fn reports_empty_eof_span_on_the_final_line() {
        let text = "a\r\n";
        let errors = vec![velo_ast::Diagnostic {
            span: text.len()..text.len(),
            message: "缺少语句 / Missing statement".into(),
            help: "添加语句 / Add a statement",
        }];
        let results = diagnostics(text, errors, Language::Chinese);
        let end = Position::new(1, 0);
        assert_eq!(results[0].range, Range::new(end, end));
        assert_eq!(results[0].message, "缺少语句\n建议：添加语句");
    }

    #[test]
    fn publishes_multiple_syntax_errors_then_clears_after_edit() {
        let parse = |text: &str| check_document(text, Language::Chinese);
        let errors = parse("fn main():\n    let first =\n    let second =\n");
        assert!(errors.iter().any(|d| d.range.start.line == 1));
        assert!(errors.iter().any(|d| d.range.start.line == 2));
        assert!(parse("fn main():\n    let first = 1\n    let second = 2\n").is_empty());
    }

    #[test]
    fn semantic_diagnostics_use_utf16_and_clear_after_edit() {
        let src = "fn main():\r\n    let number: Int = \"💡\"";
        let errors = check_document(src, Language::English);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(
            errors[0].range,
            Range::new(Position::new(1, 22), Position::new(1, 26))
        );
        assert!(errors[0].message.contains("Type mismatch"));
        assert!(errors[0].message.contains("Help: "));
        assert!(check_document(&src.replace("Int", "String"), Language::English).is_empty());
    }

    #[test]
    fn syntax_errors_suppress_semantic_cascades() {
        for tail in ["let broken =", "$"] {
            let src = format!("fn main():\n    let x = 1\n    x = 2\n    {tail}");
            let errors = check_document(&src, Language::English);
            assert!(!errors.is_empty());
            assert!(errors.iter().all(|d| d.range.start.line == 3), "{errors:?}");
        }
    }

    #[test]
    fn checks_standard_imports_but_waits_for_external_modules() {
        let invalid = "fn main():\n    let x = 1\n    x = 2";
        for prefix in ["mod utils", "from other import foo", "import other"] {
            assert!(check_document(&format!("{prefix}\n{invalid}"), Language::Chinese).is_empty());
        }
        assert!(check_document("fn f():\n    super.f()", Language::Chinese).is_empty());
        let src = format!("import std.io as io\n# super\n{invalid}");
        let errors = check_document(&src, Language::Chinese);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].range.start.line, 4);
        assert!(errors[0].message.contains("建议："));
    }

    #[test]
    fn completes_every_keyword_exactly_once() {
        let items = keyword_completions();
        assert_eq!(items.len(), KEYWORDS.len() + CONTEXTUAL_KEYWORDS.len());
        for &word in KEYWORDS.iter().chain(CONTEXTUAL_KEYWORDS) {
            assert!(
                items.iter().any(|item| {
                    item.label == word && item.kind == Some(CompletionItemKind::KEYWORD)
                }),
                "missing keyword: {word}"
            );
        }
    }
}
