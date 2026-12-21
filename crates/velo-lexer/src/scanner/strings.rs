use super::Scanner;
use crate::{
    Token, TokenKind,
    TokenKind::{Char, FEnd, FText, InterpEnd, InterpStart, MultilineString, RawString},
};

impl Scanner<'_> {
    fn emit_text(&mut self, kind: TokenKind, start: usize, value: String) {
        self.out.tokens.push(Token {
            kind,
            span: start..self.pos,
            value: Some(value),
        });
    }

    fn unterminated(&mut self, start: usize) {
        self.error(start..self.pos,
            "字面量缺少结束引号 / Unterminated literal",
            "补上配对的引号，跨行时使用三引号 / Close the quote or use triple quotes for multiline text");
    }

    pub(super) fn quoted(&mut self, kind: TokenKind, start: usize) {
        let delimiter = match kind {
            Char => "'",
            MultilineString => "\"\"\"",
            _ => "\"",
        };
        let multiline = kind == MultilineString && self.interpolation_depth == 0;
        let mut value = String::new();
        loop {
            if self.take(delimiter) {
                if kind == Char && value.chars().count() != 1 {
                    self.error(start..self.pos,
                        "字符字面量长度错误 / Invalid character literal",
                        "单引号中应恰有一个 Unicode 标量 / Use exactly one Unicode scalar in single quotes");
                }
                break;
            }
            match self.peek() {
                Some('\\') if kind != RawString => value.push(self.escape()),
                Some(c) if multiline || !matches!(c, '\r' | '\n') => {
                    self.pos += c.len_utf8();
                    value.push(c);
                }
                _ => {
                    self.unterminated(start);
                    break;
                }
            }
        }
        self.emit_text(kind, start, value);
    }

    // 调用时位于 f" 或插值的 } 之后，遇到下一个表达式就交回主循环。
    pub(super) fn formatted_tail(&mut self) {
        let start = self.pos;
        let mut text = String::new();
        loop {
            let at = self.pos;
            match self.peek() {
                Some('{') if self.take("{{") => text.push('{'),
                Some('}') if self.take("}}") => text.push('}'),
                Some('}') => {
                    self.pos += 1;
                    self.error(
                        at..self.pos,
                        "插值文本中有孤立的右花括号 / Unmatched } in format string",
                        "使用 }} 表示右花括号 / Escape a literal } as }}",
                    );
                    text.push('}');
                }
                Some('\\') => text.push(self.escape()),
                Some(c) if !matches!(c, '"' | '{' | '\r' | '\n') => {
                    self.pos += c.len_utf8();
                    text.push(c);
                }
                _ => break,
            }
        }
        if self.pos != start {
            self.emit_text(FText, start, text);
        }
        let at = self.pos;
        if self.take("\"") {
            self.emit(FEnd, at);
        } else if self.take("{") {
            self.groups.push((InterpEnd, at));
            self.interpolation_depth += 1;
            self.emit(InterpStart, at);
        } else {
            self.unterminated(start);
        }
    }

    fn escape(&mut self) -> char {
        let start = self.pos;
        self.pos += 1; // 反斜杠
        if let Some(c) = self.peek().filter(|c| !matches!(c, '\r' | '\n')) {
            self.pos += c.len_utf8();
            match c {
                '"' | '\'' | '\\' => return c,
                'n' => return '\n',
                'r' => return '\r',
                't' => return '\t',
                '0' => return '\0',
                'u' if self.take("{") => {
                    let digits_start = self.pos;
                    while self.peek().is_some_and(|ch| ch.is_ascii_hexdigit()) {
                        self.pos += 1;
                    }
                    let digits = &self.source[digits_start..self.pos];
                    if self.take("}") && (1..=6).contains(&digits.len()) {
                        if let Some(scalar) = u32::from_str_radix(digits, 16)
                            .ok()
                            .and_then(char::from_u32)
                        {
                            return scalar;
                        }
                    }
                }
                _ => {}
            }
        }
        self.error(
            start..self.pos,
            "无效转义序列 / Invalid escape sequence",
            "使用有效转义，例如 \\n 或 \\u{41} / Use a valid escape such as \\n or \\u{41}",
        );
        char::REPLACEMENT_CHARACTER
    }
}
