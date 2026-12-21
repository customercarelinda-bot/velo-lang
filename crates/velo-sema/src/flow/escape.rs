//! 以声明的字节位置为节点。容器指向其内容，直接别名互相指向；
//! 收集所有赋值后再从逃逸点遍历，覆盖循环回边及跨分支的赋值。

use super::*;

// 字节区间的终点必须大于名字的起点，因此这个位置不能指向真实声明。
const EXTERNAL: usize = usize::MAX;

pub(super) struct Escape<'a> {
    pub(super) locals: &'a BTreeMap<usize, Ty>,
    scopes: Vec<BTreeMap<String, usize>>,
    captures: Vec<(usize, BTreeSet<usize>)>,
    edges: BTreeMap<usize, BTreeSet<usize>>,
    escaped: BTreeSet<usize>,
}

fn ungroup(mut expr: &Expr) -> &Expr {
    while let ExprKind::Group(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

fn alias(expr: &Expr) -> bool {
    matches!(
        ungroup(expr).kind,
        ExprKind::Name(_)
            | ExprKind::Unary {
                op: UnaryOp::Move,
                ..
            }
    )
}

fn may_alias(expr: &Expr) -> bool {
    alias(expr)
        || matches!(
            ungroup(expr).kind,
            ExprKind::Index { .. }
                | ExprKind::Member { .. }
                | ExprKind::Slice { .. }
                | ExprKind::Call { .. }
                | ExprKind::Propagate(_)
                | ExprKind::Pipe { .. }
                | ExprKind::Unary {
                    op: UnaryOp::Await,
                    ..
                }
        )
}

fn collection_type(expr: &Expr) -> bool {
    match &ungroup(expr).kind {
        ExprKind::Index { object, .. } => collection_type(object),
        ExprKind::Name(name) | ExprKind::Member { field: name, .. } => {
            matches!(name.text.as_str(), "Vec" | "Map")
        }
        _ => false,
    }
}

impl<'a> Escape<'a> {
    pub(super) fn new(locals: &'a BTreeMap<usize, Ty>) -> Self {
        Self {
            locals,
            scopes: vec![BTreeMap::new()],
            captures: Vec::new(),
            edges: BTreeMap::new(),
            escaped: BTreeSet::from([EXTERNAL]),
        }
    }

    pub(super) fn enter(&mut self) {
        self.scopes.push(BTreeMap::new());
    }
    pub(super) fn leave(&mut self) {
        self.scopes.pop();
    }

    fn declare(&mut self, name: &Name) {
        self.scopes
            .last_mut()
            .unwrap()
            .insert(name.text.clone(), name.span.start);
    }

    pub(super) fn parameter(&mut self, name: &Name) {
        self.declare(name);
        // 写入参数指向的对象时，调用者有可能仍持有它。
        self.escaped.insert(name.span.start);
    }

    fn lookup(&mut self, name: &str) -> Option<usize> {
        for (depth, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(&id) = scope.get(name) {
                for (boundary, captures) in &mut self.captures {
                    if depth < *boundary {
                        captures.insert(id);
                    }
                }
                return Some(id);
            }
        }
        None
    }

    pub(super) fn pattern(&mut self, pattern: &Pattern, roots: &[usize]) {
        match &pattern.kind {
            PatternKind::Binding(name) => {
                self.declare(name);
                self.store(name.span.start, roots, true);
            }
            PatternKind::Constructor { fields, .. } => {
                for field in fields {
                    self.pattern(field, roots);
                }
            }
            _ => {}
        }
    }

    pub(super) fn caught(&mut self, pattern: &Pattern) {
        self.pattern(pattern, &[EXTERNAL]);
    }

    pub(super) fn bind(&mut self, name: &Name, value: &Expr, sources: &[usize]) {
        self.declare(name);
        self.store(name.span.start, sources, may_alias(value));
    }

    pub(super) fn assign(
        &mut self,
        target: &Expr,
        targets: &[usize],
        value: &Expr,
        sources: &[usize],
    ) {
        if targets.is_empty() {
            // 全局存储或无法识别所有者的字段。
            self.escaped.extend(sources);
        }
        for &id in targets {
            self.store(id, sources, alias(target) && may_alias(value));
        }
    }

    fn store(&mut self, id: usize, sources: &[usize], aliases: bool) {
        if sources.is_empty() {
            return;
        }
        if matches!(
            self.locals.get(&id),
            Some(Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char | Ty::Unit)
        ) {
            return;
        }
        self.edges.entry(id).or_default().extend(sources);
        if aliases {
            for &source in sources {
                self.edges.entry(source).or_default().insert(id);
            }
        }
    }

    pub(super) fn sink(&mut self, sources: Vec<usize>) {
        self.escaped.extend(sources);
    }

    pub(super) fn suspend(&mut self) {
        // 没有活跃区间信息时，把挂起点可达的局部值保守留在状态机中。
        for scope in &self.scopes {
            self.escaped.extend(scope.values());
        }
    }

    pub(super) fn finish(mut self) -> BTreeSet<usize> {
        let mut pending: Vec<_> = self.escaped.iter().copied().collect();
        while let Some(id) = pending.pop() {
            if let Some(sources) = self.edges.get(&id) {
                for &source in sources {
                    if self.escaped.insert(source) {
                        pending.push(source);
                    }
                }
            }
        }
        self.escaped.retain(|id| self.locals.contains_key(id));
        self.escaped
    }

    fn call(
        &mut self,
        callee: &Expr,
        receiver: Vec<usize>,
        args: Vec<usize>,
        result: Option<&Ty>,
    ) -> Vec<usize> {
        // 内建集合构造器和直接的名义类型构造器会创建新值。
        // 其他调用返回的对象可能已经由外部持有，之后通过它进行的写入也会逃逸。
        if receiver == [EXTERNAL] {
            let constructor = match result {
                Some(Ty::Named(name, _)) => name.rsplit('.').next(),
                _ => None,
            };
            match &callee.kind {
                ExprKind::Member { object, field }
                    if field.text == "new" && collection_type(object) =>
                {
                    return args;
                }
                ExprKind::Name(n) if constructor == Some(n.text.as_str()) => return args,
                _ => {}
            }
        }
        if let [id] = receiver.as_slice() {
            match (&callee.kind, self.locals.get(id)) {
                // 局部闭包的调用本身不保存闭包。结果仍可能持有其捕获或外部对象。
                (ExprKind::Name(_), Some(Ty::Fn(..))) => {
                    self.sink(args);
                    return vec![*id, EXTERNAL];
                }
                // 仅在静态接收者确为内建容器时应用摘要，同名用户方法仍保守处理。
                (ExprKind::Member { object, field }, Some(Ty::Named(name, _))) if alias(object) => {
                    match (name.as_str(), field.text.as_str()) {
                        ("Vec", "push") | ("Map", "insert") => {
                            self.store(*id, &args, false);
                            return Vec::new();
                        }
                        ("Vec" | "Map" | "Slice", "len") => return Vec::new(),
                        ("Map", "get") | ("Vec", "pop" | "get") => return receiver,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        self.sink(receiver);
        self.sink(args);
        vec![EXTERNAL]
    }
}

impl Pass<'_> {
    fn may_raise(&self, span: &Span) -> bool {
        // Option 的 none 直接返回，不进入 catch。
        !self
            .expressions
            .get(&(span.start, span.end))
            .is_some_and(|ty| ty.args("Option").is_some())
    }

    fn arguments(&mut self, args: &[Argument], ctx: Context, exits: &mut Exits) -> Vec<usize> {
        let mut roots = Vec::new();
        for arg in args {
            let source = self.expr(&arg.value, ctx, exits);
            // 从容器中按值读出的标量不会把容器带入被调函数。
            let span = &arg.value.span;
            let scalar = matches!(
                self.expressions.get(&(span.start, span.end)),
                Some(Ty::Int | Ty::UInt | Ty::Float | Ty::Bool | Ty::Char | Ty::Unit)
            );
            if arg.mode == Borrow::Value && !scalar {
                roots.extend(source);
            }
        }
        roots
    }

    /// 返回可能进入表达式结果的局部值。纯计算只检查子式的副作用。
    pub(super) fn expr(&mut self, expr: &Expr, ctx: Context, exits: &mut Exits) -> Vec<usize> {
        use ExprKind::*;
        match &expr.kind {
            Literal(_) | Comptime(_) => {}
            Name(n) => return vec![self.escape.lookup(&n.text).unwrap_or(EXTERNAL)],
            Group(inner) | Member { object: inner, .. } => return self.expr(inner, ctx, exits),
            Range { start, end, .. } => {
                self.expr(start, ctx, exits);
                self.expr(end, ctx, exits);
            }
            Comprehension {
                key,
                value,
                pattern,
                iterable,
                filter,
            } => {
                let source = self.expr(iterable, ctx, exits);
                self.escape.enter();
                self.escape.pattern(pattern, &source);
                if let Some(cond) = filter {
                    self.expr(cond, ctx, exits);
                }
                let mut roots = vec![];
                if let Some(k) = key {
                    roots.extend(self.expr(k, ctx, exits));
                }
                roots.extend(self.expr(value, ctx, exits));
                self.escape.leave();
                return roots;
            }
            Dictionary(pairs) => {
                let mut roots = Vec::new();
                for (k, v) in pairs {
                    roots.extend(self.expr(k, ctx, exits));
                    roots.extend(self.expr(v, ctx, exits));
                }
                return roots;
            }
            Vector(elems) | Tuple(elems) => {
                let mut roots = Vec::new();
                for elem in elems {
                    roots.extend(self.expr(elem, ctx, exits));
                }
                return roots;
            }
            Interpolated(parts) => {
                for part in parts {
                    if let StringPart::Expr(e) = part {
                        self.expr(e, ctx, exits);
                    }
                }
            }
            Unary { op, operand } => {
                let roots = self.expr(operand, ctx, exits);
                match op {
                    UnaryOp::Move | UnaryOp::Ref | UnaryOp::RefMut => return roots,
                    UnaryOp::Spawn => self.escape.sink(roots),
                    UnaryOp::Await => {
                        if ctx.in_defer {
                            self.forbidden_in_defer(&expr.span);
                        } else if !ctx.can_await {
                            self.error(&expr.span,
                                "await 只能在异步函数体中使用 / await requires an async function",
                                "在 async fn 内等待结果，匿名函数不是异步函数 / Await the value in an async fn, outside synchronous lambdas");
                        }
                        self.escape.suspend();
                        return vec![EXTERNAL];
                    }
                    _ => {}
                }
            }
            Comparison { operands, .. } => {
                for item in operands {
                    self.expr(item, ctx, exits);
                }
            }
            OptionalField { object, .. } => {
                let roots = self.expr(object, ctx, exits);
                if self
                    .expressions
                    .get(&(object.span.start, object.span.end))
                    .is_some_and(|t| t.args("Result").is_some())
                {
                    if ctx.in_defer {
                        self.forbidden_in_defer(&expr.span);
                    }
                    exits.raises = true;
                    self.escape.escaped.extend(&roots);
                }
                return roots;
            }
            Coalesce { left, right } => {
                let mut roots = self.expr(left, ctx, exits);
                roots.extend(self.expr(right, ctx, exits));
                return roots;
            }
            Binary { op, left, right } => {
                let sources = self.expr(left, ctx, exits);
                self.expr(right, ctx, exits);
                if *op == BinaryOp::Mul && matches!(&left.kind, Vector(items) if items.len() == 1) {
                    return sources;
                }
            }
            Call { callee, args, .. } => {
                let receiver = self.expr(callee, ctx, exits);
                let values = self.arguments(args, ctx, exits);
                let result = self.expressions.get(&(expr.span.start, expr.span.end));
                let mut roots = self.escape.call(callee, receiver, values, result);
                // 静态捕获本身不逃逸。返回引用时，结果可能与捕获的对象共享存储。
                if matches!(result, Some(Ty::Named(..) | Ty::String | Ty::Fn(..))) {
                    if let Some(plan) = self.plans.get(&(expr.span.start, expr.span.end)) {
                        roots.extend(&plan.captures);
                    }
                }
                return roots;
            }
            Index { object, index } => {
                let roots = self.expr(object, ctx, exits);
                self.expr(index, ctx, exits);
                return roots;
            }
            Slice { object, start, end } => {
                let roots = self.expr(object, ctx, exits);
                for bound in [start, end].into_iter().flatten() {
                    self.expr(bound, ctx, exits);
                }
                return roots;
            }
            Propagate(inner) => {
                if ctx.in_defer {
                    self.forbidden_in_defer(&expr.span);
                }
                let sources = self.expr(inner, ctx, exits);
                if self.may_raise(&inner.span) {
                    exits.raises = true;
                    // 失败载荷也可能从当前函数返回。
                    self.escape.escaped.extend(&sources);
                }
                return sources;
            }
            Lambda { params, body, .. } => {
                self.escape
                    .captures
                    .push((self.escape.scopes.len(), BTreeSet::new()));
                self.escape.enter();
                for param in params {
                    self.escape.parameter(&param.name);
                }
                self.expr(body, Context::default(), &mut Exits::default());
                for (_, plan) in self.plans.range((body.span.start, 0)..(body.span.end, 0)) {
                    self.escape
                        .captures
                        .last_mut()
                        .unwrap()
                        .1
                        .extend(&plan.captures);
                }
                self.escape.leave();
                return self.escape.captures.pop().unwrap().1.into_iter().collect();
            }
            Pipe { input, stage } => {
                if stage.propagate {
                    if ctx.in_defer {
                        self.forbidden_in_defer(&stage.span);
                    }
                    exits.raises |= self.may_raise(&stage.span);
                }
                let roots = self.expr(input, ctx, exits);
                self.escape.sink(roots);
                if let Some(id) = stage
                    .path
                    .first()
                    .and_then(|name| self.escape.lookup(&name.text))
                {
                    self.escape.escaped.insert(id);
                }
                let args = self.arguments(&stage.args, ctx, exits);
                self.escape.sink(args);
                return vec![EXTERNAL];
            }
        }
        Vec::new()
    }
}
