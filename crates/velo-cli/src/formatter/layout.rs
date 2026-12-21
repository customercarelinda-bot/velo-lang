//! 用 AST 标出仅靠相邻记号无法判定的排版位置。所有键都是原文的字节偏移。
use std::collections::{HashMap, HashSet};

use velo_ast::{Block, Expr, ExprKind, Function, ItemKind, Module, Signature, StmtKind, UnaryOp};
use velo_lexer::TokenKind as K;

#[derive(Default)]
pub(super) struct Layout {
    pub(super) blank_before: HashMap<usize, bool>,
    pub(super) interpolations: HashMap<usize, usize>,
    prefix_operand: HashSet<usize>,
    matmul_rhs: HashSet<usize>,
    expr_open: HashSet<usize>,
}

impl Layout {
    pub(super) fn new(module: &Module) -> Self {
        let mut layout = Self::default();
        // 连续的导入或简单声明各自成组。函数、类型定义和方法之间空一行。
        #[derive(PartialEq)]
        enum Group {
            Module,
            Imports,
            Globals,
            Definition,
        }
        let mut declarations = Vec::new();
        for include in &module.includes {
            declarations.push((include.span.start, Group::Imports));
        }
        for m in &module.macros {
            match &m.body {
                velo_ast::MacroBody::Expr(expr) => layout.expr(expr),
                velo_ast::MacroBody::Block(block) => layout.block(block),
            }
            declarations.push((m.span.start, Group::Definition));
        }
        for item in &module.items {
            let group = match &item.kind {
                ItemKind::Module(_) => Group::Module,
                ItemKind::Comptime(body) => {
                    layout.block(body);
                    Group::Definition
                }
                ItemKind::Import { .. } | ItemKind::FromImport { .. } => Group::Imports,
                ItemKind::Global { value, .. } => {
                    layout.expr(value);
                    Group::Globals
                }
                ItemKind::Alias { .. } => Group::Globals,
                ItemKind::Function(function) => {
                    layout.function(function);
                    Group::Definition
                }
                ItemKind::Trait { requirements, .. } => {
                    for signature in requirements {
                        layout.defaults(signature);
                    }
                    Group::Definition
                }
                ItemKind::Impl { methods, .. } => {
                    for (i, method) in methods.iter().enumerate() {
                        layout.blank_before.insert(method.span.start, i != 0);
                        layout.function(&method.function);
                    }
                    Group::Definition
                }
                _ => Group::Definition,
            };
            declarations.push((item.span.start, group));
        }
        declarations.sort_unstable_by_key(|(start, _)| *start);
        let mut last = None;
        for (start, group) in declarations {
            let blank =
                last.is_some_and(|previous| previous != group || group == Group::Definition);
            layout.blank_before.insert(start, blank);
            last = Some(group);
        }
        layout
    }

    fn defaults(&mut self, signature: &Signature) {
        for value in signature.params.iter().filter_map(|p| p.default.as_ref()) {
            self.expr(value);
        }
    }

    fn function(&mut self, function: &Function) {
        self.defaults(&function.signature);
        self.block(&function.body);
    }

    fn block(&mut self, block: &Block) {
        use StmtKind::*;
        for stmt in &block.statements {
            match &stmt.kind {
                Binding { value, .. }
                | Expr(value)
                | Return(Some(value))
                | Yield(value)
                | Raise(value) => self.expr(value),
                Assign { target, value } => {
                    self.expr(target);
                    self.expr(value);
                }
                Multi { targets, value, .. } => {
                    targets.iter().for_each(|target| self.expr(target));
                    self.expr(value);
                }
                LocalFunction(function) => self.function(function),
                If {
                    branches,
                    otherwise,
                } => {
                    for (condition, body) in branches {
                        self.expr(condition);
                        self.block(body);
                    }
                    if let Some(body) = otherwise {
                        self.block(body);
                    }
                }
                Match { value, arms } => {
                    self.expr(value);
                    for arm in arms {
                        self.expr_open.insert(arm.pattern.span.start);
                        if let Some(guard) = &arm.guard {
                            self.expr(guard);
                        }
                        self.block(&arm.body);
                    }
                }
                While { condition, body }
                | For {
                    iterable: condition,
                    body,
                    ..
                } => {
                    self.expr(condition);
                    self.block(body);
                }
                Region { body, .. } | Loop(body) | Defer(body) | Unsafe(body) => self.block(body),
                Try { body, handlers } => {
                    self.block(body);
                    for handler in handlers {
                        self.expr_open.insert(handler.pattern.span.start);
                        self.block(&handler.body);
                    }
                }
                Break | Continue | Return(None) => {}
            }
        }
    }

    fn expr(&mut self, expr: &Expr) {
        use ExprKind::*;
        // 分组和数组字面量之前可以有空格，调用、类型实参和下标紧跟其对象。
        if matches!(
            &expr.kind,
            Group(_)
                | Tuple(_)
                | Vector(_)
                | Comprehension { .. }
                | Literal(velo_ast::Literal::Unit)
        ) {
            self.expr_open.insert(expr.span.start);
        }
        match &expr.kind {
            // 插值字符串作为整体逐字保留。
            Interpolated(_) => {
                self.interpolations.insert(expr.span.start, expr.span.end);
            }
            Literal(_) | Name(_) => {}
            Comptime(body) => self.block(body),
            Comparison {
                operands: items, ..
            }
            | Tuple(items)
            | Vector(items) => items.iter().for_each(|item| self.expr(item)),
            Dictionary(items) => {
                for (key, value) in items {
                    self.expr(key);
                    self.expr(value);
                }
            }
            Comprehension {
                key,
                value,
                iterable,
                filter,
                ..
            } => {
                for part in key.iter().chain([value, iterable]).chain(filter) {
                    self.expr(part);
                }
            }
            Group(inner)
            | Propagate(inner)
            | OptionalField { object: inner, .. }
            | Member { object: inner, .. }
            | Lambda { body: inner, .. } => self.expr(inner),
            Unary { op, operand } => {
                if matches!(op, UnaryOp::Plus | UnaryOp::Minus) {
                    self.prefix_operand.insert(operand.span.start);
                }
                self.expr(operand);
            }
            Coalesce { left, right }
            | Binary { left, right, .. }
            | Range {
                start: left,
                end: right,
                ..
            }
            | Index {
                object: left,
                index: right,
            } => {
                self.expr(left);
                self.expr(right);
            }
            Slice { object, start, end } => {
                self.expr(object);
                if let Some(start) = start {
                    self.expr(start);
                }
                if let Some(end) = end {
                    self.prefix_operand.insert(end.span.start);
                    self.expr(end);
                }
            }
            Call { callee, args, .. } => {
                if matches!(&callee.kind, Member {field, ..} if field.text == "__matmul__" && field.span.len() == 1)
                {
                    if let Some(rhs) = args.first() {
                        self.matmul_rhs.insert(rhs.span.start);
                    }
                }
                self.expr(callee);
                args.iter().for_each(|arg| self.expr(&arg.value));
            }
            Pipe { input, stage } => {
                self.expr(input);
                stage.args.iter().for_each(|arg| self.expr(&arg.value));
            }
        }
    }

    pub(super) fn space(&self, previous: K, kind: K, start: usize) -> bool {
        if previous == K::At {
            return self.matmul_rhs.contains(&start);
        }
        if matches!(
            previous,
            K::LParen | K::LBracket | K::LBrace | K::Dot | K::DotDot | K::DotDotEq
        ) || matches!(
            kind,
            K::Bang
                | K::RParen
                | K::RBracket
                | K::RBrace
                | K::Dot
                | K::DotDot
                | K::DotDotEq
                | K::Comma
                | K::Colon
                | K::Question
        ) || self.prefix_operand.contains(&start)
        {
            return false;
        }
        if matches!(kind, K::LParen | K::LBracket) {
            return matches!(
                previous,
                K::Keyword("lambda" | "for" | "let" | "var" | "in")
                    | K::Eq
                    | K::Arrow
                    | K::Colon
                    | K::Comma
            ) || self.expr_open.contains(&start);
        }
        true
    }
}
