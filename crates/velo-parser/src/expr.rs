//! Pratt 绑定强度见规范 §5。分组、下标、调用与管道在 AST 中保留原有结构。

use super::*;

#[cfg(test)]
mod tests;

const NOT: u8 = 3;
const COMPARE: u8 = 4;
const RANGE: u8 = 5;
const PREFIX: u8 = 8;

fn infix(kind: K) -> Option<(BinaryOp, u8)> {
    use BinaryOp::*;
    Some(match kind {
        K::Keyword("or") => (Or, 1),
        K::Keyword("and") => (And, 2),
        K::EqEq => (Eq, COMPARE),
        K::Ne => (Ne, COMPARE),
        K::Lt => (Lt, COMPARE),
        K::Le => (Le, COMPARE),
        K::Gt => (Gt, COMPARE),
        K::Ge => (Ge, COMPARE),
        K::Keyword("is") => (Is, COMPARE),
        K::Plus => (Add, 6),
        K::Minus => (Sub, 6),
        K::Star => (Mul, 7),
        K::Slash => (Div, 7),
        K::Percent => (Rem, 7),
        _ => return None,
    })
}

impl Parser<'_> {
    pub(super) fn expr(&mut self) -> PResult<Expr> {
        self.pratt(0)
    }

    /// 仅在赋值右侧、return 和独立表达式入口允许无括号的元组。
    pub(super) fn value_list(&mut self) -> PResult<Expr> {
        self.expr_height = 0;
        if self.starts_comptime_block() {
            return self.comptime_expr();
        }
        let first = self.expr()?;
        if self.kind() != K::Comma {
            return Ok(first);
        }
        let start = first.span.start;
        let mut values = vec![first];
        while self.eat(K::Comma) {
            values.push(self.expr()?);
        }
        self.expr_node(start, ExprKind::Tuple(values))
    }

    fn pratt(&mut self, min_bp: u8) -> PResult<Expr> {
        // 每个操作数独立计算树高。兄弟节点（包括实参列表）只取最大值。
        let siblings = std::mem::take(&mut self.expr_height);
        let result = self.nested(|p| p.pratt_inner(min_bp));
        self.expr_height = siblings.max(self.expr_height);
        result
    }

    // 迭代解析的后缀与左结合运算也会加深树，限制组合后的高度以保证安全析构。
    fn expr_node(&mut self, start: usize, kind: ExprKind) -> PResult<Expr> {
        self.expr_height += 1;
        if self.expr_height > MAX_EXPR_HEIGHT {
            return Err(Diagnostic {
                span: self.tokens[self.pos - 1].span.clone(),
                message: "表达式树过深 / Expression tree too deep".into(),
                help: "将部分结果保存到局部变量 / Split the expression into local bindings",
            });
        }
        Ok(Expr {
            kind,
            span: self.span_from(start),
        })
    }

    fn pratt_inner(&mut self, min_bp: u8) -> PResult<Expr> {
        if min_bp == 0 && self.starts_lambda() {
            return self.lambda_expr();
        }
        let start = self.current().span.start;
        let mut left = self.prefix_expr(min_bp)?;
        loop {
            if min_bp <= RANGE && matches!(self.kind(), K::DotDot | K::DotDotEq) {
                if matches!(left.kind, ExprKind::Range { .. }) {
                    return Err(self.error(
                        "区间运算不能串联 / Chained ranges are not allowed",
                        "用 a..b 或 a..=b 指定区间 / Use one range such as a..b or a..=b",
                    ));
                }
                let inclusive = self.bump().kind == K::DotDotEq;
                let end = Box::new(self.pratt(RANGE + 1)?);
                left = self.expr_node(
                    start,
                    ExprKind::Range {
                        start: Box::new(left),
                        end,
                        inclusive,
                    },
                )?;
                continue;
            }
            // Infix @ has the same binding power as * and /. Reuse the
            // static method machinery so both operands are evaluated once.
            // Prefix @ is still parsed by the declaration parser.
            if self.kind() == K::At && min_bp <= 7 {
                let span = self.bump().span;
                let callee = self.expr_node(
                    start,
                    ExprKind::Member {
                        object: Box::new(left),
                        field: Name {
                            text: "__matmul__".into(),
                            span,
                        },
                    },
                )?;
                let value = self.pratt(8)?;
                left = self.expr_node(
                    start,
                    ExprKind::Call {
                        callee: Box::new(callee),
                        type_args: vec![],
                        args: vec![Argument {
                            name: None,
                            mode: Borrow::Value,
                            span: value.span.clone(),
                            value,
                        }],
                    },
                )?;
                continue;
            }
            if min_bp <= COMPARE && self.comparison_op().is_some() {
                left = self.comparison(left)?;
                continue;
            }
            let Some((op, bp)) = infix(self.kind()) else {
                break;
            };
            if bp < min_bp {
                break;
            }
            self.bump();
            let right = self.pratt(bp + 1)?;
            left = self.expr_node(
                start,
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            )?;
        }
        // Lower precedence than boolean operators, higher than a pipeline.
        if min_bp <= 1 && self.eat(K::Coalesce) {
            let right = self.pratt(1)?;
            left = self.expr_node(
                start,
                ExprKind::Coalesce {
                    left: Box::new(left),
                    right: Box::new(right),
                },
            )?;
        }
        // 管道右端必须是路径和可选调用，不能将任意表达式当作阶段。
        while min_bp == 0 && self.eat(K::Pipe) {
            let stage = self.pipe_stage()?;
            left = self.expr_node(
                start,
                ExprKind::Pipe {
                    input: Box::new(left),
                    stage: Box::new(stage),
                },
            )?;
        }
        Ok(left)
    }

    fn comparison_op(&self) -> Option<CompareOp> {
        match self.kind() {
            K::Keyword("in") => Some(CompareOp::In),
            K::Keyword("not") if self.peek(1) == K::Keyword("in") => Some(CompareOp::NotIn),
            kind => match infix(kind) {
                Some((op, COMPARE)) => Some(CompareOp::Binary(op)),
                _ => None,
            },
        }
    }

    fn comparison(&mut self, left: Expr) -> PResult<Expr> {
        let start = left.span.start;
        let mut operands = vec![left];
        let mut operators = Vec::new();
        while let Some(op) = self.comparison_op() {
            self.bump();
            if op == CompareOp::NotIn {
                self.bump();
            }
            operators.push(op);
            operands.push(self.pratt(COMPARE + 1)?);
        }
        if let [CompareOp::Binary(op)] = operators.as_slice() {
            let right = operands.pop().unwrap();
            return self.expr_node(
                start,
                ExprKind::Binary {
                    op: *op,
                    left: Box::new(operands.pop().unwrap()),
                    right: Box::new(right),
                },
            );
        }
        self.expr_node(
            start,
            ExprKind::Comparison {
                operands,
                operators,
            },
        )
    }

    fn prefix_expr(&mut self, min_bp: u8) -> PResult<Expr> {
        use UnaryOp::*;
        if self.kind() == K::Keyword("ref") {
            let start = self.current().span.start;
            let op = if self.borrow() == Borrow::RefMut {
                RefMut
            } else {
                Ref
            };
            let operand = Box::new(self.pratt(PREFIX)?);
            return self.expr_node(start, ExprKind::Unary { op, operand });
        }
        let op = match self.kind() {
            K::Plus => Plus,
            K::Minus => Minus,
            K::Keyword("not") if min_bp <= NOT => Not,
            K::Keyword("await") => Await,
            K::Keyword("spawn") if self.peek(1) != K::LParen && self.peek(1) != K::LBracket => {
                Spawn
            }
            K::Keyword("move") => Move,
            _ => return self.postfix_expr(),
        };
        let start = self.bump().span.start;
        let operand = match op {
            Move => {
                let name = self.name()?;
                self.expr_node(name.span.start, ExprKind::Name(name))?
            }
            Not => self.pratt(NOT)?,
            _ => self.pratt(PREFIX)?,
        };
        self.expr_node(
            start,
            ExprKind::Unary {
                op,
                operand: Box::new(operand),
            },
        )
    }

    fn postfix_expr(&mut self) -> PResult<Expr> {
        let start = self.current().span.start;
        let mut expr = self.primary()?;
        if self.kind() == K::Bang {
            let ExprKind::Name(name) = &mut expr.kind else {
                return Err(self.error(
                    "宏调用需要宏名 / Expected a macro name",
                    "使用 name!(...) 调用宏 / Use name!(...)",
                ));
            };
            name.text.push('!');
            name.span.end = self.bump().span.end;
            expr.span.end = name.span.end;
        }
        while matches!(self.kind(), K::Dot | K::LParen | K::LBracket | K::Question) {
            let object = Box::new(expr);
            let kind = match self.kind() {
                K::Dot => {
                    self.bump();
                    ExprKind::Member {
                        object,
                        field: self.member_name()?,
                    }
                }
                // Preserve the existing propagation + method-call syntax
                // (e.g. doc.get("name")?.as_string()).
                K::Question
                    if self.peek(1) == K::Dot
                        && self.peek(3) != K::LParen
                        && !(self.peek(3) == K::LBracket
                            && self.followed_by(3, K::LBracket, K::RBracket, K::LParen))
                        && self.current().span.end == self.tokens[self.pos + 1].span.start =>
                {
                    self.bump();
                    self.bump();
                    ExprKind::OptionalField {
                        object,
                        field: self.member_name()?,
                    }
                }
                K::Question => {
                    self.bump();
                    ExprKind::Propagate(object)
                }
                K::LBracket => self.bracket_expr(object)?,
                _ => ExprKind::Call {
                    args: self.arguments(game::oscillator(&object))?,
                    callee: object,
                    type_args: Vec::new(),
                },
            };
            expr = self.expr_node(start, kind)?;
        }
        Ok(expr)
    }

    fn followed_by(&self, offset: usize, open: K, close: K, next: K) -> bool {
        let mut depth = 0;
        for (i, token) in self.tokens[self.pos + offset..].iter().enumerate() {
            match token.kind {
                k if k == open => depth += 1,
                k if k == close && depth == 1 => return self.peek(offset + i + 1) == next,
                k if k == close => depth -= 1,
                K::Newline | K::Eof => break,
                _ => (),
            }
        }
        false
    }

    fn bracket_expr(&mut self, object: Box<Expr>) -> PResult<ExprKind> {
        // 仅当完整类型列表后紧跟调用时保留类型实参。a[i](x) 的候选待名字解析，
        // 强制下标调用 (a[i])(x) 则一定包含独立的 Group 和 Index。
        let checkpoint = self.pos;
        let height = self.expr_height;
        let errors = self.diagnostics.len();
        let references = self.implicit_references.len();
        // A failed inner candidate invalidates each surrounding probe. Without
        // remembering failures, f[f[...1+]()]() parses the same tail 2^n times.
        let probe = (checkpoint, self.depth);
        if !self.failed_type_args.contains(&probe)
            && self.followed_by(0, K::LBracket, K::RBracket, K::LParen)
        {
            if let Ok(type_args) = self.type_args() {
                // 保留既有 a[i+1](x) 的下标树。若 a 解析为泛型函数，
                // 语义分析器将该下标重新解释为常量实参。
                if matches!(object.kind, ExprKind::Name(_)) {
                    if let [
                        Type {
                            kind: TypeKind::Const(index),
                            ..
                        },
                    ] = type_args.as_slice()
                    {
                        if matches!(index.kind, ExprKind::Binary { .. }) {
                            return Ok(ExprKind::Index {
                                object,
                                index: index.clone(),
                            });
                        }
                    }
                }
                return Ok(ExprKind::Call {
                    callee: object,
                    type_args,
                    args: self.arguments(false)?,
                });
            }
            self.failed_type_args.insert(probe);
        }
        self.pos = checkpoint;
        self.expr_height = height;
        self.diagnostics.truncate(errors);
        self.implicit_references.truncate(references);
        self.expect(K::LBracket)?;
        let start = if self.eat(K::Colon) {
            None
        } else {
            let index = Box::new(self.expr()?);
            if !self.eat(K::Colon) {
                self.expect(K::RBracket)?;
                return Ok(ExprKind::Index { object, index });
            }
            Some(index)
        };
        let end = if self.kind() == K::RBracket {
            None
        } else {
            Some(Box::new(self.expr()?))
        };
        self.expect(K::RBracket)?;
        Ok(ExprKind::Slice { object, start, end })
    }

    fn primary(&mut self) -> PResult<Expr> {
        let start = self.current().span.start;
        let kind = match self.kind() {
            K::Ident | K::Keyword("spawn") => {
                let name = self.member_name()?;
                self.note_prelude(&name);
                ExprKind::Name(name)
            }
            K::Keyword("self" | "super") => {
                let name = self.take_name();
                if name.text == "super" && self.kind() != K::Dot {
                    return Err(self.error(
                        "super 后缺少成员 / Missing member after super",
                        "补全父模块路径，如 super.name / Supply a path such as super.name",
                    ));
                }
                ExprKind::Name(name)
            }
            K::LParen => {
                self.bump();
                if self.eat(K::RParen) {
                    ExprKind::Literal(Literal::Unit)
                } else {
                    let first = self.expr()?;
                    if self.eat(K::RParen) {
                        ExprKind::Group(Box::new(first))
                    } else {
                        self.expect(K::Comma)?;
                        let mut values = vec![first, self.expr()?];
                        while self.eat(K::Comma) {
                            values.push(self.expr()?);
                        }
                        self.expect(K::RParen)?;
                        ExprKind::Tuple(values)
                    }
                }
            }
            K::LBracket => self.vector()?,
            K::LBrace => self.dictionary()?,
            K::FStart => self.interpolation()?,
            _ => ExprKind::Literal(self.literal()?),
        };
        self.expr_node(start, kind)
    }

    fn vector(&mut self) -> PResult<ExprKind> {
        self.expect(K::LBracket)?;
        let mut values = Vec::new();
        if !self.eat(K::RBracket) {
            let first = self.expr()?;
            if self.eat(K::Keyword("for")) {
                return self.comprehension(None, first, K::RBracket);
            }
            values.push(first);
            while self.eat(K::Comma) {
                values.push(self.expr()?);
            }
            self.expect(K::RBracket)?;
        }
        Ok(ExprKind::Vector(values))
    }

    fn dictionary(&mut self) -> PResult<ExprKind> {
        self.expect(K::LBrace)?;
        let mut entries = Vec::new();
        if !self.eat(K::RBrace) {
            loop {
                let key = self.expr()?;
                self.expect(K::Colon)?;
                let value = self.expr()?;
                if entries.is_empty() && self.eat(K::Keyword("for")) {
                    return self.comprehension(Some(Box::new(key)), value, K::RBrace);
                }
                entries.push((key, value));
                if !self.eat(K::Comma) {
                    break;
                }
            }
            self.expect(K::RBrace)?;
        }
        Ok(ExprKind::Dictionary(entries))
    }

    fn comprehension(
        &mut self,
        key: Option<Box<Expr>>,
        value: Expr,
        close: K,
    ) -> PResult<ExprKind> {
        let pattern = self.iteration_pattern()?;
        self.expect(K::Keyword("in"))?;
        let iterable = Box::new(self.expr()?);
        let filter = self
            .eat(K::Keyword("if"))
            .then(|| self.expr().map(Box::new))
            .transpose()?;
        self.expect(close)?;
        Ok(ExprKind::Comprehension {
            key,
            value: Box::new(value),
            pattern,
            iterable,
            filter,
        })
    }

    pub(super) fn literal(&mut self) -> PResult<Literal> {
        let literal = match self.kind() {
            K::Integer => Literal::Integer(self.text().to_owned()),
            K::Float => Literal::Float(self.text().to_owned()),
            K::Char => {
                let ch = self
                    .current()
                    .value
                    .as_deref()
                    .and_then(|s| s.chars().next());
                Literal::Char(ch.ok_or_else(|| {
                    self.error(
                        "字符字面量为空 / Empty character literal",
                        "单引号内须有一个字符 / Include one character between the quotes",
                    )
                })?)
            }
            K::String | K::RawString | K::MultilineString => {
                return Ok(Literal::String(self.bump().value.unwrap_or_default()));
            }
            K::Keyword("true") => Literal::Bool(true),
            K::Keyword("false") => Literal::Bool(false),
            K::Keyword("none") => Literal::None,
            _ => {
                return Err(self.error(
                    "缺少表达式或模式 / Expected expression or pattern",
                    "补上字面量或标识符 / Provide a literal or identifier here",
                ));
            }
        };
        self.bump();
        Ok(literal)
    }

    fn interpolation(&mut self) -> PResult<ExprKind> {
        self.bump();
        let mut parts = Vec::new();
        while matches!(self.kind(), K::FText | K::InterpStart) {
            let token = self.bump();
            if token.kind == K::FText {
                parts.push(StringPart::Text(
                    token.value.unwrap_or_default(),
                    token.span,
                ));
            } else {
                parts.push(StringPart::Expr(self.expr()?));
                self.expect(K::InterpEnd)?;
            }
        }
        self.expect(K::FEnd)?;
        Ok(ExprKind::Interpolated(parts))
    }

    fn arguments(&mut self, oscillator: bool) -> PResult<Vec<Argument>> {
        self.expect(K::LParen)?;
        let mut slide = None;
        let mut count = 0;
        let mut args = self.list(K::RParen, true, |p| {
            let start = p.current().span.start;
            let name = if p.kind() == K::Ident && matches!(p.peek(1), K::Colon | K::Eq) {
                let name = p.name()?;
                p.bump();
                Some(name)
            } else {
                None
            };
            let mode = p.borrow();
            let value = p.expr()?;
            let arg = Argument {
                name,
                mode,
                value,
                span: p.span_from(start),
            };
            count += 1;
            if oscillator
                && mode == Borrow::Value
                && p.kind() == K::Arrow
                && arg.name.as_ref().is_some_and(|n| n.text == "freq")
            {
                if slide.is_some() {
                    return Err(p.error(
                        "重复滑音 / Duplicate pitch slide",
                        "只指定一次频率 / Specify freq once",
                    ));
                }
                let arrow = p.bump().span;
                let value = p.expr()?;
                slide = Some((
                    count,
                    Argument {
                        span: arrow.start..value.span.end,
                        name: Some(Name {
                            text: "to".into(),
                            span: arrow,
                        }),
                        mode: Borrow::Value,
                        value,
                    },
                ));
            }
            Ok(arg)
        })?;
        if let Some((index, to)) = slide {
            let arrow = &to.name.as_ref().unwrap().span;
            self.slides.get_mut().insert(arrow.start, arrow.clone());
            args.insert(index, to);
        }
        Ok(args)
    }

    fn starts_lambda(&self) -> bool {
        let offset = usize::from(self.kind() == K::Keyword("move"));
        match self.peek(offset) {
            K::Keyword("lambda") => true,
            K::Ident => self.peek(offset + 1) == K::FatArrow,
            K::LParen => self.followed_by(offset, K::LParen, K::RParen, K::FatArrow),
            _ => false,
        }
    }

    fn lambda_expr(&mut self) -> PResult<Expr> {
        let start = self.current().span.start;
        let moved = self.eat(K::Keyword("move"));
        let params = if !self.eat(K::Keyword("lambda")) && self.kind() == K::Ident {
            let name = self.name()?;
            vec![LambdaParam {
                span: name.span.clone(),
                name,
                ty: None,
            }]
        } else {
            self.expect(K::LParen)?;
            self.list(K::RParen, true, |p| {
                let start = p.current().span.start;
                let name = p.name()?;
                let ty = if p.eat(K::Colon) { Some(p.ty()?) } else { None };
                Ok(LambdaParam {
                    name,
                    ty,
                    span: p.span_from(start),
                })
            })?
        };
        self.expect(K::FatArrow)?;
        let body = self.expr()?;
        self.expr_node(
            start,
            ExprKind::Lambda {
                moved,
                params,
                body: Box::new(body),
            },
        )
    }

    fn pipe_stage(&mut self) -> PResult<Stage> {
        let start = self.current().span.start;
        let path = self.path()?;
        self.note_prelude(&path[0]);
        let type_args = if self.kind() == K::LBracket {
            self.type_args()?
        } else {
            Vec::new()
        };
        let args = if self.kind() == K::LParen {
            self.arguments(false)?
        } else {
            Vec::new()
        };
        let propagate = self.eat(K::Question);
        Ok(Stage {
            path,
            type_args,
            args,
            propagate,
            span: self.span_from(start),
        })
    }
}
