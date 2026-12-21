//! 每轮消费一个词法单元。括号和插值都使用显式栈，深层嵌套不递归调用扫描器。

mod strings;

use crate::{KEYWORDS, LexResult, Token, TokenKind, TokenKind::*};
use velo_ast::{Diagnostic, Span};

pub(super) struct Scanner<'s> {
    source: &'s str,
    pos: usize,
    indents: Vec<usize>,
    // 期望的结束记号与对应左括号的字节位置。InterpEnd 对应插值的单个 {。
    groups: Vec<(TokenKind, usize)>,
    interpolation_depth: usize,
    // 恢复时保留未配对的左括号记号，但不让它们吞掉后续逻辑行。
    unmatched: Vec<usize>,
    out: LexResult,
}

impl<'s> Scanner<'s> {
    pub(super) fn new(source: &'s str) -> Self {
        Self {
            source,
            pos: 0,
            indents: vec![0],
            groups: vec![],
            interpolation_depth: 0,
            unmatched: vec![],
            out: LexResult::default(),
        }
    }

    pub(super) fn scan(mut self) -> LexResult {
        self.scan_lines();
        // 到 EOF 才能断定左括号缺少配对。仅此错误路径再扫描一次，
        // 标出不能抑制换行的开括号。嵌套的正常续行仍由括号栈处理。
        if self
            .groups
            .first()
            .is_some_and(|&(_, start)| self.source[start..].contains('\n'))
        {
            let unmatched = self
                .groups
                .iter()
                .rev()
                .filter_map(|&(k, at)| (k != InterpEnd).then_some(at))
                .collect();
            self = Self::new(self.source);
            self.unmatched = unmatched;
            self.scan_lines();
        }
        while !self.groups.is_empty() {
            self.unclosed();
        }
        while self.indents.len() > 1 {
            self.indents.pop();
            self.emit(Dedent, self.pos);
        }
        self.emit(Eof, self.pos);
        self.out.diagnostics.sort_by_key(|d| d.span.start);
        self.out
    }

    fn scan_lines(&mut self) {
        let mut in_line = false;
        loop {
            let before_spaces = self.pos;
            while self.take(" ") || self.take("\t") {}
            let Some(ch) = self.peek() else { break };
            match ch {
                '#' => self.comment(),
                '\n' | '\r' => {
                    let start = self.pos;
                    if !self.take("\r\n") && !self.take("\n") {
                        self.pos += 1;
                        self.error(
                            start..self.pos,
                            "行末只有回车 / Bare carriage return",
                            "使用 LF 或 CRLF / Use LF or CRLF",
                        );
                    }
                    // f 字符串不允许跨物理行。出错时保留字符串外部的括号。
                    while self.interpolation_depth > 0 {
                        self.unclosed();
                    }
                    if in_line && self.groups.is_empty() {
                        self.emit(Newline, start);
                        in_line = false;
                    }
                }
                _ => {
                    if !in_line {
                        self.indent(before_spaces);
                        in_line = true;
                    }
                    self.token(ch);
                }
            }
        }
        if in_line {
            self.emit(Newline, self.pos);
        }
    }

    fn peek(&self) -> Option<char> {
        self.source[self.pos..].chars().next()
    }

    fn take(&mut self, text: &str) -> bool {
        if self.source[self.pos..].starts_with(text) {
            self.pos += text.len();
            true
        } else {
            false
        }
    }

    fn emit(&mut self, kind: TokenKind, start: usize) {
        self.out.tokens.push(Token {
            kind,
            span: start..self.pos,
            value: None,
        });
    }

    fn error(&mut self, span: Span, message: &'static str, help: &'static str) {
        self.out.diagnostics.push(Diagnostic {
            span,
            message: message.into(),
            help,
        });
    }

    fn comment(&mut self) {
        let start = self.pos;
        let tail = &self.source[start..];
        self.pos += tail.find(['\n', '\r']).unwrap_or(tail.len());
        if tail.starts_with("###") {
            self.emit(DocComment, start);
        }
    }

    fn indent(&mut self, start: usize) {
        let spaces = &self.source[start..self.pos];
        let mut width = spaces.len();
        if spaces.contains('\t') {
            self.error(
                start..self.pos,
                "缩进中不能使用制表符 / Tab in indentation",
                "将制表符替换为四个空格 / Replace tabs with four spaces",
            );
            width += 3 * spaces.bytes().filter(|&b| b == b'\t').count();
        }
        let current = *self.indents.last().unwrap();
        if width > current {
            if width != current + 4 {
                self.error(
                    start..self.pos,
                    "缩进增量必须是四个空格 / Invalid indentation increase",
                    "相对上一级增加四个空格 / Indent by exactly four spaces",
                );
            }
            // 记住实际宽度，避免同一块后续的每一行重复报错。
            self.indents.push(width);
            self.emit(Indent, start);
        } else if width < current {
            while width < *self.indents.last().unwrap() {
                self.indents.pop();
                self.emit(Dedent, self.pos);
            }
            if width != *self.indents.last().unwrap() {
                self.error(
                    start..self.pos,
                    "退格未对齐已有层级 / Inconsistent dedent",
                    "与外层代码块的缩进对齐 / Align with a previous indentation level",
                );
            }
        }
    }

    fn token(&mut self, ch: char) {
        let start = self.pos;
        if ch == '<'
            && self.indents.len() == 1
            && self.groups.is_empty()
            && self
                .out
                .tokens
                .last()
                .is_some_and(|t| t.kind == Ident && &self.source[t.span.clone()] == "include")
            && matches!(
                self.out.tokens.iter().rev().nth(1).map(|t| t.kind),
                None | Some(Newline | Dedent | DocComment)
            )
        {
            self.pos += 1;
            let rest = &self.source[self.pos..];
            self.pos += rest.find(['>', '\n', '\r']).unwrap_or(rest.len());
            if self.take(">") {
                self.emit(IncludePath, start);
            } else {
                self.error(
                    start..self.pos,
                    "头文件路径未结束 / Unclosed header path",
                    "在路径末尾补上 > / Close the include path with '>'",
                );
                self.emit(Invalid, start);
            }
        } else if self.take("f\"") {
            self.emit(FStart, start);
            self.formatted_tail();
        } else if self.take("r\"") {
            self.quoted(RawString, start);
        } else if self.take("\"\"\"") {
            self.quoted(MultilineString, start);
        } else if self.take("\"") {
            self.quoted(String, start);
        } else if self.take("'") {
            self.quoted(Char, start);
        } else if ch.is_ascii_digit() {
            self.number();
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            self.skip_word();
            let word = &self.source[start..self.pos];
            let kind = KEYWORDS
                .iter()
                .copied()
                .find(|w| *w == word)
                .map_or(Ident, Keyword);
            self.emit(kind, start);
        } else {
            self.pos += ch.len_utf8();
            let kind = match ch {
                '-' if self.take(">") => Arrow,
                '=' if self.take(">") => FatArrow,
                '|' if self.take(">") => Pipe,
                '=' if self.take("=") => EqEq,
                '!' if self.take("=") => Ne,
                '!' if self.peek() == Some('(') => Bang,
                '<' if self.take("=") => Le,
                '>' if self.take("=") => Ge,
                '(' => LParen,
                ')' => RParen,
                '[' => LBracket,
                ']' => RBracket,
                '{' => LBrace,
                '}' => RBrace,
                '.' if self.take(".=") => DotDotEq,
                '.' if self.take(".") => DotDot,
                '.' => Dot,
                '@' if self
                    .source
                    .as_bytes()
                    .get(self.pos)
                    .is_some_and(u8::is_ascii_alphabetic)
                    || self.out.tokens.last().is_some_and(|t| {
                        matches!(
                            t.kind,
                            Ident | RParen | RBracket | RBrace | Question | Keyword("self")
                        )
                    }) =>
                {
                    At
                }
                ',' => Comma,
                ':' => Colon,
                '?' if self.take("?") => Coalesce,
                '?' => Question,
                '+' => Plus,
                '-' => Minus,
                '*' => Star,
                '/' => Slash,
                '%' => Percent,
                '=' => Eq,
                '<' => Lt,
                '>' => Gt,
                _ => {
                    self.error(
                        start..self.pos,
                        "无法识别的字符 / Unexpected character",
                        "删除该字符或将它放在字符串中 / Remove the character or quote it",
                    );
                    Invalid
                }
            };
            match kind {
                LParen => self.open(RParen, start),
                LBracket => self.open(RBracket, start),
                LBrace => self.open(RBrace, start),
                RBrace if matches!(self.groups.last(), Some((InterpEnd, _))) => {
                    self.groups.pop();
                    self.interpolation_depth -= 1;
                    if self
                        .out
                        .tokens
                        .last()
                        .is_some_and(|t| t.kind == InterpStart)
                    {
                        self.error(
                            start..self.pos,
                            "插值内容为空 / Empty interpolation",
                            "在花括号中填写表达式 / Add an expression between braces",
                        );
                    }
                    self.emit(InterpEnd, start);
                    self.formatted_tail();
                    return;
                }
                RParen | RBracket | RBrace => {
                    // 不能让错误的 ) 或 ] 弹出插值边界。
                    let expected = self.groups.last().map(|&(k, _)| k);
                    if expected != Some(InterpEnd) {
                        self.groups.pop();
                    }
                    if expected != Some(kind) {
                        self.error(
                            start..self.pos,
                            "括号不匹配 / Mismatched closing delimiter",
                            "检查括号的种类和顺序 / Match the most recent opening delimiter",
                        );
                    }
                }
                _ => {}
            }
            self.emit(kind, start);
        }
    }

    fn open(&mut self, expected: TokenKind, start: usize) {
        self.groups.push((expected, start));
        if self.unmatched.last() == Some(&start) {
            self.unmatched.pop();
            self.unclosed();
        }
    }

    fn unclosed(&mut self) {
        let (expected, start) = self.groups.pop().unwrap();
        if expected == InterpEnd {
            self.interpolation_depth -= 1;
            self.error(
                start..start + 1,
                "插值表达式未闭合 / Unclosed interpolation",
                "在本行末尾前补上 } / Add } on the same line",
            );
        } else {
            self.error(
                start..start + 1,
                "括号未闭合 / Unclosed delimiter",
                "补上配对的右括号 / Add the corresponding closing delimiter",
            );
        }
    }

    fn skip_word(&mut self) {
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.pos += 1;
        }
    }

    // 识别一个数字段，要求下划线两侧都是合法数字。
    fn digits(&mut self, radix: u32) -> bool {
        let mut after_digit = false;
        let mut valid = true;
        while let Some(c) = self.peek() {
            if c.is_digit(radix) {
                after_digit = true;
            } else if c == '_' {
                valid &= after_digit;
                after_digit = false;
            } else {
                break;
            }
            self.pos += 1;
        }
        valid && after_digit
    }

    fn number(&mut self) {
        let start = self.pos;
        let mut kind = Integer;
        let mut valid = if self.take("0x") {
            self.digits(16)
        } else if self.take("0b") {
            self.digits(2)
        } else if self.take("0o") {
            self.digits(8)
        } else {
            let mut valid = self.digits(10);
            // 避免把成员访问 1.method() 的点当成小数点。
            if self.source[self.pos..]
                .strip_prefix('.')
                .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
            {
                self.pos += 1;
                kind = Float;
                valid &= self.digits(10);
            }
            if self.take("e") || self.take("E") {
                kind = Float;
                if matches!(self.peek(), Some('+' | '-')) {
                    self.pos += 1;
                }
                valid &= self.digits(10);
            }
            valid
        };
        let end = self.pos;
        self.skip_word();
        valid &= end == self.pos;
        if !valid {
            self.error(start..self.pos,
                "无效数字字面量 / Invalid numeric literal",
                "检查进制、指数及数字之间的下划线 / Check base, exponent and separators between digits");
            kind = Invalid;
        }
        self.emit(kind, start);
    }
}
