//! 块结构、简单语句和模式。
use super::*;

impl Parser<'_> {
    pub(super) fn starts_comptime_block(&self) -> bool {
        self.contextual("comptime") && self.peek(1) == K::Colon
    }

    pub(super) fn comptime_expr(&mut self) -> PResult<Expr> {
        let start = self.bump().span.start;
        let body = self.block()?;
        Ok(Expr {
            span: self.span_from(start),
            kind: ExprKind::Comptime(body),
        })
    }

    pub(super) fn block(&mut self) -> PResult<Block> {
        let start = self.current().span.start;
        let statements = self.suite(Self::statement)?;
        Ok(Block {
            statements,
            span: self.span_from(start),
        })
    }

    fn statement(&mut self) -> PResult<Stmt> {
        let start = self.current().span.start;
        let mut likely = None;
        let cfg = self.conditions(Some(&mut likely))?;
        self.statement_body(start, cfg, likely)
    }

    pub(super) fn statement_body(
        &mut self,
        start: usize,
        cfg: Vec<Cfg>,
        likely: Option<bool>,
    ) -> PResult<Stmt> {
        if likely.is_some() && !matches!(self.kind(), K::Keyword("if" | "while")) {
            return Err(self.error(
                "分支提示缺少条件 / Expected a conditional branch",
                "在 @likely 或 @unlikely 之后使用 if 或 while / Annotate an if or while condition",
            ));
        }
        let kind = match self.kind() {
            _ if self.starts_comptime_block() => StmtKind::Expr(self.comptime_expr()?),
            K::Ident if self.contextual("region") && matches!(self.peek(1), K::Ident | K::Colon) => {
                self.bump();
                let name = self.name()?;
                let body = self.block()?;
                StmtKind::Region { name, body }
            }
            K::Keyword("fn") => StmtKind::LocalFunction(Box::new(self.function(false,None)?)),
            K::Ident if self.contextual("async") && self.peek(1) == K::Keyword("fn") =>
                StmtKind::LocalFunction(Box::new(self.function(false,None)?)),
            K::Keyword("if") => {
                self.bump();
                let mut branches = vec![(self.expr()?, self.block()?)];
                while self.eat(K::Keyword("elif")) {
                    branches.push((self.expr()?, self.block()?));
                }
                let otherwise = self.eat(K::Keyword("else")).then(|| self.block()).transpose()?;
                StmtKind::If { branches, otherwise }
            }
            K::Keyword("for") => {
                self.bump();
                let pattern = self.iteration_pattern()?;
                self.expect(K::Keyword("in"))?;
                let iterable = self.expr()?;
                let body = self.block()?;
                StmtKind::For { pattern, iterable, body }
            }
            K::Keyword("while") => {
                self.bump();
                StmtKind::While { condition: self.expr()?, body: self.block()? }
            }
            K::Keyword("loop") => {
                self.bump();
                StmtKind::Loop(self.block()?)
            }
            K::Keyword("defer") => {
                self.bump();
                StmtKind::Defer(self.block()?)
            }
            K::Keyword("unsafe") => {
                self.bump();
                StmtKind::Unsafe(self.block()?)
            }
            K::Keyword("match") => {
                self.bump();
                let value = self.expr()?;
                let arms = self.suite(Self::arm)?;
                StmtKind::Match { value, arms }
            }
            K::Keyword("try") => {
                self.bump();
                let body = self.block()?;
                if !self.contextual("catch") {
                    return Err(self.error("try 后需要 catch 分支 / Missing catch after try",
                        "在与 try 对齐处添加 catch err: / Add 'catch err:' aligned with try"));
                }
                let mut handlers = Vec::new();
                // 已有处理器后，catch 也可以是下一条语句中的变量或函数名。
                while self.contextual("catch") && (handlers.is_empty() || !matches!(
                    self.peek(1), K::LParen | K::Eq | K::Dot | K::LBracket | K::Newline | K::Question | K::Pipe
                )) {
                    if let Some(handler) = self.recover(Self::handler) {
                        handlers.push(handler);
                    }
                }
                StmtKind::Try { body, handlers }
            }
            K::Indent => return Err(self.error("意外的缩进 / Unexpected indentation",
                "对齐前一条语句或检查块头的冒号 / Align with the previous statement or check the block header")),
            _ => {
                let simple = self.simple()?;
                // 缩进块已经消费了尾部换行与 DEDENT。
                if !matches!(&simple,
                    StmtKind::Binding { value, .. } | StmtKind::Assign { value, .. }
                    | StmtKind::Return(Some(value))
                    if matches!(value.kind, ExprKind::Comptime(_))
                ) {
                    self.expect(K::Newline)?;
                }
                simple
            }
        };
        Ok(Stmt {
            likely,
            cfg,
            kind,
            span: self.span_from(start),
        })
    }

    fn simple(&mut self) -> PResult<StmtKind> {
        Ok(match self.kind() {
            K::Keyword("let" | "var") => {
                let mutable = self.bump().kind == K::Keyword("var");
                if self.kind() == K::LParen || self.peek(1) == K::Comma {
                    let parens = self.eat(K::LParen);
                    let mut targets = vec![self.binding_target()?];
                    self.expect(K::Comma)?;
                    targets.push(self.binding_target()?);
                    while self.eat(K::Comma) {
                        targets.push(self.binding_target()?);
                    }
                    if parens {
                        self.expect(K::RParen)?;
                    }
                    self.expect(K::Eq)?;
                    return Ok(StmtKind::Multi {
                        mutable: Some(mutable),
                        targets,
                        value: self.value_list()?,
                    });
                }
                let name = self.name()?;
                let ty = self.eat(K::Colon).then(|| self.ty()).transpose()?;
                self.expect(K::Eq)?;
                let value = self.value_list()?;
                StmtKind::Binding {
                    mutable,
                    name,
                    ty,
                    value,
                }
            }
            K::Keyword("return") => {
                self.bump();
                let value = (self.kind() != K::Newline)
                    .then(|| self.value_list())
                    .transpose()?;
                StmtKind::Return(value)
            }
            K::Keyword("break") => {
                self.bump();
                StmtKind::Break
            }
            K::Keyword("continue") => {
                self.bump();
                StmtKind::Continue
            }
            K::Keyword("yield") => {
                self.bump();
                StmtKind::Yield(self.expr()?)
            }
            K::Keyword("raise") => {
                self.bump();
                StmtKind::Raise(self.expr()?)
            }
            _ => self.assignment_or_expr()?,
        })
    }

    fn binding_target(&mut self) -> PResult<Expr> {
        let name = if self.contextual("_") {
            self.take_name()
        } else {
            self.name()?
        };
        Ok(Expr {
            span: name.span.clone(),
            kind: ExprKind::Name(name),
        })
    }

    fn assignment_or_expr(&mut self) -> PResult<StmtKind> {
        // 括号内的 _ 仅在解包目标中合法，不能让 (_, x) 作为普通元组值通过。
        let wrapped = self.parenthesized_targets();
        if wrapped {
            self.bump();
        }
        let first = if self.contextual("_") && self.peek(1) == K::Comma {
            self.binding_target()?
        } else {
            self.expr()?
        };
        if self.kind() == K::Comma {
            let mut targets = vec![first];
            while self.eat(K::Comma) {
                targets.push(if self.contextual("_") {
                    self.binding_target()?
                } else {
                    self.expr()?
                });
            }
            if wrapped {
                self.expect(K::RParen)?;
            }
            self.expect(K::Eq)?;
            return self.parallel_assignment(targets);
        }
        if !self.eat(K::Eq) {
            return Ok(StmtKind::Expr(first));
        }
        Self::check_target(&first)?;
        Ok(StmtKind::Assign {
            target: first,
            value: self.value_list()?,
        })
    }

    fn parenthesized_targets(&self) -> bool {
        if self.kind() != K::LParen {
            return false;
        }
        let mut depth = 0;
        let mut comma = false;
        for (i, token) in self.tokens[self.pos..].iter().enumerate() {
            match token.kind {
                K::LParen | K::LBracket | K::LBrace => depth += 1,
                K::RParen if depth == 1 => return comma && self.peek(i + 1) == K::Eq,
                K::RParen | K::RBracket | K::RBrace if depth > 1 => depth -= 1,
                K::Comma if depth == 1 => comma = true,
                K::Newline | K::Eof => break,
                _ => {}
            }
        }
        false
    }

    fn parallel_assignment(&mut self, targets: Vec<Expr>) -> PResult<StmtKind> {
        for target in &targets {
            Self::check_target(target)?;
        }
        Ok(StmtKind::Multi {
            mutable: None,
            targets,
            value: self.value_list()?,
        })
    }

    fn check_target(target: &Expr) -> PResult<()> {
        let mut place = target;
        while let ExprKind::Group(inner) = &place.kind {
            place = inner;
        }
        if matches!(
            place.kind,
            ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Index { .. }
        ) {
            return Ok(());
        }
        Err(Diagnostic {
            span: target.span.clone(),
            message: "无效的赋值目标 / Invalid assignment target".into(),
            help: "请对变量、字段或索引赋值 / Assign to a variable, field or index",
        })
    }

    pub(super) fn iteration_pattern(&mut self) -> PResult<Pattern> {
        let first = self.pattern()?;
        if self.kind() != K::Comma {
            return Ok(first);
        }
        let start = first.span.start;
        let mut fields = vec![first];
        while self.eat(K::Comma) {
            fields.push(self.pattern()?);
        }
        let span = self.span_from(start);
        let path = Self::tuple_path(fields.len(), span.clone());
        Ok(Pattern {
            kind: PatternKind::Constructor { path, fields },
            span,
        })
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        self.nested(|p| {
            let start = p.current().span.start;
            let kind = match p.kind() {
                K::LParen => {
                    p.bump();
                    let fields = p.list(K::RParen, false, Self::pattern)?;
                    if fields.len() == 1 {
                        return Err(p.error(
                            "解包模式至少需要两个元素 / A tuple pattern needs two or more elements",
                            "用 (k, v) 解包，单个变量可省略括号 / Use (k, v) or a bare variable",
                        ));
                    }
                    let path = Self::tuple_path(fields.len(), p.span_from(start));
                    PatternKind::Constructor { path, fields }
                }
                K::Ident if p.text() == "_" => {
                    p.bump();
                    PatternKind::Wildcard
                }
                K::Ident | K::Keyword("super") => {
                    let mut path = p.path()?;
                    if p.eat(K::LParen) {
                        let fields = p.list(K::RParen, false, Self::pattern)?;
                        PatternKind::Constructor { path, fields }
                    } else if path.len() > 1 {
                        PatternKind::Constructor {
                            path,
                            fields: Vec::new(),
                        }
                    } else if path[0].text == "super" {
                        return Err(p.error(
                            "父模块路径不完整 / Incomplete super path",
                            "在 super 后补上变体路径 / Add a variant path after super",
                        ));
                    } else {
                        PatternKind::Binding(path.remove(0))
                    }
                }
                _ => PatternKind::Literal(p.literal()?),
            };
            Ok(Pattern {
                kind,
                span: p.span_from(start),
            })
        })
    }

    fn arm(&mut self) -> PResult<MatchArm> {
        let start = self.current().span.start;
        if !self.eat_contextual("case") {
            return Err(self.error(
                "匹配分支缺少 case / Expected case",
                "每个分支以 case 模式: 开头 / Begin each arm with 'case pattern:'",
            ));
        }
        let pattern = self.pattern()?;
        let guard = self
            .eat(K::Keyword("if"))
            .then(|| self.expr())
            .transpose()?;
        let body = self.block()?;
        Ok(MatchArm {
            pattern,
            guard,
            body,
            span: self.span_from(start),
        })
    }

    fn handler(&mut self) -> PResult<Handler> {
        let start = self.bump().span.start;
        let pattern = self.pattern()?;
        let body = self.block()?;
        Ok(Handler {
            pattern,
            body,
            span: self.span_from(start),
        })
    }
}
