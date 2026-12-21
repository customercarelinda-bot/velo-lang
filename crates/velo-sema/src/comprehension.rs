//! 推导式中的模式只在筛选条件和结果表达式中可见。容器元素类型与外层共用约束。
use super::*;
use crate::body::Body;
use velo_ast::ExprKind as E;

impl Body<'_, '_> {
    fn iteration_item(&mut self, iterable: &Expr) -> Ty {
        let mut source = iterable;
        while let E::Group(g) = &source.kind {
            source = g;
        }
        if let E::Range { start, end, .. } = &source.kind {
            self.expr(start, Some(&Ty::Int));
            self.expr(end, Some(&Ty::Int));
            let mut group = iterable;
            loop {
                self.expressions.insert(
                    (group.span.start, group.span.end),
                    named("Iterator", vec![Ty::Int]),
                );
                let E::Group(g) = &group.kind else { break };
                group = g;
            }
            return Ty::Int;
        }
        match self.expr(iterable, None) {
            Ty::Named(n, args)
                if args.len() == 1 && matches!(n.as_str(), "Vec" | "Slice" | "Iterator") =>
            {
                args[0].clone()
            }
            Ty::Named(n, args) if n == "Array" && args.len() == 2 => args[0].clone(),
            Ty::Named(n, args) if n == "Map" && args.len() == 2 => Ty::tuple(args),
            Ty::Error => Ty::Error,
            _ => {
                self.w.error(
                    &iterable.span,
                    "此类型不可迭代 / Not an iterable type",
                    "使用范围、Vec、Slice、Map 或 Iterator / Iterate a range, Vec, Slice, Map or Iterator",
                );
                Ty::Error
            }
        }
    }

    pub(super) fn enter_iteration(
        &mut self,
        iterable: &Expr,
        pattern: &Pattern,
    ) -> Option<(usize, usize)> {
        let elem = self.iteration_item(iterable);
        // 插入操作可能触发重新散列，导致已保存的桶游标失效。同一映射的别名也需受限。
        let source = self
            .root(iterable)
            .filter(|&id| self.locals[id].ty.args("Map").is_some())
            .map(|id| self.access.begin_map_iteration(id));
        let depth = self.borrowed_depth(iterable);
        let first = self.locals.len();
        self.enter();
        self.irrefutable_pattern(pattern, &elem);
        if let Some(depth) = depth {
            let origin = ownership::BindingSource::Nested(depth.saturating_sub(1));
            for id in first..self.locals.len() {
                let ty = self.locals[id].ty.clone();
                self.track_source(id, Some(origin.clone()), &ty);
            }
        }
        source
    }

    pub(super) fn leave_iteration(&mut self, source: Option<(usize, usize)>) {
        self.leave();
        if let Some(span) = source.and_then(|s| self.access.map_write_since(s)) {
            self.w.error(
                span,
                "遍历期间不能修改源映射 / Cannot mutate a map during iteration",
                "将结果写入新映射，或在遍历结束后再修改 / Write to a separate map or update after iteration",
            );
        }
    }

    fn map_types(&mut self, hint: Option<&Ty>, span: &Span) -> (Ty, Ty) {
        let (k, v) = match hint.and_then(|t| t.args("Map")) {
            Some([k, v]) => (k.clone(), v.clone()),
            _ => (self.infer.fresh(span), self.infer.fresh(span)),
        };
        for bound in ["Eq", "Hash"] {
            self.checks
                .push((k.clone(), named(bound, vec![]), span.clone()));
        }
        (k, v)
    }

    pub(super) fn dictionary(
        &mut self,
        entries: &[(Expr, Expr)],
        hint: Option<&Ty>,
        span: &Span,
    ) -> Ty {
        let (k, v) = self.map_types(hint, span);
        for (key, value) in entries {
            self.by_value(key, Some(&k));
            self.by_value(value, Some(&v));
        }
        named("Map", vec![k, v])
    }

    pub(super) fn comprehension(&mut self, e: &Expr, hint: Option<&Ty>) -> Ty {
        let E::Comprehension {
            key,
            value,
            pattern,
            iterable,
            filter,
        } = &e.kind
        else {
            unreachable!()
        };
        let outer = self.locals.len();
        let source = self.enter_iteration(iterable, pattern);
        let moved = self.moved.clone();
        if let Some(test) = filter {
            self.expr(test, Some(&Ty::Bool));
        }
        let result = if let Some(key) = key {
            let (k, v) = self.map_types(hint, &key.span);
            self.by_value(key, Some(&k));
            self.by_value(value, Some(&v));
            named("Map", vec![k, v])
        } else {
            let hint = hint.and_then(|t| t.args("Vec")).and_then(|ts| ts.first());
            let item = self.by_value(value, hint);
            named("Vec", vec![item])
        };
        self.track_comprehension(e, value);
        self.leave_iteration(source);
        if self.moved.difference(&moved).any(|id| *id < outer) {
            self.w.error(
                &e.span,
                "推导式不能反复移动外层变量 / Cannot repeatedly move an outer binding",
                "改为借用或逐项构造 / Borrow the value or construct it per iteration",
            );
        }
        result
    }
}
