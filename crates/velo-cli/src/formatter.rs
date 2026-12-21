//! 保留源码拼写的 AST 格式化器。语法树决定声明分组和表达式间距，
//! 词法记号和相邻区间之间的源码负责保留字面量、显式括号及注释。

mod layout;
#[cfg(test)]
mod tests;

use layout::Layout;
use velo_ast::{Diagnostic, Language};
use velo_lexer::{Token, TokenKind as K, lex};

pub fn format(name: &str, source: &str, language: Language, color: bool) -> Result<String, String> {
    let parse = if name.ends_with(".vlh") {
        velo_parser::parse_header_at
    } else {
        velo_parser::parse_at
    };
    let parsed = parse(source, 0);
    let mut input = lex(source);
    let errors = || Diagnostic::render_all(&parsed.diagnostics, name, source, language, color);
    // 与 Parser::sort_diagnostics 的去重策略一致。
    input.diagnostics.dedup_by_key(|d| d.span.start);
    // 词法器对两空格、Tab 等非标准缩进仍给出正确的布局记号。
    // 只容许位于行首空白内的词法错误，退格跨越已有层级等错误必须原样报告。
    if !parsed.diagnostics.is_empty()
        && (input.diagnostics != parsed.diagnostics
            || input.diagnostics.iter().any(|d| {
                let text = &source[d.span.clone()];
                text.is_empty() || !text.bytes().all(|b| matches!(b, b' ' | b'\t'))
            }))
    {
        return Err(errors());
    }

    let layout = Layout::new(&parsed.module);
    let output = print(source, &input.tokens, &layout).ok_or_else(errors)?;
    // 比较完整的语法输入，包括换行、缩进层级、字面量和文档注释。
    // 仅改变其字节位置和布局记号本身的空白，才能保证重解析结构一致。
    let after = lex(&output);
    if !after.diagnostics.is_empty()
        || !spelling(source, &input.tokens).eq(spelling(&output, &after.tokens))
        || !parse(&output, 0).diagnostics.is_empty()
    {
        if !parsed.diagnostics.is_empty() {
            return Err(errors());
        }
        return Err(Diagnostic {
            span: 0..0,
            message: "格式化改变了语法结构，已取消写入 / Formatting would change syntax".into(),
            help: "请保留原始文件并报告该示例 / Keep the original file and report the example",
        }
        .render_with(name, source, language, color));
    }
    Ok(output)
}

fn spelling<'a>(source: &'a str, tokens: &'a [Token]) -> impl Iterator<Item = (K, &'a str)> {
    tokens.iter().map(|token| {
        let text = match token.kind {
            K::Indent | K::Dedent | K::Newline => "",
            _ => &source[token.span.clone()],
        };
        (token.kind, text)
    })
}

struct Line {
    indent: usize,
    blank_before: bool,
    comment: bool,
    text: String,
}

fn width(whitespace: &str) -> usize {
    whitespace
        .bytes()
        .map(|b| if b == b'\t' { 4 } else { 1 })
        .sum()
}

fn print(source: &str, tokens: &[Token], layout: &Layout) -> Option<String> {
    let mut lines: Vec<Line> = Vec::new();
    let mut columns = vec![0]; // 保留原缩进宽度直到独立注释排版完毕。
    let mut depth = 0;
    let mut groups = 0;
    let mut previous = K::Newline;
    let mut cursor = 0;
    for token in tokens {
        let kind = token.kind;
        let start = token.span.start;
        // 已从 AST 中读取整个插值表达式，跳过它的内部记号。
        if start < cursor {
            continue;
        }
        match kind {
            K::Indent => {
                depth += 1;
                columns.push(width(&source[token.span.clone()]));
                continue;
            }
            K::Dedent => {
                depth -= 1;
                continue;
            }
            K::DocComment | K::Newline => continue,
            _ => {}
        }

        let gap = &source[cursor..start];
        let mut blank = false;
        // 普通注释没有独立的 Token，只读取两个已识别记号之间的空隙，
        // 字符串里的 #、换行和缩进不会出现在这里。
        for (i, piece) in gap.split_inclusive('\n').enumerate() {
            let raw = piece.trim_end_matches(['\r', '\n']);
            let text = raw.trim_start_matches([' ', '\t']);
            if text.is_empty() {
                if i != 0 && piece.ends_with('\n') {
                    blank = true;
                }
            } else if i == 0 && !lines.is_empty() {
                let line = lines.last_mut().unwrap();
                line.text.push_str("  ");
                line.text.push_str(text);
            } else {
                // 在退格之前，独立注释可以属于刚结束的块，也可以属于外层。
                let original = width(&raw[..raw.len() - text.len()]);
                let level = columns.partition_point(|&w| w <= original) - 1;
                lines.push(Line {
                    indent: level.max(depth) + groups,
                    blank_before: blank,
                    comment: true,
                    text: text.to_owned(),
                });
                blank = false;
            }
        }
        if kind == K::Eof {
            break;
        }
        // 遇到不完整的退格时，词法器会恢复到最近的外层。拒绝猜测这种
        // 语句的归属，只有原始列号确实落在栈中相应层级时才继续。
        if groups == 0 && depth + 1 < columns.len() {
            let (_, spaces) = gap.rsplit_once('\n')?;
            if width(spaces) != columns[depth] {
                return None;
            }
        }
        columns.truncate(depth + 1);
        let closing = matches!(kind, K::RParen | K::RBracket | K::RBrace);
        if closing {
            groups -= 1;
        }
        if lines.is_empty() || gap.contains('\n') {
            let indent = depth + groups;
            if closing || matches!(previous, K::Colon | K::LParen | K::LBracket | K::LBrace) {
                blank = false;
            }
            if let Some(&separate) = layout.blank_before.get(&start) {
                // 分隔线放在声明及其前导文档之前。
                let mut first = lines.len();
                while first > 0 && lines[first - 1].comment && lines[first - 1].indent == indent {
                    first -= 1;
                }
                if first == lines.len() {
                    blank = separate;
                } else {
                    lines[first].blank_before = separate;
                    blank = false;
                }
            }
            if lines.last().is_some_and(|line| line.text.starts_with('@')) {
                blank = false;
            }
            lines.push(Line {
                indent,
                blank_before: blank,
                comment: false,
                text: String::new(),
            });
        } else if layout.space(previous, kind, start) {
            lines.last_mut().unwrap().text.push(' ');
        }
        let end = if kind == K::FStart {
            layout.interpolations[&start]
        } else {
            token.span.end
        };
        lines.last_mut().unwrap().text.push_str(&source[start..end]);
        if matches!(kind, K::LParen | K::LBracket | K::LBrace) {
            groups += 1;
        }
        previous = kind;
        cursor = end;
    }

    let mut result = String::with_capacity(source.len());
    for line in lines {
        if line.blank_before && !result.is_empty() {
            result.push('\n');
        }
        for _ in 0..line.indent {
            result.push_str("    ");
        }
        result.push_str(&line.text);
        result.push('\n');
    }
    Some(result)
}
