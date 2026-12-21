//! Velo 词法分析。即使输入有错误，仍返回带原文件 UTF-8 字节范围的记号流。

#[cfg(test)]
mod lexer_tests;
mod scanner;

use velo_ast::{Diagnostic, Name, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Ident,
    Keyword(&'static str),
    Integer,
    Float,
    Char,
    String,
    RawString,
    MultilineString,
    FStart,
    FText,
    InterpStart,
    InterpEnd,
    FEnd,
    DocComment,
    Newline,
    Indent,
    Dedent,
    Eof,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Dot,
    DotDot,
    DotDotEq,
    At,
    /// include <...> 的路径整体，允许非 ASCII 和空格。
    IncludePath,
    Bang,
    Comma,
    Colon,
    Arrow,
    FatArrow,
    Pipe,
    Question,
    Coalesce,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    /// 字符、字符串或插值文本的解码值。其余记号可通过 span 直接读取源码。
    pub value: Option<String>,
}

#[derive(Debug, Default)]
pub struct LexResult {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

impl LexResult {
    /// Strict consumers must not compile a partially recovered token stream.
    pub fn into_result(self) -> Result<Vec<Token>, Vec<Diagnostic>> {
        if self.diagnostics.is_empty() {
            Ok(self.tokens)
        } else {
            Err(self.diagnostics)
        }
    }
}

/// 扫描一个源文件。结果始终包含一个末尾的 Eof，注释中只保留文档注释。
pub fn lex(source: &str) -> LexResult {
    scanner::Scanner::new(source).scan()
}

/// 所有语法位置都保留的 46 个关键字，区分大小写。
pub const KEYWORDS: &[&str] = &[
    "let", "var", "const", "static", "if", "elif", "else", "match", "for", "in", "while", "loop",
    "break", "continue", "return", "defer", "fn", "await", "spawn", "yield", "lambda", "struct",
    "class", "enum", "trait", "impl", "type", "self", "Self", "super", "import", "from", "pub",
    "mod", "try", "raise", "unsafe", "ref", "move", "true", "false", "none", "and", "or", "not",
    "is",
];

/// 仅在指定文法位置具有关键字含义的标识符。
pub const CONTEXTUAL_KEYWORDS: &[&str] = &[
    "case", "async", "where", "as", "catch", "mut", "include", "macro", "comptime", "region",
];

/// 判断完整的标识符是否是保留关键字。
pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

/// 判断完整的标识符是否可用作上下文关键字。
pub fn is_contextual_keyword(word: &str) -> bool {
    CONTEXTUAL_KEYWORDS.contains(&word)
}

/// 验证一个完整的标识符，记录其在源文件中的字节范围。
pub fn parse_name(text: &str, start: usize) -> Result<Name, Diagnostic> {
    let span = start..start + text.len();
    let mut bytes = text.bytes();
    if !bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || text == "_"
        || is_keyword(text)
    {
        return Err(Diagnostic {
            span,
            message: "无效标识符 / Invalid identifier".into(),
            help: "用英文字母或下划线开头，避开保留字和单独的下划线 / Use an ASCII name other than a keyword or _",
        });
    }
    Ok(Name {
        text: text.to_owned(),
        span,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn keyword_sets_are_unique_and_disjoint() {
        assert_eq!(KEYWORDS.len(), 46);
        assert_eq!(CONTEXTUAL_KEYWORDS.len(), 10);
        let mut seen = HashSet::new();
        for &word in KEYWORDS.iter().chain(CONTEXTUAL_KEYWORDS) {
            assert!(seen.insert(word), "duplicate keyword: {word}");
        }
    }

    #[test]
    fn keyword_tables_match_the_specification() {
        let spec = include_str!("../../../docs/SPEC.md");
        for (heading, expected) in [("### 2.1 ", KEYWORDS), ("### 2.2 ", CONTEXTUAL_KEYWORDS)] {
            let (_, section) = spec.split_once(heading).expect("missing keyword section");
            let mut words: HashSet<_> = section
                .lines()
                .take_while(|line| !line.starts_with('#'))
                .filter_map(|line| {
                    line.strip_prefix("| `")?
                        .split_once("` |")
                        .map(|(word, _)| word)
                })
                .collect();
            if heading == "### 2.2 " {
                let v2 = include_str!("../../../docs/SPEC_V2.md");
                for word in ["mut", "include", "macro", "comptime"] {
                    assert!(v2.contains(&format!("`{word}`")));
                    words.insert(word);
                }
                let v3 = include_str!("../../../docs/SPEC_V3.md");
                assert!(v3.contains("`region`"));
                words.insert("region");
            }
            assert_eq!(words, expected.iter().copied().collect(), "{heading}");
        }
    }

    #[test]
    fn contextual_words_remain_identifiers_during_lexing() {
        for &word in CONTEXTUAL_KEYWORDS {
            assert!(is_contextual_keyword(word));
            assert!(!is_keyword(word));
            assert!(parse_name(word, 0).is_ok());
        }
        for &word in KEYWORDS {
            assert!(is_keyword(word));
            assert!(!is_contextual_keyword(word));
            assert!(parse_name(word, 0).is_err());
        }
        assert!(parse_name("_", 0).is_err());
        assert!(parse_name("_n", 0).is_ok());
    }

    #[test]
    fn lookup_requires_exact_spelling_and_case() {
        assert!(is_keyword("self"));
        assert!(is_keyword("Self"));
        for word in ["", "SELF", "Let", "Async", "case_", "letter", " as"] {
            assert!(!is_keyword(word));
            assert!(!is_contextual_keyword(word));
        }
    }
}
