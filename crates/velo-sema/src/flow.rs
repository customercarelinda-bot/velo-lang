//! 可达出口与逃逸分析。即使一条路径不可达，也检查其中的上下文约束。

mod escape;

use crate::{CallPlan, Local, Ty};
use escape::Escape;
use std::collections::{BTreeMap, BTreeSet};
use velo_ast::*;

pub(crate) fn is_generator(function: &Function) -> bool {
    fn yields(block: &Block) -> bool {
        block.statements.iter().any(|s| match &s.kind {
            StmtKind::Yield(_) => true,
            StmtKind::If {
                branches,
                otherwise,
            } => branches.iter().any(|(_, b)| yields(b)) || otherwise.as_ref().is_some_and(yields),
            StmtKind::Match { arms, .. } => arms.iter().any(|arm| yields(&arm.body)),
            StmtKind::Try { body, handlers } => {
                yields(body) || handlers.iter().any(|h| yields(&h.body))
            }
            StmtKind::Loop(b)
            | StmtKind::Region { body: b, .. }
            | StmtKind::Unsafe(b)
            | StmtKind::Defer(b)
            | StmtKind::For { body: b, .. }
            | StmtKind::While { body: b, .. } => yields(b),
            _ => false,
        })
    }
    yields(&function.body)
}

pub(crate) fn analyze(
    function: &Function,
    result: &Ty,
    locals: &BTreeMap<usize, Ty>,
    expressions: &BTreeMap<(usize, usize), Ty>,
    plans: &BTreeMap<(usize, usize), CallPlan>,
    captures: &[Local],
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeSet<usize> {
    let sig = &function.signature;
    let mut pass = Pass {
        diagnostics,
        result,
        expressions,
        plans,
        generator: is_generator(function),
        escape: Escape::new(locals),
    };
    for c in captures {
        pass.escape.parameter(&c.name);
    }
    for param in &sig.params {
        let borrowed = param.mode != Borrow::Value
            || locals
                .get(&param.name.span.start)
                .is_some_and(|ty| ty.contains(|t| t.args("Slice").is_some()));
        if (sig.is_async || pass.generator) && borrowed {
            pass.error(&param.span,
                "异步函数和生成器不能接收借用 / Async functions and generators cannot borrow parameters",
                "改为按值接收，避免借用跨越挂起点 / Pass an owned value so no borrow crosses a suspension");
        }
        pass.escape.parameter(&param.name);
    }
    let context = Context {
        can_await: sig.is_async,
        ..Context::default()
    };
    let exits = pass.block(&function.body, context);
    if exits.next && !pass.generator && !matches!(result, Ty::Unit | Ty::Error) {
        pass.error(&sig.name.span,
            "存在未返回值的执行路径 / Not all paths return a value",
            "补齐缺少的分支或在函数末尾返回一个值 / Complete the branches or add a final return value");
    }
    pass.escape.finish()
}

#[derive(Clone, Copy, Default)]
struct Context {
    in_loop: bool,
    in_defer: bool,
    can_await: bool,
}

/// return 和 continue 均不落到下一语句。break 和 raise 由最近的循环和 try 分别消化。
#[derive(Default)]
struct Exits {
    next: bool,
    breaks: bool,
    raises: bool,
}

impl Exits {
    fn fallthrough() -> Self {
        Self {
            next: true,
            ..Self::default()
        }
    }

    fn union(&mut self, other: Self) {
        self.next |= other.next;
        self.breaks |= other.breaks;
        self.raises |= other.raises;
    }
}

fn truth(expr: &Expr) -> Option<bool> {
    match &expr.kind {
        ExprKind::Literal(Literal::Bool(value)) => Some(*value),
        ExprKind::Group(inner) => truth(inner),
        ExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => truth(operand).map(|v| !v),
        _ => None,
    }
}

struct Pass<'a> {
    diagnostics: &'a mut Vec<Diagnostic>,
    result: &'a Ty,
    expressions: &'a BTreeMap<(usize, usize), Ty>,
    plans: &'a BTreeMap<(usize, usize), CallPlan>,
    generator: bool,
    escape: Escape<'a>,
}

impl Pass<'_> {
    fn error(&mut self, span: &Span, message: &'static str, help: &'static str) {
        self.diagnostics.push(Diagnostic {
            span: span.clone(),
            message: message.into(),
            help,
        });
    }

    fn forbidden_in_defer(&mut self, span: &Span) {
        self.error(span,
            "defer 不能向外跳转、传播错误或挂起 / Cannot exit, propagate errors or suspend in defer",
            "将控制转移移出 defer，清理块应正常结束 / Move the operation outside the cleanup block");
    }

    fn block(&mut self, block: &Block, ctx: Context) -> Exits {
        self.escape.enter();
        let mut paths = Exits::fallthrough();
        for stmt in &block.statements {
            let step = self.statement(stmt, ctx);
            if paths.next {
                paths.next = false;
                paths.union(step);
            }
        }
        self.escape.leave();
        paths
    }

    fn statement(&mut self, stmt: &Stmt, ctx: Context) -> Exits {
        use StmtKind::*;
        let mut exits = Exits::fallthrough();
        match &stmt.kind {
            Binding { name, value, .. } => {
                let sources = self.expr(value, ctx, &mut exits);
                self.escape.bind(name, value, &sources);
            }
            LocalFunction(_) => {}
            Multi { targets, value, .. } => {
                let sources = self.expr(value, ctx, &mut exits);
                for target in targets {
                    if let ExprKind::Name(n) = &target.kind {
                        if n.text == "_" {
                            continue;
                        }
                        if self.escape.locals.contains_key(&n.span.start) {
                            self.escape.bind(n, value, &sources);
                            continue;
                        }
                    }
                    let targets = self.expr(target, ctx, &mut exits);
                    self.escape.assign(target, &targets, value, &sources);
                }
            }
            Assign { target, value } => {
                let sources = self.expr(value, ctx, &mut exits);
                if let ExprKind::Name(n) = &target.kind {
                    if self.escape.locals.contains_key(&n.span.start) {
                        self.escape.bind(n, value, &sources);
                        return exits;
                    }
                }
                let targets = self.expr(target, ctx, &mut exits);
                self.escape.assign(target, &targets, value, &sources);
            }
            Expr(e) => {
                self.expr(e, ctx, &mut exits);
            }
            Return(value) => {
                exits.next = false;
                if ctx.in_defer {
                    self.forbidden_in_defer(&stmt.span);
                }
                if let Some(value) = value {
                    if self.generator {
                        self.error(&value.span,
                            "生成器不能返回带值的 return / A generator cannot return a value",
                            "用 yield 产生元素，用无值 return 结束 / Use yield for elements and a bare return to finish");
                    }
                    let sources = self.expr(value, ctx, &mut exits);
                    if !matches!(
                        self.result,
                        Ty::Bool | Ty::Int | Ty::UInt | Ty::Float | Ty::Char | Ty::Unit
                    ) {
                        self.escape.sink(sources);
                    }
                }
            }
            Break | Continue => {
                if !ctx.in_loop {
                    if ctx.in_defer {
                        self.forbidden_in_defer(&stmt.span);
                    } else {
                        self.error(&stmt.span,
                            "break 和 continue 仅可在循环内使用 / break and continue require a loop",
                            "移至 for、while 或 loop 循环内 / Move this statement into a for, while or loop body");
                    }
                }
                exits.next = false;
                exits.breaks = matches!(stmt.kind, Break);
            }
            Raise(value) => {
                if ctx.in_defer {
                    self.forbidden_in_defer(&stmt.span);
                }
                let sources = self.expr(value, ctx, &mut exits);
                self.escape.sink(sources);
                exits.next = false;
                exits.raises = true;
            }
            Yield(value) => {
                if ctx.in_defer {
                    self.forbidden_in_defer(&stmt.span);
                } else if ctx.can_await
                    || !matches!(self.result, Ty::Named(name, args) if name == "Iterator" && args.len() == 1)
                {
                    self.error(&stmt.span,
                        "yield 仅可用于返回 Iterator[T] 的同步函数 / yield requires a synchronous Iterator[T] function",
                        "移除 async 并声明迭代器的元素类型 / Remove async and declare the iterator element type");
                }
                let sources = self.expr(value, ctx, &mut exits);
                self.escape.sink(sources);
                self.escape.suspend();
            }
            Region { body, .. } | Unsafe(body) => return self.block(body, ctx),
            Defer(body) => {
                // 清理动作可以有自己的循环，但不能跳到登记点外的循环。
                self.block(
                    body,
                    Context {
                        in_defer: true,
                        ..Context::default()
                    },
                );
            }
            If {
                branches,
                otherwise,
            } => {
                exits.next = false;
                let mut pending = true;
                for (condition, body) in branches {
                    let mut test = Exits::default();
                    self.expr(condition, ctx, &mut test);
                    let branch = self.block(body, ctx);
                    if pending {
                        exits.union(test);
                        let value = truth(condition);
                        if value != Some(false) {
                            exits.union(branch);
                        }
                        pending = value != Some(true);
                    }
                }
                let fallback = otherwise
                    .as_ref()
                    .map_or_else(Exits::fallthrough, |b| self.block(b, ctx));
                if pending {
                    exits.union(fallback);
                }
            }
            Match { value, arms } => {
                exits.next = false; // 模式检查已要求穷尽。
                let roots = self.expr(value, ctx, &mut exits);
                for arm in arms {
                    self.escape.enter();
                    self.escape.pattern(&arm.pattern, &roots);
                    if let Some(guard) = &arm.guard {
                        self.expr(guard, ctx, &mut exits);
                    }
                    let branch = self.block(&arm.body, ctx);
                    if arm.guard.as_ref().and_then(truth) != Some(false) {
                        exits.union(branch);
                    }
                    self.escape.leave();
                }
            }
            Loop(body) | While { body, .. } | For { body, .. } => {
                self.escape.enter();
                let entered = match &stmt.kind {
                    While { condition, .. } => {
                        self.expr(condition, ctx, &mut exits);
                        truth(condition)
                    }
                    For {
                        pattern, iterable, ..
                    } => {
                        let roots = self.expr(iterable, ctx, &mut exits);
                        self.escape.pattern(pattern, &roots);
                        None // 可能没有元素
                    }
                    _ => Some(true),
                };
                let body = self.block(
                    body,
                    Context {
                        in_loop: true,
                        ..ctx
                    },
                );
                self.escape.leave();
                exits.next = entered != Some(true) || body.breaks;
                exits.raises |= entered != Some(false) && body.raises;
            }
            Try { body, handlers } => {
                exits = self.block(body, ctx);
                let mut pending = std::mem::take(&mut exits.raises);
                for handler in handlers {
                    self.escape.enter();
                    self.escape.caught(&handler.pattern);
                    let handler_exits = self.block(&handler.body, ctx);
                    self.escape.leave();
                    if pending {
                        exits.union(handler_exits);
                        if matches!(
                            handler.pattern.kind,
                            PatternKind::Wildcard | PatternKind::Binding(_)
                        ) {
                            pending = false;
                        }
                    }
                }
                exits.raises |= pending;
            }
        }
        exits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(source: &str) -> Function {
        let mut module = velo_parser::parse(source).unwrap();
        let ItemKind::Function(function) = module.items.remove(0).kind else {
            panic!("fixture is not a function")
        };
        function
    }

    fn errors(source: &str, ty: Ty) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        analyze(
            &function(source),
            &ty,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &[],
            &mut diagnostics,
        );
        diagnostics
    }

    #[test]
    fn all_branches_must_terminate_for_nonunit_functions() {
        let incomplete = "fn choose(x: Int) -> Int:\n    if x > 0:\n        return 1\n    elif x == 0:\n        return 0\n";
        let ds = errors(incomplete, Ty::Int);
        assert_eq!(ds.len(), 1);
        assert_eq!(&incomplete[ds[0].span.clone()], "choose");
        assert!(ds[0].message.contains("Not all paths"));
        assert!(
            errors(
                &format!("{incomplete}    else:\n        return -1\n"),
                Ty::Int
            )
            .is_empty()
        );
        assert!(errors(incomplete, Ty::Error).is_empty());
    }

    #[test]
    fn match_branches_and_unsafe_contribute_exits() {
        let source = "fn f() -> Int:\n    match x:\n        case true:\n            unsafe:\n                return 1\n        case false:\n            return 0\n";
        assert!(errors(source, Ty::Int).is_empty());
        assert_eq!(
            errors(&source.replace("return 0", "work()"), Ty::Int).len(),
            1
        );
    }

    #[test]
    fn loops_consume_only_their_own_reachable_breaks() {
        let infinite = "fn f() -> Int:\n    while not false:\n        loop:\n            break\n        if false:\n            break\n        continue\n        break\n";
        assert!(errors(infinite, Ty::Int).is_empty());
        assert_eq!(
            errors(&infinite.replace("if false", "if flag"), Ty::Int).len(),
            1
        );
        for header in ["while flag", "for n in items"] {
            let source = format!("fn f() -> Int:\n    {header}:\n        return 1\n");
            assert_eq!(errors(&source, Ty::Int).len(), 1);
        }
    }

    #[test]
    fn reports_illegal_loop_jumps_even_after_return() {
        let source = "fn f():\n    return\n    break\n    continue\n";
        let ds = errors(source, Ty::Unit);
        assert_eq!(ds.len(), 2);
        assert!(ds.iter().all(|d| d.message.contains("require a loop")));
    }

    #[test]
    fn handler_fallthrough_is_reachable_via_raise_or_propagation() {
        let source =
            "fn f() -> Int:\n    try:\n        raise err\n    catch e:\n        handle(e)\n";
        assert_eq!(errors(source, Ty::Int).len(), 1);
        assert_eq!(
            errors(&source.replace("raise err", "return read()?"), Ty::Int).len(),
            1
        );
        assert!(errors(&source.replace("raise err", "return 42"), Ty::Int).is_empty());
        assert!(errors(&source.replace("handle(e)", "return 0"), Ty::Int).is_empty());
    }

    #[test]
    fn nested_handlers_propagate_new_errors_to_outer_try() {
        let source = "fn f() -> Int:\n    try:\n        try:\n            raise err\n        catch e:\n            raise another\n    catch e:\n        handle(e)\n";
        assert_eq!(errors(source, Ty::Int).len(), 1);
        assert!(errors(&source.replace("raise another", "return 0"), Ty::Int).is_empty());
    }

    #[test]
    fn defer_cannot_exit_enclosing_loop_or_function() {
        let source = "async fn f():\n    loop:\n        defer:\n            break\n            continue\n            return\n            await work()\n            raise err\n            work()?\n            loop:\n                break\n        break\n";
        let ds = errors(source, Ty::Unit);
        assert_eq!(ds.len(), 6);
        assert!(ds.iter().all(|d| d.message.contains("defer")));
    }

    #[test]
    fn await_is_lexically_scoped_and_checked_inside_interpolation() {
        let source = "async fn f():\n    print(f\"{await task()}\")\n    let closure = lambda () => await task()\n";
        let ds = errors(source, Ty::Unit);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].span.start, source.rfind("await").unwrap());
        assert_eq!(errors(&source.replace("async ", ""), Ty::Unit).len(), 2);
    }

    #[test]
    fn generators_allow_bare_return_and_require_sync_iterator() {
        let source = "fn f() -> Iterator[Int]:\n    if flag:\n        yield 1\n    return\n";
        let ty = Ty::Named("Iterator".into(), vec![Ty::Int]);
        assert!(is_generator(&function(source)));
        assert!(errors(source, ty.clone()).is_empty());
        assert_eq!(errors(source, Ty::Unit).len(), 1);
        assert_eq!(errors(&format!("async {source}"), ty.clone()).len(), 1);
        assert_eq!(errors(&source.replace("return", "return 0"), ty).len(), 1);
    }

    #[test]
    fn suspended_functions_cannot_borrow_parameters() {
        let source = "fn f(ref x: Int, ref var y: Int):\n    return\n";
        assert!(errors(source, Ty::Unit).is_empty());
        assert_eq!(errors(&format!("async {source}"), Ty::Unit).len(), 2);
        assert_eq!(
            errors(
                &source.replace("return", "yield x"),
                Ty::Named("Iterator".into(), vec![Ty::Int])
            )
            .len(),
            2
        );
    }

    fn escaping(source: &str, names: &[&str], result: Ty) -> Vec<usize> {
        let locals = names
            .iter()
            .map(|name| {
                let id = source.find(name).unwrap();
                (id, Ty::Named("Vec".into(), vec![Ty::Int]))
            })
            .collect();
        let mut diagnostics = Vec::new();
        let escaped = analyze(
            &function(source),
            &result,
            &locals,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &[],
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        escaped.into_iter().collect()
    }

    #[test]
    fn local_mutation_and_borrow_do_not_retain_vectors() {
        let source = "fn f() -> Int:\n    let xs = Vec.new()\n    xs.push(1)\n    observe(ref xs)\n    return xs.len()\n";
        assert!(escaping(source, &["xs ="], Ty::Int).is_empty());
        assert_eq!(
            escaping(&source.replace("ref ", ""), &["xs ="], Ty::Int),
            vec![source.find("xs =").unwrap()]
        );
    }

    #[test]
    fn aliases_and_late_stores_into_escaping_containers_are_transitive() {
        let source = "fn f():\n    let outer = Vec.new()\n    let alias = outer\n    retain(outer)\n    let child = Vec.new()\n    alias.push(child)\n    let unused = Vec.new()\n";
        assert_eq!(
            escaping(
                source,
                &["outer =", "alias =", "child =", "unused ="],
                Ty::Unit
            ),
            ["outer =", "alias =", "child ="].map(|s| source.find(s).unwrap())
        );
        assert!(
            escaping(
                &source.replace("retain(outer)", "outer.len()"),
                &["outer =", "alias =", "child =", "unused ="],
                Ty::Unit
            )
            .is_empty()
        );
    }

    #[test]
    fn captures_respect_lambda_parameter_and_block_shadowing() {
        let source = "fn f():\n    let xs = [1]\n    if flag:\n        let xs = [2]\n        return lambda () => xs.len()\n    return lambda (xs) => xs.len()\n";
        let result = Ty::Fn(vec![], Box::new(Ty::Int));
        assert_eq!(
            escaping(source, &["xs = [1]", "xs = [2]"], result),
            vec![source.find("xs = [2]").unwrap()]
        );
    }

    #[test]
    fn stores_through_external_objects_and_spawn_escape() {
        let source = "fn f(out: Store):\n    let xs = [1]\n    let ys = [2]\n    out.field = xs\n    spawn work(ys)\n";
        assert_eq!(escaping(source, &["xs =", "ys ="], Ty::Unit).len(), 2);
    }

    #[test]
    fn only_locals_visible_at_suspension_are_retained() {
        let source = "async fn f():\n    if flag:\n        let old = [0]\n    let live = [1]\n    await task()\n    let later = [2]\n";
        assert_eq!(
            escaping(source, &["old =", "live =", "later ="], Ty::Unit),
            vec![source.find("live =").unwrap()]
        );
    }

    #[test]
    fn option_propagation_skips_catch_in_calls_and_pipelines() {
        let source = "fn opt(n: Int) -> Option[Int]:\n    return Some(n)\nfn f(x: Int) -> Option[Int]:\n    try:\n        return Some(opt(x)?)\n    catch err:\n        print(0)\n";
        for expression in ["opt(x)?", "x |> opt?"] {
            let text = source.replace("opt(x)?", expression);
            let analysis = crate::analyze(&velo_parser::parse(&text).unwrap());
            assert!(
                analysis.diagnostics.is_empty(),
                "{:?}",
                analysis.diagnostics
            );
        }
    }

    #[test]
    fn by_value_slice_inside_async_parameter_is_a_borrow() {
        let source = "async fn f(x: Option[Slice[Int]]):\n    return\n";
        let ds = crate::analyze(&velo_parser::parse(source).unwrap()).diagnostics;
        assert_eq!(ds.len(), 1, "{ds:?}");
        assert!(ds[0].message.contains("cannot borrow"));
    }

    #[test]
    fn aliases_from_projections_and_external_storage_retain_new_contents() {
        for expression in ["other[0]", "other.field", "acquire()", "global"] {
            let source = format!(
                "fn f(other: Store):\n    let xs = {expression}\n    let inner = [1]\n    xs.push(inner)\n"
            );
            assert_eq!(
                escaping(&source, &["xs =", "inner ="], Ty::Unit).len(),
                2,
                "{source}"
            );
        }
    }

    #[test]
    fn local_closure_invocation_does_not_retain_captured_collections() {
        let source = "fn f() -> Int:\n    let xs = Vec[Int].new()\n    let count = lambda () => xs.len()\n    return count()\n";
        let analysis = crate::analyze(&velo_parser::parse(source).unwrap());
        assert!(
            analysis.diagnostics.is_empty(),
            "{:?}",
            analysis.diagnostics
        );
        for local in &analysis.instances["f"].locals {
            assert_eq!(
                local.placement,
                crate::Placement::Stack,
                "{}",
                local.name.text
            );
        }
    }
}
