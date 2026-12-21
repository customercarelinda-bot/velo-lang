use ariadne::{Color, Config, Fmt, Label, Report, ReportKind, Source};
use std::{io::Write, ops::Range};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Chinese,
    English,
}

impl Language {
    /// 诊断模板用空格包围的斜线分隔两种译文。单语消息原样保留。
    pub fn select(self, text: &str) -> &str {
        match (self, text.split_once(" / ")) {
            (Self::Chinese, Some((zh, _))) => zh,
            (Self::English, Some((_, en))) => en,
            (_, None) => text,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Diagnostic {
    /// 源码中的 UTF-8 字节区间，左闭右开。
    pub span: Range<usize>,
    pub message: std::borrow::Cow<'static, str>,
    pub help: &'static str,
}

// 保持标量数量不变，防止源码中的终端转义和额外的 Unicode 换行干扰报告。
fn visible(c: char) -> char {
    match c {
        '\n' | '\t' => c,
        c if c.is_whitespace() => ' ',
        c if c.is_control() => '�',
        c => c,
    }
}

fn display(text: &str, start_column: usize) -> String {
    let mut out = String::new();
    for (col, c) in (start_column..).zip(text.chars()) {
        if c == '\t' {
            // 与 Ariadne 的四列制表位一致。
            out.push_str(&"    "[col % 4..]);
        } else {
            out.push(visible(c));
        }
    }
    out
}

impl Diagnostic {
    pub fn render(&self, file: &str, source: &str) -> String {
        self.render_with(file, source, Language::Chinese, false)
    }

    pub fn render_with(&self, file: &str, source: &str, language: Language, color: bool) -> String {
        Self::render_all(std::slice::from_ref(self), file, source, language, color)
    }

    /// 批量报告共享同一份行索引。位置按 UTF-8 字节读取，列号按标量计数，
    /// 波浪线按终端显示宽度排列。多行错误高亮首行，缺失记号至少占一格。
    pub fn render_all(
        diagnostics: &[Self],
        file: &str,
        source: &str,
        language: Language,
        color: bool,
    ) -> String {
        if diagnostics.is_empty() {
            return String::new();
        }
        let file = file.replace(char::is_control, "�");
        let mut lines = vec![0];
        lines.extend(source.match_indices('\n').map(|(i, _)| i + 1));
        let mut cache = color.then(|| {
            // 末尾附加不可见的空格，使 Ariadne 能定位换行之后的 EOF。
            let text: String = source.chars().map(visible).chain([' ']).collect();
            (file.as_str(), Source::from(text))
        });
        let mut out = Vec::new();
        for diagnostic in diagnostics {
            let start = diagnostic.span.start.min(source.len());
            let line = lines.partition_point(|&offset| offset <= start);
            let base = lines[line - 1];
            let end = lines.get(line).copied().unwrap_or(source.len());
            let text = source[base..end].trim_end_matches(['\r', '\n']);
            let mut left = (start - base).min(text.len());
            while !text.is_char_boundary(left) {
                left -= 1;
            }
            let mut right = diagnostic
                .span
                .end
                .saturating_sub(base)
                .clamp(left, text.len());
            while !text.is_char_boundary(right) {
                right += 1;
            }

            let col = text[..left].chars().count();
            let pad = " ".repeat(display(&text[..left], 0).width());
            let marks = "~".repeat(display(&text[left..right], col).width().max(1));
            let message = language.select(&diagnostic.message);
            let help = language.select(diagnostic.help);
            let tip = language.select("建议： / Help: ");
            if let Some(cache) = &mut cache {
                let offset = cache
                    .1
                    .line(line - 1)
                    .expect("indexed source line")
                    .offset()
                    + col;
                let span = (
                    file.as_str(),
                    offset..offset + text[left..right].chars().count(),
                );
                let kind = match language {
                    Language::Chinese => ReportKind::Custom("错误", Color::Red),
                    Language::English => ReportKind::Error,
                };
                Report::build(kind, span.clone())
                    .with_config(Config::default().with_compact(true))
                    .with_message(message)
                    .with_label(Label::new(span).with_color(Color::Red))
                    .finish()
                    .write(cache, &mut out)
                    .expect("writing to memory");
                // Ariadne 的紧凑模式没有波浪线，按同一行号栏宽度补齐。
                let margin = " ".repeat(line.to_string().len() + 2);
                writeln!(out, "{margin}│{pad}{}", marks.fg(Color::Red)).unwrap();
                writeln!(out, "{}{help}", tip.fg(Color::Cyan)).unwrap();
            } else {
                let title = language.select("错误： / Error: ");
                writeln!(out, "{file}:{line}:{} {title}{message}", col + 1).unwrap();
                writeln!(
                    out,
                    "  | {}\n  | {pad}{marks}\n{tip}{help}",
                    display(text, 0)
                )
                .unwrap();
            }
        }
        out.pop();
        String::from_utf8(out).expect("diagnostics contain UTF-8")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(span: Range<usize>) -> Diagnostic {
        Diagnostic {
            span,
            message: "无效字符".into(),
            help: "移除此字符",
        }
    }

    #[test]
    fn scalar_column_and_visual_width_are_distinct() {
        let source = "a\r\n\t名💡\r\nb";
        let diagnostic = error(7..source.len());
        assert_eq!(diagnostic.to_string(), "无效字符");
        assert_eq!(
            diagnostic.render("例.vl", source),
            "例.vl:2:3 错误：无效字符\n  |     名💡\n  |       ~~\n建议：移除此字符"
        );
    }

    #[test]
    fn missing_tokens_have_a_visible_marker() {
        for (source, position) in [("", "1:1"), ("名", "1:2"), ("x\r\n", "2:1")] {
            let output = error(source.len()..source.len()).render("a.vl", source);
            assert!(output.starts_with(&format!("a.vl:{position} ")));
            assert!(output.contains("~\n建议："));
        }
    }

    #[test]
    fn malformed_offsets_are_clamped_to_scalar_and_line_boundaries() {
        let source = "名字\r\n";
        let render = |span| error(span).render("a.vl", source);
        assert_eq!(render(1..2), render(0..3));
        assert_eq!(render(7..usize::MAX), render(6..6));
        assert_eq!(render(usize::MAX..usize::MAX), render(8..8));
    }

    #[test]
    fn language_selects_message_and_suggestion_independently() {
        let d = Diagnostic {
            span: 0..2,
            message: "意外的记号 / Unexpected token".into(),
            help: "删除记号 / Remove this token",
        };
        let english = d.render_with("a.vl", "()", Language::English, false);
        assert!(english.starts_with("a.vl:1:1 Error: Unexpected token"));
        assert!(english.ends_with("~~\nHelp: Remove this token"));
        assert!(!english.contains('\x1b'));
        assert!(!d.render("a.vl", "()").contains("Unexpected"));
        assert_eq!(Language::English.select("unchanged"), "unchanged");
    }

    fn uncolored(text: &str) -> String {
        let mut escape = false;
        text.chars()
            .filter(|&c| {
                if c == '\x1b' {
                    escape = true;
                } else if escape && c == 'm' {
                    escape = false;
                    return false;
                }
                !escape
            })
            .collect()
    }

    #[test]
    fn ariadne_shows_one_numbered_source_line_and_aligned_marker() {
        let source = format!("{}\t名💡\r\n", "# abc\r\n".repeat(9));
        let start = source.find('💡').unwrap();
        let output =
            error(start..start + 4).render_with("文件.vl", &source, Language::Chinese, true);
        assert!(output.contains("\x1b["));
        let plain = uncolored(&output);
        assert!(plain.contains("文件.vl:10:3"), "{plain}");
        assert_eq!(plain.matches("名💡").count(), 1);
        assert!(
            plain.contains(" 10 │    名💡\n    │      ~~\n建议：移除此字符"),
            "{plain}"
        );
    }

    #[test]
    fn color_reports_include_the_empty_final_line() {
        for (input, at) in [("", "1:1"), ("例", "1:2"), ("x\r\n", "2:1")] {
            let plain = uncolored(&error(input.len()..input.len()).render_with(
                "test.vl",
                input,
                Language::English,
                true,
            ));
            assert!(plain.contains(&format!("test.vl:{at}")), "{plain}");
            assert!(plain.contains("~\nHelp:"));
        }
    }

    #[test]
    fn batch_reports_keep_order_and_escape_control_characters() {
        let diagnostics = [error(0..1), error(7..8)];
        let input = "\x1b[31m\nab";
        for color in [true, false] {
            let text =
                Diagnostic::render_all(&diagnostics, "a.vl", input, Language::Chinese, color);
            let plain = uncolored(&text);
            assert!(plain.contains("�[31m"));
            assert!(plain.find("a.vl:1:1").unwrap() < plain.find("a.vl:2:2").unwrap());
            assert_eq!(plain.matches("建议：").count(), 2);
        }
    }
}
