//! 作用域由语法树决定，类型由语义分析器的声明位置决定。局部绑定只在初始化后可见。
use super::*;
use velo_ast::{
    Argument, Block, Borrow, Expr, ExprKind, Function, Pattern, PatternKind, StmtKind, StringPart,
    Type, TypeKind,
};
use velo_sema::Instance;

pub(super) struct Scope<'a> {
    pub vars: BTreeMap<String, Decl>,
    pub instance: Option<&'a Instance>,
    pub owner: Option<String>,
    snapshot: &'a Snapshot,
    text: Text<'a>,
    at: usize,
}

impl<'a> Scope<'a> {
    pub fn new(s: &'a Snapshot, at: usize) -> Self {
        let mut scope = Self {
            vars: BTreeMap::new(),
            instance: None,
            owner: None,
            snapshot: s,
            text: text(s, s.file()),
            at,
        };
        for item in items(s, s.file()) {
            match &item.kind {
                ItemKind::Comptime(block) if scope.inside(block) => {
                    scope.block(block);
                    break;
                }
                ItemKind::Function(f) => {
                    if scope.in_function(f) {
                        scope.function(f);
                        break;
                    }
                }
                ItemKind::Impl {
                    generics,
                    target,
                    methods,
                    ..
                } => {
                    if let Some(m) = methods.iter().find(|m| scope.in_function(&m.function)) {
                        scope.owner = Some(scope.text.cut(&target.span).into());
                        scope.generics(generics);
                        scope.function(&m.function);
                        break;
                    }
                }
                _ => {}
            }
        }
        scope
    }

    fn in_function(&self, f: &Function) -> bool {
        (f.signature.span.start..=f.signature.span.end).contains(&self.at) || self.inside(&f.body)
    }

    fn inside(&self, block: &Block) -> bool {
        let span = &block.span;
        if self.at < span.start {
            return false;
        }
        if self.at <= span.end {
            return true;
        }
        // 块的 AST 区间止于最后一个实记号；在尾部新行也应继续提供补全。
        let rest = self.text.cut(&(span.end..self.at));
        let indent = |pos| {
            self.text
                .cut(&(self.text.base..pos))
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count()
        };
        rest.lines()
            .all(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
            && indent(self.at) > indent(span.start)
    }

    fn function(&mut self, f: &Function) {
        let sig = &f.signature;
        self.instance = self
            .snapshot
            .analysis
            .instances
            .values()
            .find(|i| self.snapshot.source_span(&i.span).start == sig.span.start);
        self.generics(&sig.generics);
        for p in &sig.params {
            let mode = match p.mode {
                _ if p.owned => "move ",
                _ if p
                    .ty
                    .as_ref()
                    .is_some_and(|ty| matches!(ty.kind, TypeKind::Borrow { .. })) =>
                {
                    ""
                }
                Borrow::RefMut if p.implicit_mut => "mut ",
                Borrow::RefMut => "ref mut ",
                Borrow::Ref => "ref ",
                Borrow::Value => "",
            };
            self.bind(&p.name, mode, p.ty.as_ref(), p.span.start);
            if let Some(default) = &p.default {
                self.expression_scope(default);
            }
        }
        self.block(&f.body);
    }

    fn generics(&mut self, names: &[velo_ast::GenericParam]) {
        for n in names {
            self.vars.insert(
                n.text.clone(),
                Decl::new(
                    &n.text,
                    if n.is_const {
                        format!("const {}: usize", n.text)
                    } else {
                        format!("type {}", n.text)
                    },
                    if n.is_const {
                        SymbolKind::CONSTANT
                    } else {
                        SymbolKind::TYPE_PARAMETER
                    },
                )
                .located(n, n.span.clone()),
            );
        }
    }

    fn bind(&mut self, n: &Name, mode: &str, ty: Option<&Type>, start: usize) {
        let inferred = self
            .instance
            .and_then(|i| {
                i.locals
                    .iter()
                    .find(|l| self.snapshot.source_span(&l.name.span).start == n.span.start)
            })
            .map(|l| &l.ty)
            .filter(|t| **t != Ty::Error);
        // 借用模式和区域名在底层类型中已消去，优先显示完整源码标注。
        let ty = ty
            .filter(|t| matches!(t.kind, TypeKind::Borrow { .. }))
            .map(|t| self.text.cut(&t.span).to_owned())
            .or_else(|| inferred.map(ToString::to_string))
            .or_else(|| ty.map(|t| self.text.cut(&t.span).to_owned()))
            .or_else(|| {
                if n.text == "self" {
                    self.owner.clone()
                } else {
                    None
                }
            });
        let mut detail = format!("{mode}{}", n.text);
        if let Some(ty) = ty {
            detail.push_str(&format!(": {ty}"))
        }
        let mut d = Decl::new(&n.text, detail, SymbolKind::VARIABLE).located(n, n.span.clone());
        d.doc = self.text.docs_before(start);
        self.vars.insert(n.text.clone(), d);
    }

    fn pattern(&mut self, pattern: &Pattern) {
        match &pattern.kind {
            PatternKind::Binding(n) => self.bind(n, "", None, n.span.start),
            PatternKind::Constructor { fields, .. } => {
                for p in fields {
                    self.pattern(p)
                }
            }
            _ => {}
        }
    }

    // 裸赋值只在首次绑定时建立符号，交换及后续写入仍指向原声明。
    fn target(&mut self, target: &Expr, mutable: Option<bool>, span: &Span) {
        let ExprKind::Name(name) = &target.kind else {
            self.expression_scope(target);
            return;
        };
        if name.text == "_" || (self.at < span.end && !name.span.contains(&self.at)) {
            return;
        }
        if mutable.is_none()
            && (self.vars.contains_key(&name.text)
                || self.instance.is_some_and(|i| {
                    !i.locals
                        .iter()
                        .any(|l| self.snapshot.source_span(&l.name.span) == name.span)
                }))
        {
            return;
        }
        self.bind(
            name,
            if mutable == Some(true) {
                "var "
            } else {
                "let "
            },
            None,
            span.start,
        );
    }

    // 参数标签属于所调用的函数，即使同名局部变量遮蔽了该拼写。
    fn arguments(&mut self, call: &Span, args: &[Argument]) {
        for arg in args {
            self.expression_scope(&arg.value);
            let Some(label) = arg.name.as_ref().filter(|n| n.span.contains(&self.at)) else {
                continue;
            };
            let Some(callee) = self
                .instance
                .and_then(|i| self.snapshot.source_value(&i.calls, call))
                .and_then(|symbol| self.snapshot.analysis.instances.get(symbol))
            else {
                continue;
            };
            if let Some(param) = callee
                .locals
                .iter()
                .take(callee.params.len())
                .find(|p| p.name.text == label.text)
            {
                let mut name = param.name.clone();
                name.span = self.snapshot.source_span(&name.span);
                let decl = Decl::new(
                    &label.text,
                    format!("{}: {}", label.text, param.ty),
                    SymbolKind::VARIABLE,
                )
                .located(&name, name.span.clone());
                self.vars.insert(label.text.clone(), decl);
            }
        }
    }

    fn block(&mut self, b: &Block) {
        if !self.inside(b) {
            return;
        }
        use StmtKind as S;
        for stmt in &b.statements {
            if stmt.span.start > self.at {
                break;
            }
            match &stmt.kind {
                S::Binding {
                    mutable,
                    name,
                    ty,
                    value,
                } => {
                    if self.at >= stmt.span.end || name.span.contains(&self.at) {
                        self.bind(
                            name,
                            if *mutable { "var " } else { "let " },
                            ty.as_ref(),
                            stmt.span.start,
                        );
                    }
                    self.expression_scope(value);
                }
                S::Assign { target, value } => {
                    self.target(target, None, &stmt.span);
                    self.expression_scope(value);
                }
                S::Multi {
                    mutable,
                    targets,
                    value,
                } => {
                    for target in targets {
                        self.target(target, *mutable, &stmt.span);
                    }
                    self.expression_scope(value);
                }
                S::LocalFunction(function) => {
                    let mut decl = self.text.function(&function.signature, false);
                    decl.doc = self.text.docs_before(stmt.span.start);
                    self.vars.insert(decl.name.clone(), decl);
                    if self.in_function(function) {
                        self.function(function);
                        return;
                    }
                }
                S::For {
                    pattern,
                    iterable,
                    body,
                } => {
                    self.expression_scope(iterable);
                    if self.inside(body) || pattern.span.contains(&self.at) {
                        self.pattern(pattern);
                        self.block(body);
                    }
                }
                S::Match { value, arms } => {
                    self.expression_scope(value);
                    for arm in arms {
                        if self.inside(&arm.body) || arm.span.contains(&self.at) {
                            self.pattern(&arm.pattern);
                            if let Some(g) = &arm.guard {
                                self.expression_scope(g);
                            }
                            self.block(&arm.body);
                        }
                    }
                }
                S::Try { body, handlers } => {
                    self.block(body);
                    for h in handlers {
                        if self.inside(&h.body) || h.pattern.span.contains(&self.at) {
                            self.pattern(&h.pattern);
                            self.block(&h.body);
                        }
                    }
                }
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (cond, body) in branches {
                        self.expression_scope(cond);
                        self.block(body)
                    }
                    if let Some(body) = otherwise {
                        self.block(body)
                    }
                }
                S::While { condition, body } => {
                    self.expression_scope(condition);
                    self.block(body)
                }
                S::Region { name, body } if self.inside(body) || name.span.contains(&self.at) => {
                    let mut region = Decl::new(
                        &name.text,
                        format!("region {}", name.text),
                        SymbolKind::VARIABLE,
                    )
                    .located(name, name.span.clone());
                    let mut alloc =
                        Decl::new("alloc", "fn alloc[T](value: T) -> T", SymbolKind::METHOD);
                    alloc.doc = format!("分配到区域 {}，退出此区域时自动回收。", name.text);
                    region.children.push(alloc);
                    self.vars.insert(name.text.clone(), region);
                    self.block(body);
                }
                S::Loop(body) | S::Defer(body) | S::Unsafe(body) => self.block(body),
                S::Expr(e) | S::Return(Some(e)) | S::Raise(e) | S::Yield(e) => {
                    self.expression_scope(e)
                }
                _ => {}
            }
        }
    }

    // 只沿包含光标的表达式下降，避免把闭包参数及推导式模式泄漏到外部块。
    fn expression_scope(&mut self, e: &Expr) {
        if !(e.span.start..=e.span.end).contains(&self.at) {
            return;
        }
        use ExprKind as E;
        match &e.kind {
            E::Comptime(block) => self.block(block),
            E::Lambda { params, body, .. } => {
                for p in params {
                    self.bind(&p.name, "", p.ty.as_ref(), p.span.start)
                }
                self.expression_scope(body);
            }
            E::Group(v)
            | E::Unary { operand: v, .. }
            | E::Propagate(v)
            | E::OptionalField { object: v, .. }
            | E::Member { object: v, .. } => self.expression_scope(v),
            E::Comparison { operands: vs, .. } | E::Vector(vs) | E::Tuple(vs) => {
                for v in vs {
                    self.expression_scope(v)
                }
            }
            E::Dictionary(entries) => {
                for (key, value) in entries {
                    self.expression_scope(key);
                    self.expression_scope(value);
                }
            }
            E::Comprehension {
                key,
                value,
                pattern,
                iterable,
                filter,
            } => {
                if (iterable.span.start..=iterable.span.end).contains(&self.at) {
                    self.expression_scope(iterable);
                } else {
                    self.pattern(pattern);
                    for part in key.iter().chain([value]).chain(filter) {
                        self.expression_scope(part);
                    }
                }
            }
            E::Interpolated(parts) => {
                for p in parts {
                    if let StringPart::Expr(v) = p {
                        self.expression_scope(v)
                    }
                }
            }
            E::Coalesce { left, right }
            | E::Binary { left, right, .. }
            | E::Range {
                start: left,
                end: right,
                ..
            }
            | E::Index {
                object: left,
                index: right,
            } => {
                self.expression_scope(left);
                self.expression_scope(right)
            }
            E::Call { callee, args, .. } => {
                self.expression_scope(callee);
                self.arguments(&e.span, args);
            }
            E::Pipe { input, stage } => {
                self.expression_scope(input);
                self.arguments(&stage.span, &stage.args);
            }
            E::Slice { object, start, end } => {
                self.expression_scope(object);
                for v in start.iter().chain(end) {
                    self.expression_scope(v)
                }
            }
            E::Name(_) | E::Literal(_) => {}
        }
    }

    pub fn expression(&self, end: usize) -> Option<&Ty> {
        self.instance?
            .expressions
            .iter()
            .rev()
            .find(|(key, ty)| self.snapshot.source_bounds(**key).1 == end && **ty != Ty::Error)
            .map(|(_, ty)| ty)
    }
}
