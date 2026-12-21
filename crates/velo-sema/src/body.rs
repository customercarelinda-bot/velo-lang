//! 各函数单独维护作用域与类型变量。直到整个函数检查结束才要求变量全部确定。
use super::*;
use velo_ast::{BinaryOp as B, ExprKind as E, StmtKind as S, UnaryOp as U};

mod comparisons;

// 只将可能继续执行的分支纳入所有权状态合并。循环能否退出由 flow 另外检查。
pub(crate) fn falls_through(block: &Block) -> bool {
    block.statements.iter().all(|s| match &s.kind {
        S::Return(_) | S::Break | S::Continue | S::Raise(_) => false,
        S::Unsafe(block) | S::Region { body: block, .. } => falls_through(block),
        S::If {
            branches,
            otherwise: Some(other),
        } => falls_through(other) || branches.iter().any(|(_, b)| falls_through(b)),
        S::Match { arms, .. } => arms.iter().any(|arm| falls_through(&arm.body)),
        _ => true,
    })
}

pub(crate) struct Body<'w, 'a> {
    pub in_unsafe: bool,
    pub noarc: bool,
    pub arenas: Vec<Name>,
    pub regions: BTreeMap<usize, usize>,
    pub nested: Vec<BTreeMap<String, local::Nested>>,
    pub symbol: String,
    pub depth: usize,
    pub emit: bool,
    pub written: BTreeSet<usize>,
    pub plans: BTreeMap<(usize, usize), CallPlan>,
    pub w: &'w mut World<'a>,
    pub scope: Scope,
    pub result: Ty,
    pub generator: bool,
    pub infer: Infer,
    pub scopes: Vec<BTreeMap<String, usize>>,
    pub locals: Vec<Local>,
    pub read_only: BTreeSet<usize>,
    pub moved: BTreeSet<usize>,
    pub expressions: BTreeMap<(usize, usize), Ty>,
    pub calls: Vec<(Span, String, Vec<Ty>)>,
    pub displays: Vec<(Span, String, Vec<Ty>)>,
    pub checks: Vec<(Ty, Ty, Span)>,
    pub errors: Vec<Ty>,
    pub access: ownership::Access,
    pub names: BTreeMap<usize, usize>,
    pub globals: BTreeMap<usize, String>,
    pub catches: BTreeMap<usize, Ty>,
}

impl Body<'_, '_> {
    pub fn enter(&mut self) {
        self.nested.push(BTreeMap::new());
        self.scopes.push(BTreeMap::new());
    }
    pub fn leave(&mut self) {
        self.nested.pop();
        self.scopes.pop();
        self.access
            .deferred
            .retain(|_, depth| *depth <= self.scopes.len());
    }
    pub fn lookup(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }
    pub fn declare(&mut self, name: &Name, ty: Ty, mutable: bool) -> usize {
        let i = self.locals.len();
        let scope = self.scopes.last_mut().unwrap();
        if scope.insert(name.text.clone(), i).is_some()
            || self.scope.types.contains_key(&format!("#{}", name.text))
        {
            self.w.duplicate(name);
        }
        self.locals.push(Local {
            name: name.clone(),
            ty,
            mutable,
            placement: Placement::Value,
        });
        i
    }
    pub fn annotation(&mut self, t: &Type) -> Ty {
        self.w.ty(t, &self.scope.types, false)
    }

    pub fn expect(&mut self, expected: &Ty, actual: &Ty, span: &Span) -> Ty {
        if !self.infer.unify(expected, actual) {
            let (expected, actual) = (self.infer.resolve(expected), self.infer.resolve(actual));
            self.w.error(span,format!("类型不匹配，期望 {expected}，实际 {actual} / Type mismatch: expected {expected}, found {actual}"),
                "调整表达式或显式类型标注 / Change the expression or its type annotation");
            return Ty::Error;
        }
        self.infer.resolve(actual)
    }

    fn block(&mut self, b: &Block) {
        self.enter();
        self.statements(b);
        self.leave();
    }

    pub fn statements(&mut self, block: &Block) {
        for stmt in &block.statements {
            match &stmt.kind {
                S::Binding {
                    mutable,
                    name,
                    ty,
                    value,
                } => {
                    let hint = ty.as_ref().map(|t| self.annotation(t));
                    let actual = self.by_value(value, hint.as_ref());
                    let ty = hint.unwrap_or(actual);
                    let mode = match &stmt.kind {
                        S::Binding {
                            ty:
                                Some(Type {
                                    kind: TypeKind::Borrow { mode, .. },
                                    ..
                                }),
                            ..
                        } => *mode,
                        _ => noarc::explicit(value).unwrap_or(Borrow::Value),
                    };
                    let id = self.declare(name, ty.clone(), *mutable || mode == Borrow::RefMut);
                    if mode == Borrow::Ref {
                        self.read_only.insert(id);
                    }
                    self.track_binding(id, value, &ty);
                }
                S::Multi {
                    mutable,
                    targets,
                    value,
                } => self.multi_assign(*mutable, targets, value),
                S::LocalFunction(f) => self.local_function(f),
                S::Assign { target, value } => {
                    if let E::Name(name) = &target.kind {
                        if self.fresh_binding(name) {
                            let t = self.by_value(value, None);
                            let i = self.declare(name, t.clone(), false);
                            self.track_binding(i, value, &t);
                            continue;
                        }
                    }
                    let root = self.root(target);
                    let direct = matches!(target.kind, E::Name(_));
                    let ty = if let (true, Some(i)) = (direct, root) {
                        self.names
                            .insert(target.span.start, self.locals[i].name.span.start);
                        let ty = self.locals[i].ty.clone();
                        self.expressions
                            .insert((target.span.start, target.span.end), ty.clone());
                        ty
                    } else {
                        self.assignment_type(target)
                    };
                    self.by_value(value, Some(&ty));
                    self.require_assignment(target);
                    if let (true, Some(i)) = (direct, root) {
                        self.moved.remove(&i);
                        self.track_binding(i, value, &ty);
                    }
                }
                S::Expr(e) => {
                    self.expr(e, None);
                }
                S::Return(value) => {
                    let expected = self.result.clone();
                    match value {
                        Some(e) => {
                            let ty = self.by_value(e, (!self.generator).then_some(&expected));
                            if ty.contains(|t| t.args("Slice").is_some()) {
                                self.w.error(&e.span,"切片借用不能作为结果逃逸 / Borrowed slice escapes the function",
                                    "返回拥有数据的容器 / Return an owned collection");
                            }
                        }
                        None if !self.generator => {
                            self.expect(&expected, &Ty::Unit, &stmt.span);
                        }
                        _ => {}
                    }
                }
                S::Yield(e) => {
                    self.access.suspend(&stmt.span);
                    let element = self
                        .result
                        .args("Iterator")
                        .and_then(|a| a.first())
                        .cloned();
                    self.by_value(e, element.as_ref());
                }
                S::If {
                    branches,
                    otherwise,
                } => {
                    let mut exits = BTreeSet::new();
                    for (test, block) in branches {
                        self.expr(test, Some(&Ty::Bool));
                        let next_test = self.moved.clone();
                        self.block(block);
                        if falls_through(block) {
                            exits.append(&mut self.moved);
                        }
                        self.moved = next_test;
                    }
                    if let Some(b) = otherwise {
                        self.block(b);
                        if !falls_through(b) {
                            self.moved.clear();
                        }
                    }
                    self.moved.extend(exits);
                }
                S::Match { value, arms } => {
                    let ty = self.expr(value, None);
                    self.match_arms(&ty, arms, &stmt.span);
                }
                S::Region { name, body } => {
                    if self.lookup(&name.text).is_some()
                        || self.arenas.iter().any(|n| n.text == name.text)
                    {
                        self.w.duplicate(name);
                    }
                    self.arenas.push(name.clone());
                    self.block(body);
                    self.arenas.pop();
                }
                S::Unsafe(b) => {
                    let previous = std::mem::replace(&mut self.in_unsafe, true);
                    self.block(b);
                    self.in_unsafe = previous;
                }
                S::Loop(b) => {
                    self.begin_move_loop(self.locals.len());
                    self.block(b);
                    self.end_move_loop(b, false);
                }
                S::Defer(b) => {
                    let captures = self.access.begin_closure(self.locals.len());
                    self.block(b);
                    for id in self.access.end_closure(captures) {
                        self.access.deferred.entry(id).or_insert(self.scopes.len());
                    }
                }
                S::While { condition, body } => {
                    self.begin_move_loop(self.locals.len());
                    self.expr(condition, Some(&Ty::Bool));
                    self.block(body);
                    self.end_move_loop(body, true);
                }
                S::For {
                    pattern,
                    iterable,
                    body,
                } => {
                    let outer = self.locals.len();
                    let source = self.enter_iteration(iterable, pattern);
                    self.begin_move_loop(outer);
                    self.statements(body);
                    self.end_move_loop(body, true);
                    self.leave_iteration(source);
                }
                S::Try { body, handlers } => {
                    let err = self.infer.fresh(&stmt.span);
                    self.errors.push(err.clone());
                    self.access.raises.push(BTreeSet::new());
                    self.block(body);
                    self.errors.pop();
                    let raised = self.access.raises.pop().unwrap();
                    let mut exits = if falls_through(body) {
                        std::mem::take(&mut self.moved)
                    } else {
                        BTreeSet::new()
                    };
                    let mut ty = self.infer.resolve(&err);
                    if matches!(ty, Ty::Var(_)) {
                        ty = self.expect(&ty, &named("Error", vec![]), &stmt.span);
                    }
                    self.catches.insert(stmt.span.start, ty.clone());
                    for handler in handlers {
                        self.moved.clone_from(&raised);
                        self.enter();
                        self.pattern(&handler.pattern, &ty);
                        self.statements(&handler.body);
                        self.leave();
                        if falls_through(&handler.body) {
                            exits.append(&mut self.moved);
                        }
                    }
                    if !self.catches_all(handlers, &ty) {
                        self.moved = raised;
                        self.raise(&ty, &stmt.span);
                    }
                    self.moved = exits;
                }
                S::Raise(e) => {
                    let err = self.expr(e, None);
                    self.raise(&err, &e.span);
                }
                S::Break => self.loop_move_edge(true),
                S::Continue => self.loop_move_edge(false),
            }
        }
    }

    fn raise(&mut self, error: &Ty, span: &Span) {
        if !self.errors.is_empty() {
            if let Some(raised) = self.access.raises.last_mut() {
                raised.extend(self.moved.iter().copied());
            }
        }
        let ty = self
            .errors
            .last()
            .or_else(|| self.result.args("Result").and_then(|a| a.get(1)))
            .cloned();
        if let Some(expected) = ty {
            self.expect(&expected, error, span);
        } else {
            self.w.error(
                span,
                "没有可用的错误传播边界 / Unhandled error",
                "添加 try/catch 或返回 Result[T, E] / Add try/catch or return Result[T, E]",
            );
        }
    }

    pub fn propagate(&mut self, value: Ty, span: &Span) -> Ty {
        match &value {
            Ty::Named(n, args) if n == "Result" && args.len() == 2 => {
                self.raise(&args[1], span);
                args[0].clone()
            }
            Ty::Named(n, args)
                if n == "Option" && args.len() == 1 && self.result.args("Option").is_some() =>
            {
                args[0].clone()
            }
            Ty::Error => Ty::Error,
            _ => {
                self.w.error(span,"不能在此处使用 ? / Invalid propagation with '?'",
                    "检查 Option 或 Result 及所在函数的返回类型 / Check the Option or Result and enclosing return type");
                Ty::Error
            }
        }
    }

    pub fn root(&self, place: &Expr) -> Option<usize> {
        match &place.kind {
            E::Name(name) => self.lookup(&name.text),
            E::Index { object, .. } | E::Member { object, .. } | E::Group(object) => {
                self.root(object)
            }
            _ => None,
        }
    }

    pub fn require_write(&mut self, place: &Expr, container_method: bool) {
        if let Some(i) = self.root(place) {
            self.note_write(i);
            if !matches!(place.kind, E::Name(_)) || self.locals[i].ty.args("Slice").is_none() {
                self.access.write(i, &place.span);
            }
            if let E::Index { object, .. } = &place.kind {
                if self
                    .expressions
                    .get(&(object.span.start, object.span.end))
                    .is_some_and(|t| t.args("Slice").is_some() || t.args("Map").is_some())
                {
                    self.w.error(&place.span,"切片和映射下标只读 / Slice and Map indices are read-only",
                        "修改原始向量或使用 Map.insert / Update the original vector or use Map.insert");
                    return;
                }
            }
            if !self.read_only.contains(&i)
                && self.borrowed_depth(place) != Some(0)
                && (self.locals[i].mutable || container_method)
            {
                return;
            }
        }
        self.w.error(
            &place.span,
            "不可修改只读绑定 / Cannot mutate an immutable binding",
            "使用 var 声明可写变量，或给形参加 mut / Declare a var or mark the parameter mut",
        );
    }

    pub fn expr(&mut self, e: &Expr, hint: Option<&Ty>) -> Ty {
        let hint = hint.map(|t| self.infer.resolve(t));
        let actual = self.infer_expr(e, hint.as_ref());
        let ty = if let Some(expected) = hint {
            self.expect(&expected, &actual, &e.span)
        } else {
            self.infer.resolve(&actual)
        };
        self.expressions
            .insert((e.span.start, e.span.end), ty.clone());
        ty
    }

    fn infer_expr(&mut self, e: &Expr, hint: Option<&Ty>) -> Ty {
        let span = &e.span;
        match &e.kind {
            E::Literal(lit) => self.literal(lit, hint, span, false),
            E::Comptime(body) => {
                let expected = hint.filter(|t| t.concrete());
                let runtime_names = self.scopes.iter().flat_map(|s| s.keys().cloned()).collect();
                match constant::block_value(
                    self.w,
                    body,
                    expected,
                    &self.scope.types,
                    runtime_names,
                ) {
                    Ok(v) => {
                        let ty = v.ty().or_else(|| expected.cloned()).unwrap_or(Ty::Error);
                        self.plans.entry((span.start, span.end)).or_default().folded = Some(v);
                        ty
                    }
                    Err(d) => {
                        self.w.out.diagnostics.push(d);
                        Ty::Error
                    }
                }
            }
            E::Group(inner) => self.expr(inner, hint),
            E::Range { .. } => {
                self.w.error(
                    span,
                    "范围只能用于迭代 / Range requires an iteration context",
                    "使用 for x in a..b 或 [x for x in a..b] / Use a range in a for loop or comprehension",
                );
                Ty::Error
            }
            E::Dictionary(items) => self.dictionary(items, hint, span),
            E::Comprehension { .. } => self.comprehension(e, hint),
            E::Binary {
                op: B::Mul,
                left,
                right,
            } if matches!(&left.kind, E::Vector(xs) if xs.len() == 1) => {
                let array = hint.and_then(|t| t.args("Array"));
                let singleton = array.map(|ts| named("Array", vec![ts[0].clone(), Ty::Const(1)]));
                let vec = match (array, &left.kind) {
                    (Some([Ty::Float, _]), E::Vector(items))
                        if dimensions::zero_fill(&items[0]) =>
                    {
                        // [0] * N 对定长浮点数组是全零初始化。普通 Int 表达式仍不隐式转换。
                        self.expressions
                            .insert((items[0].span.start, items[0].span.end), Ty::Float);
                        let one = named("Array", vec![Ty::Float, Ty::Const(1)]);
                        self.expressions
                            .insert((left.span.start, left.span.end), one.clone());
                        one
                    }
                    _ => self.expr(left, singleton.as_ref().or(hint)),
                };
                self.expr(right, Some(&Ty::Int));
                if let Some(elem) = vec.args("Vec").or(array).and_then(|ts| ts.first()) {
                    if self.w.linear(elem) {
                        self.w.error(
                            &left.span,
                            "线性值不能重复 / Cannot repeat a linear value",
                            "使用推导式逐项构造 / Construct each item in a comprehension",
                        );
                    }
                }
                if let Some([elem, _]) = array {
                    // 局部变量可能遮蔽同名模块常量，不能用模块值替换运行期表达式。
                    let n = if self.names.range(right.span.clone()).next().is_some() {
                        self.w.dimension_error(&right.span)
                    } else {
                        self.w.repeat_len(right, &self.scope.types)
                    };
                    named("Array", vec![elem.clone(), n])
                } else {
                    vec
                }
            }
            E::Name(n) => self.value(n, hint),
            E::Tuple(items) => self.tuple_expr(items, hint),
            E::Vector(items) => {
                if let Some([elem, _]) = hint.and_then(|t| t.args("Array")) {
                    for item in items {
                        self.by_value(item, Some(elem));
                    }
                    return named("Array", vec![elem.clone(), Ty::Const(items.len())]);
                }
                let elem = hint
                    .and_then(|t| t.args("Vec"))
                    .and_then(|a| a.first())
                    .cloned()
                    .unwrap_or_else(|| self.infer.fresh(span));
                for item in items {
                    self.by_value(item, Some(&elem));
                }
                named("Vec", vec![elem])
            }
            E::Interpolated(parts) => {
                for part in parts {
                    if let StringPart::Expr(expr) = part {
                        let value = self.expr(expr, None);
                        self.resolve_display(&value, expr);
                        self.checks
                            .push((value, named("Display", vec![]), expr.span.clone()));
                    }
                }
                Ty::String
            }
            E::Unary { op, operand } => self.unary(*op, operand, hint, span),
            E::Binary { op, left, right } => self.binary(*op, left, right, hint, span),
            E::Comparison {
                operands,
                operators,
            } => self.comparisons(operands, operators),
            E::OptionalField { object, field } => {
                let receiver = self.expr(object, None);
                // Preserve `result?.field` as error propagation followed by
                // projection. Only Option uses the non-propagating safe chain.
                let propagates = receiver.args("Result").is_some();
                let target = if propagates {
                    self.propagate(receiver.clone(), &object.span)
                } else if let Some([payload]) = receiver.args("Option") {
                    payload.clone()
                } else {
                    if receiver != Ty::Error {
                        self.w.error(&object.span, format!("可选字段访问需要 Option，实际为 {receiver} / Optional access requires Option"),
                            "普通字段使用 .，先传播错误再访问字段使用 (value?).field / Use . or (value?).field");
                    }
                    return Ty::Error;
                };
                match self.field_type(&target, field) {
                    Some(t) if propagates || t.args("Option").is_some() || t == Ty::Error => t,
                    Some(t) => named("Option", vec![t]),
                    None => {
                        self.w.error(
                            &field.span,
                            format!(
                                "{target} 没有字段 {} / Unknown field on {target}",
                                field.text
                            ),
                            "检查字段名 / Check the field name",
                        );
                        Ty::Error
                    }
                }
            }
            E::Coalesce { left, right } => {
                let expected = hint.map(|t| named("Option", vec![t.clone()]));
                let option = self.expr(left, expected.as_ref());
                if let Some([payload]) = option.args("Option") {
                    self.expr(right, Some(payload))
                } else {
                    self.expr(right, hint);
                    if option != Ty::Error {
                        self.w.error(
                            &left.span,
                            "?? 左侧需要 Option / Left operand of ?? must be Option",
                            "使用可选值，例如 enemy?.hp ?? 0 / Use an optional value",
                        );
                    }
                    Ty::Error
                }
            }
            E::Member { object, field } => self.member(object, field, hint, span),
            E::Call {
                callee,
                type_args,
                args,
            } => self.call(callee, type_args, args, hint, span),
            E::Pipe { input, stage } => self.pipe(input, stage, hint, span),
            E::Propagate(value) => {
                let ty = self.expr(value, None);
                self.propagate(ty, span)
            }
            E::Index { object, index } => {
                let ty = self.expr(object, None);
                if self.w.has_operator(&ty, "__index__") {
                    return self.operator(&ty, "__index__", object, &[index], hint, span);
                }
                self.index(&ty, index, span)
            }
            E::Slice { object, start, end } => {
                let ty = self.expr(object, None);
                for bound in start.iter().chain(end) {
                    self.expr(bound, Some(&Ty::Int));
                }
                match ty {
                    Ty::String => Ty::String,
                    Ty::Named(n, args) if (n == "Vec" || n == "Slice") && args.len() == 1 => {
                        named("Slice", args)
                    }
                    Ty::Error => Ty::Error,
                    _ => {
                        self.w.error(
                            span,
                            "无法切片 / Value cannot be sliced",
                            "使用向量、切片或字符串 / Slice a vector, slice or string",
                        );
                        Ty::Error
                    }
                }
            }
            E::Lambda {
                params,
                body,
                moved,
            } => {
                let captures = self.access.begin_closure(self.locals.len());
                self.enter();
                let signature = match hint {
                    Some(Ty::Fn(params, r)) => Some((params, r.as_ref())),
                    _ => None,
                };
                let mut inputs = Vec::new();
                for (i, p) in params.iter().enumerate() {
                    let ty = p
                        .ty
                        .as_ref()
                        .map(|t| self.annotation(t))
                        .or_else(|| signature.and_then(|(a, _)| a.get(i).map(|(_, t)| t.clone())))
                        .unwrap_or_else(|| self.infer.fresh(&p.name.span));
                    self.declare(&p.name, ty.clone(), false);
                    inputs.push((Borrow::Value, ty));
                }
                let outer = std::mem::take(&mut self.errors);
                let result = std::mem::replace(
                    &mut self.result,
                    signature.map_or(Ty::Unit, |(_, r)| r.clone()),
                );
                // A closure is invoked after the surrounding unsafe block can end.
                let previous = std::mem::take(&mut self.in_unsafe);
                let ty = self.expr(body, signature.map(|(_, r)| r));
                self.in_unsafe = previous;
                self.result = result;
                self.errors = outer;
                self.leave();
                for i in self.access.end_closure(captures) {
                    self.w.reject_array_escape(&self.locals[i].ty, span);
                    if *moved {
                        self.transfer(i, span);
                    } else if self.w.linear(&self.locals[i].ty) {
                        self.w.error(
                            span,
                            "捕获不可复制的值 / Cannot copy a captured value",
                            "使用 move lambda 转移捕获 / Capture it with move lambda",
                        );
                    }
                }
                Ty::Fn(inputs, Box::new(ty))
            }
        }
    }

    pub fn literal(&mut self, lit: &Literal, hint: Option<&Ty>, span: &Span, negative: bool) -> Ty {
        match lit {
            Literal::Integer(s) => {
                let unsigned = hint == Some(&Ty::UInt) && !negative;
                let max = if unsigned {
                    u64::MAX
                } else {
                    i64::MAX as u64 + u64::from(negative)
                };
                if constant::magnitude(s).is_none_or(|v| v > max) {
                    self.w.error(
                        span,
                        "整数超出值域 / Integer literal out of range",
                        "缩小数值或标注 UInt / Reduce the value or annotate UInt",
                    );
                }
                if unsigned { Ty::UInt } else { Ty::Int }
            }
            Literal::Float(_) => Ty::Float,
            Literal::Bool(_) => Ty::Bool,
            Literal::Char(_) => Ty::Char,
            Literal::String(_) => Ty::String,
            Literal::Unit => Ty::Unit,
            Literal::None => hint
                .filter(|t| t.args("Option").is_some())
                .cloned()
                .unwrap_or_else(|| named("Option", vec![self.infer.fresh(span)])),
        }
    }

    /// 结果的上下文类型可指导数值字面量，但重载方法的返回类型可以与接收者不同。
    fn operand(&mut self, e: &Expr, hint: Option<&Ty>) -> Ty {
        let raw = self.infer_expr(e, hint.filter(|t| !matches!(t, Ty::Named(..))));
        let ty = self.infer.resolve(&raw);
        self.expressions
            .insert((e.span.start, e.span.end), ty.clone());
        ty
    }
    fn unary(&mut self, op: U, e: &Expr, hint: Option<&Ty>, span: &Span) -> Ty {
        if op == U::Minus && matches!(e.kind, E::Literal(Literal::Integer(_))) {
            if let E::Literal(lit) = &e.kind {
                let ty = self.literal(lit, hint, span, true);
                self.expressions
                    .insert((e.span.start, e.span.end), ty.clone());
                return ty;
            }
        }
        let t = match op {
            U::Minus => self.operand(e, hint),
            U::Not => self.expr(e, Some(&Ty::Bool)),
            U::Move | U::Plus | U::Ref | U::RefMut => self.expr(e, hint),
            _ => self.expr(e, None),
        };
        match op {
            U::Minus if self.w.has_operator(&t, "__neg__") => {
                self.operator(&t, "__neg__", e, &[], hint, span)
            }
            U::Not => Ty::Bool,
            U::Ref | U::RefMut => {
                if self.root(e).is_none() {
                    self.w.error(
                        span,
                        "借用需要稳定的存储位置 / Borrow requires a place",
                        "先把表达式绑定到局部变量 / Bind the expression to a local first",
                    );
                } else if op == U::RefMut {
                    self.require_write(e, false);
                }
                t
            }
            U::Move => {
                if let Some(id) = self.root(e) {
                    self.transfer(id, span);
                }
                t
            }
            U::Spawn | U::Await => {
                if op == U::Await {
                    self.access.suspend(span);
                }
                if let Some(i) = self.root(e) {
                    self.transfer(i, span);
                }
                if let Some(args @ [_]) = t.args("Future") {
                    if op == U::Spawn {
                        let send = named("Send", vec![]);
                        self.checks
                            .push((args[0].clone(), send.clone(), span.clone()));
                        if let E::Call { args: inputs, .. } = &e.kind {
                            for input in inputs {
                                let site = &input.value.span;
                                if let Some(ty) = self.expressions.get(&(site.start, site.end)) {
                                    self.checks.push((ty.clone(), send.clone(), site.clone()));
                                }
                            }
                        }
                        return named("Task", args.to_vec());
                    }
                    return args[0].clone();
                }
                if let (U::Await, Some(args @ [_])) = (op, t.args("Task")) {
                    return args[0].clone();
                }
                if t != Ty::Error {
                    self.w.error(span,"异步操作的输入类型不正确 / Invalid async operand",
                    "spawn 接受 Future，await 接受 Future 或 Task / Spawn a Future, await a Future or Task");
                }
                Ty::Error
            }
            _ if matches!(t, Ty::Int | Ty::Float | Ty::Error)
                || (op == U::Plus && t == Ty::UInt) =>
            {
                t
            }
            _ => {
                self.w.error(
                    span,
                    "无效的一元运算 / Invalid unary operation",
                    "检查数值类型及符号 / Check numeric type and sign",
                );
                Ty::Error
            }
        }
    }

    fn binary(&mut self, op: B, left: &Expr, right: &Expr, hint: Option<&Ty>, span: &Span) -> Ty {
        let logic = matches!(op, B::And | B::Or);
        let cmp = matches!(op, B::Eq | B::Ne | B::Gt | B::Ge | B::Lt | B::Le | B::Is);
        let a = if !logic
            && (cmp || hint.is_none())
            && matches!(left.kind, E::Literal(Literal::Integer(_)))
            && !matches!(right.kind, E::Literal(Literal::Integer(_)))
        {
            let r = self.expr(right, None);
            self.expr(left, Some(&r))
        } else {
            let a = if logic {
                self.expr(left, Some(&Ty::Bool))
            } else {
                self.operand(left, if cmp { None } else { hint })
            };
            if let Some(name) = operators::binary(op) {
                if self.w.has_operator(&a, name) {
                    return self.operator(&a, name, left, &[right], hint, span);
                }
            }
            self.expr(right, Some(&a));
            a
        };
        let ty = self.infer.resolve(&a);
        if ty == Ty::Error {
            return ty;
        }
        self.check_binary(op, &ty, span);
        if logic || cmp { Ty::Bool } else { ty }
    }

    fn check_binary(&mut self, op: B, ty: &Ty, span: &Span) {
        let num = matches!(ty, Ty::Int | Ty::Float | Ty::UInt);
        let valid = match op {
            B::And | B::Or => true,
            B::Eq | B::Ne => {
                *ty == Ty::Float
                    || self
                        .w
                        .satisfies(ty, &named("Eq", vec![]), &self.scope.bounds)
            }
            B::Is => self.w.reference(ty),
            B::Lt | B::Le | B::Gt | B::Ge => num || matches!(ty, Ty::String | Ty::Char),
            B::Rem => matches!(ty, Ty::Int | Ty::UInt),
            B::Add => num || *ty == Ty::String,
            _ => num,
        };
        if !valid {
            self.w.error(
                span,
                format!("此运算不适用于 {ty} / Invalid operator for {ty}"),
                "检查操作数类型与泛型约束 / Check operand types and trait bounds",
            );
        }
    }

    pub fn index(&mut self, ty: &Ty, index: &Expr, span: &Span) -> Ty {
        match ty {
            Ty::Named(n, args) if n == "Array" && args.len() == 2 => {
                self.expr(index, Some(&Ty::Int));
                if let Ty::Const(len) = args[1] {
                    if self.names.range(index.span.clone()).next().is_none()
                        && constant::integer_constant(self.w, index, &self.scope.types)
                            .is_some_and(|idx| idx < 0 || idx >= len as i128)
                    {
                        self.w.error(&index.span, format!("定长数组下标越界，长度为 {len} / Array index out of bounds for length {len}"),
                            "使用小于数组长度的非负下标 / Use an index in 0..length");
                    }
                }
                args[0].clone()
            }
            Ty::Named(n, args) if (n == "Vec" || n == "Slice") && args.len() == 1 => {
                self.expr(index, Some(&Ty::Int));
                args[0].clone()
            }
            Ty::Named(n, args) if n == "Map" && args.len() == 2 => {
                self.expr(index, Some(&args[0]));
                named("Option", vec![args[1].clone()])
            }
            _ => {
                self.expr(index, None);
                if *ty != Ty::Error {
                    self.w.error(
                        span,
                        "类型不能使用下标 / Type cannot be indexed",
                        "使用 Vec、Slice 或 Map / Index a Vec, Slice or Map",
                    );
                }
                Ty::Error
            }
        }
    }
}
