//! 在名称解析前展开已裁剪的宏。只替换 AST 中的表达式节点，不重新分词。
//! 实参保留调用处的作用域，宏内新名字使用词法器无法产生的标识符。
use std::collections::{BTreeMap, BTreeSet};
use velo_ast::{ExprKind as E, StmtKind as S, *};

pub(crate) const DEFINITION: &str = "$def$";
const DEPTH: usize = 32;
const MAX_SPANS: usize = 131_072;
type Result<T> = std::result::Result<T, Diagnostic>;

fn error(span: &Span, message: impl Into<String>, help: &'static str) -> Diagnostic {
    Diagnostic {
        span: span.clone(),
        message: message.into().into(),
        help,
    }
}

/// 展开单文件模块。多文件加载器应使用 expand_at 保存生成位置到调用点的映射。
pub fn expand(module: &mut Module) -> Vec<Diagnostic> {
    let mut next = module.span.end + 1;
    expand_at(module, &mut next, &mut Vec::new())
}

pub fn expand_at(
    module: &mut Module,
    next: &mut usize,
    origins: &mut Vec<(Span, Span)>,
) -> Vec<Diagnostic> {
    let mut defs = BTreeMap::new();
    let mut errors = Vec::new();
    for mut m in std::mem::take(&mut module.macros) {
        let mut names = BTreeSet::new();
        for param in &m.params {
            if !names.insert(param.text.as_str()) {
                errors.push(error(
                    &param.span,
                    format!(
                        "重复宏形参 {} / Duplicate macro parameter {}",
                        param.text, param.text
                    ),
                    "给每个形参取不同的名字 / Use a distinct name for each parameter",
                ));
            }
        }
        let mut cost = 0;
        map_spans(&mut m.body, |_| cost += 1);
        let name = &m.name;
        if defs.contains_key(&name.text) {
            errors.push(error(&name.span,format!("重复定义宏 {} / Duplicate macro {}",name.text,name.text),
                "移除重复定义或使用互斥的 cfg / Remove the duplicate or use mutually exclusive cfg predicates"));
        } else {
            defs.insert(name.text.clone(), (m, cost));
        }
    }
    if !errors.is_empty() {
        return errors;
    }
    let mut ordinary = BTreeSet::new();
    for item in &module.items {
        let name = match &item.kind {
            ItemKind::Global { name, .. }
            | ItemKind::Alias { name, .. }
            | ItemKind::Module(name) => name,
            ItemKind::Function(f) => &f.signature.name,
            ItemKind::Struct { header, .. }
            | ItemKind::Class { header, .. }
            | ItemKind::Enum { header, .. }
            | ItemKind::Trait { header, .. } => &header.name,
            ItemKind::Import { path, alias } => {
                let Some(name) = alias.as_ref().or_else(|| path.last()) else {
                    continue;
                };
                name
            }
            ItemKind::FromImport { names, .. } => {
                for n in names {
                    ordinary.insert(n.alias.as_ref().unwrap_or(&n.name).text.clone());
                }
                continue;
            }
            ItemKind::Impl { .. } | ItemKind::Comptime(_) => continue,
        };
        ordinary.insert(name.text.clone());
    }
    let mut e = Expander {
        defs: &defs,
        ordinary,
        active: Vec::new(),
        serial: 0,
        remaining: MAX_SPANS,
        expr_depth: 0,
        expr_peak: 0,
        block_depth: 0,
        spans: Locations {
            base: *next,
            ..Default::default()
        },
    };
    for item in &mut module.items {
        let mut scope = Scope::default();
        if let Err(d) = e.item(item, &mut scope) {
            errors.push(d);
            // 当前树可能包含尚未完成的展开，不能继续用于类型检查。
            break;
        }
        e.spans.finish(item, next, origins);
    }
    if errors.is_empty() {
        errors.extend(crate::derive::expand(module, next, origins));
    }
    module.span.end = module.span.end.max(next.saturating_sub(1));
    errors
}

/// 位置按「调用点、宏体内位置、实参内位置……」排序。最后一次性压平整个受影响
/// 的声明，保证各次展开地址唯一，且嵌套表达式仍落在父区间内（闭包捕获依赖它）。
#[derive(Default)]
struct Locations {
    base: usize,
    order: Vec<Vec<usize>>,
    original: BTreeMap<(usize, usize), Span>,
}
impl Locations {
    fn source(&self, s: &Span) -> Span {
        self.original
            .get(&(s.start, s.end))
            .cloned()
            .unwrap_or_else(|| s.clone())
    }
    fn key<'a>(&'a self, pos: &'a usize) -> &'a [usize] {
        if *pos < self.base {
            std::slice::from_ref(pos)
        } else {
            &self.order[*pos - self.base]
        }
    }
    fn points(&self, node: &mut impl VisitSpans) -> Vec<usize> {
        let mut points = Vec::new();
        map_spans(node, |s| points.extend([s.start, s.end]));
        points.sort_unstable_by(|a, b| self.key(a).cmp(self.key(b)));
        points.dedup();
        points
    }
    fn graft(&mut self, node: &mut impl VisitSpans, site: &Span, definition: bool) {
        let mut ids = BTreeMap::new();
        let prefix = self.key(&site.start).to_vec();
        for (rank, old) in self.points(node).into_iter().enumerate() {
            let mut key = prefix.clone();
            key.push(rank);
            ids.insert(old, self.base + self.order.len());
            self.order.push(key);
        }
        let call = self.source(site);
        map_spans(node, |s| {
            let from = if definition {
                call.clone()
            } else {
                self.source(s)
            };
            *s = ids[&s.start]..ids[&s.end];
            self.original.insert((s.start, s.end), from);
        });
    }
    fn finish(&mut self, item: &mut Item, next: &mut usize, origins: &mut Vec<(Span, Span)>) {
        if self.order.is_empty() {
            return;
        }
        let mut ids = BTreeMap::new();
        for pos in self.points(item) {
            ids.insert(pos, *next);
            *next += 1;
        }
        let mut ranges = BTreeMap::new();
        map_spans(item, |s| {
            let from = self.source(s);
            *s = ids[&s.start]..ids[&s.end];
            ranges.insert((s.start, s.end), from);
        });
        origins.extend(ranges.into_iter().map(|((lo, hi), from)| (lo..hi, from)));
        self.original.clear();
        self.order.clear();
    }
}

#[derive(Default)]
struct Scope {
    // 0 是调用者，非零是本次宏的唯一展开号。一个内层块可以遮蔽形参。
    id: usize,
    // Expanded argument, span cost and height. Substitution can combine
    // shallow syntax trees into a much deeper tree without further calls.
    params: BTreeMap<String, (Expr, usize, usize)>,
    locals: Vec<BTreeMap<String, bool>>,
}
impl Scope {
    fn local(&self, name: &str) -> Option<bool> {
        self.locals
            .iter()
            .rev()
            .find_map(|frame| frame.get(name).copied())
    }
    fn rename(&self, n: &mut Name) {
        if self.id != 0 && n.text != "_" {
            n.text = format!("$m{}_{}", self.id, n.text);
        }
    }
    fn declare(&mut self, n: &mut Name, function: bool) {
        if n.text == "_" {
            return;
        }
        self.locals
            .last_mut()
            .unwrap()
            .insert(n.text.clone(), function);
        self.rename(n);
    }
    fn pattern(&mut self, p: &mut Pattern) {
        match &mut p.kind {
            PatternKind::Binding(n) => self.declare(n, false),
            PatternKind::Constructor { fields, .. } => {
                for sub in fields {
                    self.pattern(sub);
                }
            }
            _ => {}
        }
    }
    fn reference(&self, n: &mut Name) {
        if self.local(&n.text).is_some() {
            self.rename(n);
        } else if self.id != 0 && n.text != "_" {
            n.text.insert_str(0, DEFINITION);
        }
    }
}

struct Expander<'a> {
    defs: &'a BTreeMap<String, (MacroDef, usize)>,
    ordinary: BTreeSet<String>,
    active: Vec<String>,
    serial: usize,
    remaining: usize,
    expr_depth: usize,
    expr_peak: usize,
    block_depth: usize,
    spans: Locations,
}
impl Expander<'_> {
    fn item(&mut self, item: &mut Item, s: &mut Scope) -> Result<()> {
        match &mut item.kind {
            ItemKind::Global { value, .. } => self.expr(value, s)?,
            ItemKind::Comptime(body) => self.block(body, s)?,
            ItemKind::Function(f) => self.function(f, s)?,
            ItemKind::Impl { methods, .. } => {
                for m in methods {
                    self.function(&mut m.function, s)?;
                }
            }
            ItemKind::Trait { requirements, .. } => {
                for sig in requirements {
                    self.defaults(sig, s)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn defaults(&mut self, sig: &mut Signature, s: &mut Scope) -> Result<()> {
        for p in &mut sig.params {
            if let Some(expr) = &mut p.default {
                self.expr(expr, s)?;
            }
        }
        Ok(())
    }
    fn function(&mut self, f: &mut Function, s: &mut Scope) -> Result<()> {
        self.defaults(&mut f.signature, s)?;
        s.locals.push(BTreeMap::new());
        for p in &mut f.signature.params {
            s.declare(&mut p.name, false);
        }
        self.statements(&mut f.body, s)?;
        s.locals.pop();
        Ok(())
    }

    fn block(&mut self, b: &mut Block, s: &mut Scope) -> Result<()> {
        s.locals.push(BTreeMap::new());
        self.statements(b, s)?;
        s.locals.pop();
        Ok(())
    }

    fn statements(&mut self, b: &mut Block, s: &mut Scope) -> Result<()> {
        self.block_depth += 1;
        if self.block_depth > MAX_EXPR_HEIGHT {
            return Err(self.depth_error(&b.span));
        }
        let mut out = Vec::with_capacity(b.statements.len());
        for mut stmt in std::mem::take(&mut b.statements) {
            match &mut stmt.kind {
                S::Expr(expr) => {
                    if let Some(expanded) = self.invoke(expr, s, true)? {
                        match expanded {
                            MacroBody::Block(block) => {
                                out.extend(block.statements);
                                continue;
                            }
                            MacroBody::Expr(replacement) => *expr = replacement,
                        }
                    } else {
                        self.expr(expr, s)?;
                    }
                }
                S::LocalFunction(f) => {
                    s.declare(&mut f.signature.name, true);
                    self.function(f, s)?;
                }
                S::Binding { name, value, .. } => {
                    self.expr(value, s)?;
                    s.declare(name, false);
                }
                S::Multi {
                    targets,
                    value,
                    mutable,
                } => {
                    self.expr(value, s)?;
                    for t in targets {
                        self.target(t, s, mutable.is_some())?;
                    }
                }
                S::Assign { target, value } => {
                    self.expr(value, s)?;
                    self.target(target, s, false)?;
                }
                S::Return(Some(e)) | S::Raise(e) | S::Yield(e) => self.expr(e, s)?,
                S::Break | S::Continue | S::Return(None) => {}
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (e, body) in branches {
                        self.expr(e, s)?;
                        self.block(body, s)?;
                    }
                    if let Some(body) = otherwise {
                        self.block(body, s)?;
                    }
                }
                S::Match { value, arms } => {
                    self.expr(value, s)?;
                    for arm in arms {
                        s.locals.push(BTreeMap::new());
                        s.pattern(&mut arm.pattern);
                        if let Some(e) = &mut arm.guard {
                            self.expr(e, s)?;
                        }
                        self.statements(&mut arm.body, s)?;
                        s.locals.pop();
                    }
                }
                S::While { condition, body } => {
                    self.expr(condition, s)?;
                    self.block(body, s)?;
                }
                S::For {
                    pattern,
                    iterable,
                    body,
                } => {
                    self.expr(iterable, s)?;
                    s.locals.push(BTreeMap::new());
                    s.pattern(pattern);
                    self.statements(body, s)?;
                    s.locals.pop();
                }
                S::Region { name, body } => {
                    s.locals.push(BTreeMap::new());
                    s.declare(name, false);
                    self.statements(body, s)?;
                    s.locals.pop();
                }
                S::Loop(body) | S::Defer(body) | S::Unsafe(body) => self.block(body, s)?,
                S::Try { body, handlers } => {
                    self.block(body, s)?;
                    for handler in handlers {
                        s.locals.push(BTreeMap::new());
                        s.pattern(&mut handler.pattern);
                        self.statements(&mut handler.body, s)?;
                        s.locals.pop();
                    }
                }
            }
            out.push(stmt);
        }
        b.statements = out;
        self.block_depth -= 1;
        Ok(())
    }

    fn target(&mut self, t: &mut Expr, s: &mut Scope, declared: bool) -> Result<()> {
        if let E::Name(n) = &mut t.kind {
            if declared || (s.local(&n.text).is_none() && !s.params.contains_key(&n.text)) {
                s.declare(n, false);
                return Ok(());
            }
        }
        self.expr(t, s)
    }

    fn expr(&mut self, e: &mut Expr, s: &mut Scope) -> Result<()> {
        self.expr_depth += 1;
        self.observe_depth(self.expr_depth, &e.span)?;
        self.expand_expr(e, s)?;
        self.expr_depth -= 1;
        Ok(())
    }

    fn depth_error(&self, span: &Span) -> Diagnostic {
        error(
            &self.spans.source(span),
            "展开后的语法树过深 / Expanded syntax tree too deep",
            "将宏或表达式拆成更小的部分 / Split the macro or expression",
        )
    }

    fn observe_depth(&mut self, depth: usize, span: &Span) -> Result<()> {
        if depth > MAX_EXPR_HEIGHT {
            return Err(self.depth_error(span));
        }
        self.expr_peak = self.expr_peak.max(depth);
        Ok(())
    }

    fn expand_expr(&mut self, e: &mut Expr, s: &mut Scope) -> Result<()> {
        if let Some(MacroBody::Expr(replacement)) = self.invoke(e, s, false)? {
            *e = replacement;
            return Ok(());
        }
        match &mut e.kind {
            E::Literal(_) => {}
            E::Comptime(body) => self.block(body, s)?,
            E::Name(n) => {
                if s.local(&n.text).is_none() {
                    if let Some((value, cost, height)) = s.params.get(&n.text) {
                        self.observe_depth(self.expr_depth - 1 + height, &e.span)?;
                        self.charge(*cost, &e.span)?;
                        let mut replacement = value.clone();
                        self.spans.graft(&mut replacement, &e.span, false);
                        *e = replacement;
                        return Ok(());
                    }
                }
                s.reference(n);
            }
            E::Group(inner)
            | E::Propagate(inner)
            | E::Unary { operand: inner, .. }
            | E::OptionalField { object: inner, .. }
            | E::Member { object: inner, .. } => self.expr(inner, s)?,
            E::Comparison {
                operands: items, ..
            }
            | E::Vector(items)
            | E::Tuple(items) => {
                for item in items {
                    self.expr(item, s)?;
                }
            }
            E::Dictionary(entries) => {
                for (k, v) in entries {
                    self.expr(k, s)?;
                    self.expr(v, s)?;
                }
            }
            E::Index {
                object: left,
                index: right,
            }
            | E::Range {
                start: left,
                end: right,
                ..
            }
            | E::Coalesce { left, right }
            | E::Binary { left, right, .. } => {
                self.expr(left, s)?;
                self.expr(right, s)?;
            }
            E::Comprehension {
                key,
                value,
                pattern,
                iterable,
                filter,
            } => {
                self.expr(iterable, s)?;
                s.locals.push(BTreeMap::new());
                s.pattern(pattern);
                if let Some(test) = filter {
                    self.expr(test, s)?;
                }
                if let Some(k) = key {
                    self.expr(k, s)?;
                }
                self.expr(value, s)?;
                s.locals.pop();
            }
            E::Interpolated(parts) => {
                for p in parts {
                    if let StringPart::Expr(inner) = p {
                        self.expr(inner, s)?;
                    }
                }
            }
            E::Call { callee, args, .. } => {
                let local = matches!(&callee.kind,E::Name(n) if s.local(&n.text)==Some(true));
                self.expr(callee, s)?;
                for arg in args {
                    if local {
                        if let Some(label) = &mut arg.name {
                            s.rename(label);
                        }
                    }
                    self.expr(&mut arg.value, s)?;
                }
            }
            E::Slice { object, start, end } => {
                self.expr(object, s)?;
                for side in [start, end].into_iter().flatten() {
                    self.expr(side, s)?;
                }
            }
            E::Lambda { params, body, .. } => {
                s.locals.push(BTreeMap::new());
                for p in params {
                    s.declare(&mut p.name, false);
                }
                self.expr(body, s)?;
                s.locals.pop();
            }
            E::Pipe { input, stage } => {
                if let [n] = stage.path.as_slice() {
                    if self.is_macro(&n.text, s) || s.params.contains_key(&n.text) {
                        let mut args = std::mem::take(&mut stage.args);
                        args.insert(
                            0,
                            Argument {
                                name: None,
                                mode: Borrow::Value,
                                value: *input.clone(),
                                span: input.span.clone(),
                            },
                        );
                        let mut call = Expr {
                            kind: E::Call {
                                callee: Box::new(Expr {
                                    kind: E::Name(n.clone()),
                                    span: n.span.clone(),
                                }),
                                args,
                                type_args: std::mem::take(&mut stage.type_args),
                            },
                            span: stage.span.clone(),
                        };
                        self.expr(&mut call, s)?;
                        if stage.propagate {
                            e.kind = E::Propagate(Box::new(call));
                        } else {
                            *e = call;
                        }
                        return Ok(());
                    }
                }
                self.expr(input, s)?;
                if let Some(first) = stage.path.first_mut() {
                    s.reference(first);
                }
                for arg in &mut stage.args {
                    self.expr(&mut arg.value, s)?;
                }
            }
        }
        Ok(())
    }

    fn is_macro(&self, name: &str, s: &Scope) -> bool {
        name.ends_with('!')
            || (self.defs.contains_key(name)
                && !self.ordinary.contains(name)
                && !crate::prelude::predefined(name)
                && s.local(name).is_none()
                && !s.params.contains_key(name))
    }

    fn charge(&mut self, cost: usize, span: &Span) -> Result<()> {
        self.remaining = self.remaining.checked_sub(cost).ok_or_else(|| {
            error(
                &self.spans.source(span),
                "宏展开过大 / Macro expansion too large",
                "将重复展开改成函数调用 / Move repeated expansion into a function",
            )
        })?;
        Ok(())
    }

    fn invoke(
        &mut self,
        e: &mut Expr,
        s: &mut Scope,
        standalone: bool,
    ) -> Result<Option<MacroBody>> {
        let E::Call {
            callee,
            args,
            type_args,
        } = &mut e.kind
        else {
            return Ok(None);
        };
        let E::Name(n) = &callee.kind else {
            return Ok(None);
        };
        if !self.is_macro(&n.text, s) {
            return Ok(None);
        }
        let name = n.text.strip_suffix('!').unwrap_or(&n.text);
        let call = self.spans.source(&e.span);
        let Some((def, cost)) = self.defs.get(name) else {
            return Err(error(
                &call,
                format!("未定义的宏 {name} / Unknown macro {name}"),
                "检查宏名称和 include 路径 / Check the macro name and include path",
            ));
        };
        if let Some(first) = self.active.iter().position(|v| v == name) {
            let mut chain = self.active[first..].join(" -> ");
            chain.push_str(" -> ");
            chain.push_str(name);
            return Err(error(
                &call,
                format!("宏递归展开 / Recursive macro expansion {chain}"),
                "移除展开环或改用递归函数 / Break the cycle or use a recursive function",
            ));
        }
        if self.active.len() >= DEPTH {
            return Err(error(
                &call,
                "宏嵌套过深 / Macro expansion too deep",
                "减小宏嵌套深度 / Reduce macro nesting depth",
            ));
        }
        if !standalone && matches!(def.body, MacroBody::Block(_)) {
            return Err(error(
                &call,
                format!("语句宏 {name} 不能用作表达式 / Block macro {name} used as an expression"),
                "将调用放在单独一行或改用表达式宏 / Invoke as a statement or use an expression macro",
            ));
        }
        if !type_args.is_empty() || args.len() != def.params.len() {
            return Err(error(
                &call,
                format!(
                    "宏 {name} 需要 {} 个表达式实参 / Macro {name} expects {} arguments",
                    def.params.len(),
                    def.params.len()
                ),
                "核对宏形参，不要传递类型实参 / Match the macro parameters without type arguments",
            ));
        }
        self.charge(*cost, &e.span)?;
        self.serial += 1;
        let mut inner = Scope {
            id: self.serial,
            ..Default::default()
        };
        // 先在调用者作用域递归展开每个实参。twice!(twice!(x)) 并非宏定义递归。
        let mut named = false;
        for (i, mut arg) in std::mem::take(args).into_iter().enumerate() {
            let key = if let Some(label) = arg.name {
                named = true;
                label.text
            } else {
                if named {
                    return Err(error(
                        &self.spans.source(&arg.span),
                        "位置实参不能跟在命名实参后 / Positional argument after named argument",
                        "将位置实参放在前面 / Supply positional arguments first",
                    ));
                }
                def.params[i].text.clone()
            };
            if arg.mode != Borrow::Value
                || inner.params.contains_key(&key)
                || !def.params.iter().any(|p| p.text == key)
            {
                return Err(error(
                    &self.spans.source(&arg.span),
                    format!("无效或重复的宏参数 {key} / Invalid or duplicate macro argument {key}"),
                    "每个形参只传入一个表达式，不加借用标记 / Pass one expression per parameter without borrow markers",
                ));
            }
            let siblings = std::mem::take(&mut self.expr_peak);
            self.expr(&mut arg.value, s)?;
            let height = self.expr_peak - self.expr_depth;
            self.expr_peak = self.expr_peak.max(siblings);
            let mut cost = 0;
            map_spans(&mut arg.value, |_| cost += 1);
            inner.params.insert(key, (arg.value, cost, height));
        }
        let mut result = def.body.clone();
        self.spans.graft(&mut result, &e.span, true);
        self.active.push(name.to_owned());
        match &mut result {
            MacroBody::Expr(expr) => self.expr(expr, &mut inner)?,
            MacroBody::Block(body) => self.block(body, &mut inner)?,
        }
        self.active.pop();
        Ok(Some(result))
    }
}
