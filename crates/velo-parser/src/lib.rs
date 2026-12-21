//! 递归下降声明与语句解析器，表达式使用 Pratt 绑定力。
//! 编辑器使用 parse_recovering 获得部分语法树，编译路径必须拒绝含错误的输入。

mod expr;
mod game;
mod header;
#[cfg(test)]
mod header_tests;
mod item;
#[cfg(test)]
mod ownership_tests;
#[cfg(test)]
mod script_tests;
mod stmt;
#[cfg(test)]
mod v2_tests;

use velo_ast::*;
use velo_lexer::{Token, TokenKind as K};

type PResult<T> = Result<T, Diagnostic>;

#[derive(Debug)]
pub struct ParseResult {
    pub module: Module,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse_recovering(source: &str) -> ParseResult {
    parse_at(source, 0)
}

/// 为包中的每个独立文件分配全局字节范围，不重复解析之前的文件。
pub fn parse_at(source: &str, base: usize) -> ParseResult {
    parse_file(source, base, false)
}

/// 头文件允许省略类型定义体或函数体，普通源文件仍要求完整定义。
pub fn parse_header_at(source: &str, base: usize) -> ParseResult {
    parse_file(source, base, true)
}

pub fn parse_header(source: &str) -> Result<Module, Diagnostic> {
    let parsed = parse_header_at(source, 0);
    match parsed.diagnostics.into_iter().next() {
        Some(error) => Err(error),
        None => Ok(parsed.module),
    }
}

fn parse_file(source: &str, base: usize, header: bool) -> ParseResult {
    // File offsets are also used to allocate the first synthetic span after EOF.
    if base
        .checked_add(source.len())
        .and_then(|end| end.checked_add(1))
        .is_none()
    {
        return ParseResult {
            module: Module::default(),
            diagnostics: vec![Diagnostic {
                span: base..base,
                message: "源文件位置溢出 / Source offset overflow".into(),
                help: "检查文件起始偏移量 / Check the starting byte offset of this file",
            }],
        };
    }
    let mut p = Parser::new(source);
    p.header = header;
    let mut std_references: Vec<_> = p
        .tokens
        .windows(3)
        .filter_map(|t| {
            if t[0].kind == K::Ident
                && t[1].kind == K::Dot
                && t[2].kind == K::Ident
                && &source[t[0].span.clone()] == "std"
            {
                Some((
                    t[0].span.start + base..t[2].span.end + base,
                    format!("std.{}", &source[t[2].span.clone()]),
                ))
            } else {
                None
            }
        })
        .collect();
    p.base = base;
    // A file directive can follow callbacks, including ones with inferred parameters.
    p.game_entry = !header
        && source.contains("game")
        && p.tokens.windows(2).any(|t| {
            t[0].kind == K::At && t[1].kind == K::Ident && &source[t[1].span.clone()] == "game"
        });
    for t in &mut p.tokens {
        t.span = t.span.start + base..t.span.end + base;
    }
    for d in &mut p.diagnostics {
        d.span = d.span.start + base..d.span.end + base;
    }
    for d in &mut p.docs {
        d.span = d.span.start + base..d.span.end + base;
    }
    // 文件级开关必须是首个独立指令。空行和注释不改变函数属性的作用范围。
    let noarc_module = p.eat(K::At)
        && p.eat_contextual("noarc")
        && p.eat_contextual("module")
        && p.eat(K::Newline);
    if !noarc_module {
        p.pos = 0;
    }
    let mut items = Vec::new();
    let mut script = Vec::new();
    let mut game = None;
    while p.kind() != K::Eof {
        if p.at_game() {
            p.recover(|p| p.game_directive(&mut game));
            continue;
        }
        if let Some(Some(item)) = p.recover(|p| p.item(&mut script)) {
            items.push(item);
        }
    }
    if game.is_some() || std_references.iter().any(|(_, n)| n == "std.game") {
        game::expand(&mut p, game, &mut items, &mut script);
    }
    if let (Some(first), Some(last)) = (script.first(), script.last()) {
        // A conditional main and a script may be mutually exclusive. Only
        // diagnose unconditional conflicts here. Name resolution catches a
        // second active entry after the caller has applied its target flags.
        let explicit = items.iter().any(|item| {
            item.attrs.cfg.is_empty()
                && matches!(&item.kind, ItemKind::Function(f) if f.signature.name.text == "main")
        });
        if explicit && p.game_entry {
            p.diagnostics.push(Diagnostic {
                span: first.span.clone(),
                message: "游戏入口与 main 冲突 / @game conflicts with explicit main".into(),
                help: "请保留 @game 或 main 其中一个 / Keep @game or the explicit main function",
            });
        } else if let Some(conflict) = script.iter().find(|s| explicit && s.cfg.is_empty()) {
            p.diagnostics.push(Diagnostic {
                span: conflict.span.clone(),
                message: "脚本语句与显式入口冲突 / Top-level statements conflict with explicit main".into(),
                help: "把执行语句移入 main 或省略入口声明 / Move the statements inside main or omit the explicit entry point",
            });
        } else {
            let span = first.span.start..last.span.end;
            items.push(script_entry(script, span));
        }
    }
    p.sort_diagnostics();
    std_references.extend(p.implicit_references);
    std_references.sort_by_key(|(s, _)| s.start);
    let mut module = Module {
        noarc: noarc_module,
        std_modules: std_references.iter().map(|(_, n)| n.clone()).collect(),
        std_references,
        includes: p.includes,
        macros: p.macros,
        items,
        docs: p.docs,
        span: base..base + source.len(),
    };
    if noarc_module {
        module.apply_noarc();
    }
    ParseResult {
        module,
        diagnostics: p.diagnostics,
    }
}

// 仅入口签名是合成的，使用零宽区间，所有语句保留真实字节位置和行号。
fn script_entry(statements: Vec<Stmt>, span: Span) -> Item {
    let anchor = span.start..span.start;
    let signature = Signature {
        name: Name {
            text: "main".into(),
            span: anchor.clone(),
        },
        is_async: false,
        generics: vec![],
        params: vec![],
        result: None,
        bounds: vec![],
        span: anchor,
    };
    Item {
        attrs: Attributes::default(),
        public: false,
        kind: ItemKind::Function(Function {
            signature,
            body: Block {
                statements,
                span: span.clone(),
            },
            external: None,
            test: false,
            span: span.clone(),
        }),
        span,
    }
}

/// 需要单个错误的调用方可以直接与语义检查组合。
pub fn parse(source: &str) -> Result<Module, Diagnostic> {
    let parsed = parse_recovering(source);
    match parsed.diagnostics.into_iter().next() {
        Some(error) => Err(error),
        None => Ok(parsed.module),
    }
}

/// 解析一个完整表达式，拒绝未消费的后续输入。
pub fn parse_expression(source: &str) -> Result<Expr, Vec<Diagnostic>> {
    let mut p = Parser::new(source);
    let expression = p.value_list().and_then(|mut expr| {
        if !matches!(expr.kind, ExprKind::Comptime(_)) {
            p.expect(K::Newline)?;
        }
        p.expect(K::Eof)?;
        if !p.slides.get_mut().is_empty() {
            game::expand_expr(&mut expr, &p.slides);
        }
        Ok(expr)
    });
    match expression {
        Ok(expr) if p.diagnostics.is_empty() && p.slides.get_mut().is_empty() => return Ok(expr),
        Err(error) => p.diagnostics.push(error),
        _ => {}
    }
    p.sort_diagnostics();
    Err(p.diagnostics)
}

struct Parser<'a> {
    header: bool,
    game_entry: bool,
    slides: game::Slides,
    includes: Vec<Include>,
    macros: Vec<MacroDef>,
    implicit_references: Vec<(Span, String)>,
    base: usize,
    source: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    expr_height: usize,
    // Failed generic argument probes must survive rollback to indexing.
    // Depth matters because nested parse attempts share a recursion budget.
    failed_type_args: std::collections::BTreeSet<(usize, usize)>,
    diagnostics: Vec<Diagnostic>,
    docs: Vec<DocComment>,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        let mut lexed = velo_lexer::lex(source);
        let mut docs = Vec::new();
        lexed.tokens.retain_mut(|token| {
            // 缺失右括号时，词法器已在左括号处报告错误并恢复布局。
            // 在该处同步，避免再把同一个错误报到行末。
            if matches!(
                token.kind,
                K::LParen | K::LBracket | K::LBrace | K::InterpStart
            ) && lexed
                .diagnostics
                .binary_search_by_key(&token.span.start, |d| d.span.start)
                .is_ok()
            {
                token.kind = K::Invalid;
            }
            if token.kind != K::DocComment {
                return true;
            }
            let raw = &source[token.span.clone()];
            docs.push(DocComment {
                text: raw[3..].trim_start().to_owned(),
                span: token.span.clone(),
            });
            false
        });
        Self {
            header: false,
            game_entry: false,
            slides: Default::default(),
            includes: Vec::new(),
            macros: Vec::new(),
            implicit_references: Vec::new(),
            source,
            base: 0,
            tokens: lexed.tokens,
            pos: 0,
            depth: 0,
            expr_height: 0,
            failed_type_args: Default::default(),
            diagnostics: lexed.diagnostics,
            docs,
        }
    }

    fn sort_diagnostics(&mut self) {
        for span in self.slides.get_mut().values() {
            self.diagnostics.push(Diagnostic {
                span: span.clone(),
                message: "滑音只适用于 Synth / Pitch slide requires a Synth oscillator".into(),
                help: "用 Synth.square(freq: 440 -> 880) 指定起止频率 / Use a Synth waveform"
                    .into(),
            });
        }
        // 同一错误记号同时触发词法和语法错误时优先保留更精确的词法原因。
        self.diagnostics.sort_by_key(|d| d.span.start);
        self.diagnostics.dedup_by_key(|d| d.span.start);
    }

    fn note_prelude(&mut self, name: &Name) {
        if let Some(module) = implicit_module(&name.text) {
            self.implicit_references
                .push((name.span.clone(), module.to_owned()));
        }
    }

    fn current(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn kind(&self) -> K {
        self.current().kind
    }

    fn peek(&self, n: usize) -> K {
        self.tokens.get(self.pos + n).map_or(K::Eof, |t| t.kind)
    }

    fn text(&self) -> &'a str {
        let s = &self.current().span;
        &self.source[s.start - self.base..s.end - self.base]
    }

    fn bump(&mut self) -> Token {
        let token = self.current().clone();
        if token.kind != K::Eof {
            self.pos += 1;
        }
        token
    }

    fn eat(&mut self, k: K) -> bool {
        if k != self.kind() {
            return false;
        }
        self.bump();
        true
    }

    fn contextual(&self, word: &str) -> bool {
        self.kind() == K::Ident && self.text() == word
    }

    fn eat_contextual(&mut self, word: &str) -> bool {
        self.contextual(word) && self.eat(K::Ident)
    }

    fn span_from(&self, start: usize) -> Span {
        // 块和声明止于最后一个实记号，不能覆盖下一行的缩进和注释。
        let end = self.tokens[..self.pos]
            .iter()
            .rev()
            .find(|t| !matches!(t.kind, K::Newline | K::Dedent | K::Indent))
            .map_or(start, |t| t.span.end);
        start..start.max(end)
    }

    fn error(&self, message: &'static str, help: &'static str) -> Diagnostic {
        let mut span = self.current().span.clone();
        if self.kind() == K::Newline {
            span.end = span.start;
        }
        Diagnostic {
            span,
            message: message.into(),
            help,
        }
    }

    fn expect(&mut self, k: K) -> PResult<()> {
        if self.eat(k) {
            return Ok(());
        }
        let (message, help) = match k {
            K::Newline => (
                "语句末尾有多余内容 / Unexpected token after statement",
                "每行只写一条语句 / Put each statement on its own line",
            ),
            K::Indent => (
                "缺少缩进块 / Expected an indented block",
                "在下一行增加四个空格并写入块内容 / Indent the next line by four spaces and add a body",
            ),
            K::Dedent => (
                "代码块未结束 / Expected end of block",
                "对齐外层缩进 / Align with the enclosing block",
            ),
            K::Colon => (
                "缺少冒号 / Expected ':'",
                "在类型标注前或块头末尾添加 : / Add ':' before the type or after the block header",
            ),
            K::LParen => (
                "缺少左圆括号 / Expected '('",
                "在参数列表前添加 ( / Start the parameter list with '('",
            ),
            K::RParen => (
                "缺少右圆括号 / Expected ')'",
                "检查参数分隔符和结尾的 ) / Check commas and close the list with ')'",
            ),
            K::LBracket => (
                "缺少左方括号 / Expected '['",
                "用 [ 开始类型参数列表 / Start the type list with '['",
            ),
            K::RBracket => (
                "缺少右方括号 / Expected ']'",
                "检查列表并补上 ] / Check the list and add ']'",
            ),
            K::RBrace => (
                "缺少右花括号 / Expected '}'",
                "检查字典或推导式结尾的 } / Close the dictionary or comprehension with '}'",
            ),
            K::Comma => (
                "列表缺少分隔符 / Expected ','",
                "用逗号分隔相邻元素 / Separate list elements with a comma",
            ),
            K::Eq => (
                "缺少初始化表达式 / Expected '='",
                "添加 = 和初始值 / Add '=' and an initializer",
            ),
            K::Arrow => (
                "函数类型缺少返回类型 / Expected a return type",
                "添加 -> 和返回类型 / Add '->' and a return type",
            ),
            K::FatArrow => (
                "匿名函数缺少箭头 / Expected '=>'",
                "在形参后写 => 表达式 / Write '=>' followed by an expression",
            ),
            K::InterpEnd => (
                "插值表达式未结束 / Unfinished interpolation",
                "检查表达式并补上 } / Check the expression and add '}'",
            ),
            K::FEnd => (
                "插值字符串未结束 / Unterminated format string",
                "补全插值字符串的引号 / Close the format string",
            ),
            K::Keyword("fn") => (
                "缺少函数声明 / Expected 'fn'",
                "以 fn 开始方法签名 / Start the method signature with 'fn'",
            ),
            K::Keyword("in") => (
                "循环缺少 in / Expected 'in'",
                "使用 for 模式 in 表达式 / Write 'for pattern in expression'",
            ),
            K::Keyword("import") => (
                "缺少 import / Expected 'import'",
                "使用 from 模块 import 名称 / Write 'from module import name'",
            ),
            _ => (
                "此处有多余的记号 / Unexpected token",
                "检查相邻记号和分隔符 / Check adjacent tokens and separators",
            ),
        };
        Err(self.error(message, help))
    }

    fn name(&mut self) -> PResult<Name> {
        if self.kind() != K::Ident || self.text() == "_" {
            return Err(self.error(
                "此处需要标识符 / Expected an identifier",
                "使用普通名称，避开保留字和单独的下划线 / Choose a name other than a reserved word or '_'",
            ));
        }
        Ok(self.take_name())
    }

    fn member_name(&mut self) -> PResult<Name> {
        if self.kind() == K::Keyword("spawn") {
            Ok(self.take_name())
        } else {
            self.name()
        }
    }

    // 仅在已确定当前位置为名称或 self、Self、super 时调用。
    fn take_name(&mut self) -> Name {
        Name {
            text: self.text().to_owned(),
            span: self.bump().span,
        }
    }

    // 用源代码标识符中不允许出现的 $ 表示内建的元组类型或模式构造器。
    fn tuple_path(arity: usize, span: Span) -> Path {
        vec![Name {
            text: format!("$Tuple{arity}"),
            span,
        }]
    }

    fn path(&mut self) -> PResult<Path> {
        let first = if self.kind() == K::Keyword("super") {
            self.take_name()
        } else {
            self.name()?
        };
        let mut path = vec![first];
        while self.eat(K::Dot) {
            path.push(self.name()?);
        }
        Ok(path)
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        if self.depth >= 48 {
            return Err(self.error(
                "语法嵌套过深 / Nesting limit exceeded",
                "将复杂结构拆分为较小的部分 / Split the construct into smaller parts",
            ));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    /// 同步到下一条同级语句。已跨越行尾时不能吃掉下一行；
    /// 若坏掉的是块头，其整个缩进块都属于这一项。
    fn recover<T>(&mut self, parse: impl FnOnce(&mut Self) -> PResult<T>) -> Option<T> {
        let before = self.pos;
        match parse(self) {
            Ok(node) => Some(node),
            Err(error) => {
                self.diagnostics.push(error);
                if self.pos == before
                    || !matches!(self.tokens[self.pos - 1].kind, K::Newline | K::Dedent)
                {
                    while !matches!(self.kind(), K::Eof | K::Newline | K::Indent | K::Dedent) {
                        self.bump();
                    }
                    self.eat(K::Newline);
                }
                if self.eat(K::Indent) {
                    let mut level = 1;
                    while level > 0 && self.kind() != K::Eof {
                        match self.bump().kind {
                            K::Indent => level += 1,
                            K::Dedent => level -= 1,
                            _ => {}
                        }
                    }
                }
                if self.pos == before {
                    self.bump();
                }
                None
            }
        }
    }

    fn list<T>(
        &mut self,
        close: K,
        allow_empty: bool,
        mut item: impl FnMut(&mut Self) -> PResult<T>,
    ) -> PResult<Vec<T>> {
        let mut items = Vec::new();
        if allow_empty && self.eat(close) {
            return Ok(items);
        }
        loop {
            items.push(item(self)?);
            if self.eat(close) {
                return Ok(items);
            }
            if matches!(
                self.kind(),
                K::Eof | K::Newline | K::RParen | K::RBracket | K::RBrace
            ) {
                self.expect(close)?;
            }
            self.expect(K::Comma)?;
        }
    }

    fn suite<T>(&mut self, parse: fn(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        self.expect(K::Colon)?;
        self.expect(K::Newline)?;
        self.nested(|p| {
            p.expect(K::Indent)?;
            let mut nodes = Vec::new();
            while !matches!(p.kind(), K::Dedent | K::Eof) {
                if let Some(node) = p.recover(parse) {
                    nodes.push(node);
                }
            }
            p.expect(K::Dedent)?;
            Ok(nodes)
        })
    }
}

#[cfg(test)]
mod tests;
