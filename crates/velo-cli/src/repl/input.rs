//! 复用词法器判断续行，避免把字符串或注释里的冒号、括号当成语法。
use velo_ast::{Diagnostic, Language, StmtKind};
use velo_lexer::{TokenKind as K, lex};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Continuation {
    Done,
    Group,
    Literal,
    Block,
    Inference,
}

pub(super) fn ends_block(line: &str) -> bool {
    let line = line.trim_end();
    if line.starts_with([' ', '\t', '#']) {
        return false;
    }
    !matches!(
        line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next(),
        Some("elif" | "else" | "catch")
    )
}

pub(super) fn continuation(text: &str) -> Continuation {
    let mut group = Vec::new();
    let mut block = false;
    let mut last = None;
    for token in lex(text).tokens {
        match token.kind {
            K::LParen => group.push(K::RParen),
            K::LBracket => group.push(K::RBracket),
            K::LBrace => group.push(K::RBrace),
            K::RParen | K::RBracket | K::RBrace if group.pop() != Some(token.kind) => {
                return Continuation::Done;
            }
            // 每个物理行均含末尾换行。只有未闭合的三引号会吞掉它。
            K::MultilineString if token.span.end == text.len() => return Continuation::Literal,
            K::Newline if last == Some(K::Colon) && group.is_empty() => block = true,
            _ => {}
        }
        last = Some(token.kind);
    }
    if !group.is_empty() || (text.trim_start().starts_with('@') && text.lines().count() == 1) {
        Continuation::Group
    } else if block {
        Continuation::Block
    } else {
        Continuation::Done
    }
}

pub(super) struct Submission<'a> {
    pub source: String,
    pub start: usize,
    pub declaration: bool,
    pub moves: bool,
    text: &'a str,
    // (合成源码中该行内容的起始位置，本次输入中相同内容的位置)。
    lines: Vec<(usize, usize)>,
}

impl<'a> Submission<'a> {
    pub fn new(text: &'a str, declarations: &str, bindings: &str) -> Result<Self, Diagnostic> {
        let tokens = lex(text).tokens;
        let declaration = matches!(
            tokens[0].kind,
            K::Keyword(
                "const"
                    | "static"
                    | "import"
                    | "from"
                    | "pub"
                    | "fn"
                    | "mod"
                    | "type"
                    | "struct"
                    | "class"
                    | "trait"
                    | "enum"
                    | "impl"
            ) | K::At
        ) || (&text[tokens[0].span.clone()] == "async"
            && tokens.get(1).is_some_and(|t| t.kind == K::Keyword("fn")));
        let mut source = declarations.to_owned();
        if !declaration {
            // 提前退出会绕过本轮绑定的统一写回，函数内的 return 不受影响。
            if let Some(t) = tokens.iter().find(|t| t.kind == K::Keyword("return")) {
                return Err(Diagnostic {
                    span: t.span.clone(),
                    message: "只能在函数内返回 / Return is only allowed in a function".into(),
                    help: "直接输入表达式或用 :quit 退出 / Enter an expression or use :quit to exit",
                });
            }
            source.push_str("fn main():\n");
            source.push_str(bindings);
        }
        let start = source.len();
        let mut lines = Vec::new();
        let mut offset = 0;
        let mut multiline = tokens
            .iter()
            .filter(|t| t.kind == K::MultilineString)
            .peekable();
        for line in text.split_inclusive('\n') {
            while multiline.peek().is_some_and(|t| t.span.end <= offset) {
                multiline.next();
            }
            if !declaration && !multiline.peek().is_some_and(|t| t.span.start < offset) {
                source.push_str("    ");
            }
            lines.push((source.len(), offset));
            source.push_str(line);
            offset += line.len();
        }
        if declaration {
            source.push_str("fn main():\n");
            source.push_str(bindings);
            source.push_str("    0\n");
        }
        Ok(Self {
            source,
            start,
            declaration,
            moves: tokens.iter().any(|t| t.kind == K::Keyword("move")),
            text,
            lines,
        })
    }

    /// 空容器或未约束泛型的首次使用可以补全类型。语法错误、未定义名称等
    /// 仍然立即诊断，不让它们吞掉下一行。
    pub fn needs_type(&self, analysis: &velo_sema::Analysis) -> bool {
        if self.declaration {
            return false;
        }
        let Some(main) = analysis.instances.get("main") else {
            return false;
        };
        let value = match main.body.statements.last().map(|s| &s.kind) {
            Some(StmtKind::Binding {
                value, ty: None, ..
            }) => value,
            Some(StmtKind::Assign { target, value })
                if main.locals.iter().any(|l| l.name.span == target.span) =>
            {
                value
            }
            _ => return false,
        };
        value.span.start >= self.start
            && analysis.diagnostics.iter().all(|d| d.span == value.span)
            && main
                .expressions
                .get(&(value.span.start, value.span.end))
                .is_some_and(|ty| {
                    matches!(ty, velo_sema::Ty::Named(_, _) | velo_sema::Ty::Fn(_, _))
                        && !ty.concrete()
                })
    }

    fn position(&self, at: usize) -> usize {
        let i = self
            .lines
            .partition_point(|&(generated, _)| generated <= at);
        let (generated, original) = self.lines[i.saturating_sub(1)];
        (original + at.saturating_sub(generated)).min(self.text.len())
    }

    pub fn report(&self, errors: &[Diagnostic], language: Language, color: bool) -> String {
        let errors = errors
            .iter()
            .map(|d| Diagnostic {
                span: self.position(d.span.start)..self.position(d.span.end),
                ..d.clone()
            })
            .collect::<Vec<_>>();
        Diagnostic::render_all(&errors, "<repl>", self.text, language, color)
    }

    pub fn frames(&self, analysis: &velo_sema::Analysis) -> velo_codegen::SourceMap {
        analysis
            .instances
            .iter()
            .filter_map(|(name, function)| {
                let at = if name == "main" {
                    self.start
                } else {
                    function.span.start
                };
                let prefix = self.source.get(..at)?;
                Some((
                    name.clone(),
                    velo_rt::Frame {
                        file: "<repl>".into(),
                        function: name.clone(),
                        line: if name == "main" {
                            1
                        } else {
                            1 + prefix.bytes().filter(|&b| b == b'\n').count() as u32
                        },
                        column: 1,
                    },
                ))
            })
            .collect()
    }
}
