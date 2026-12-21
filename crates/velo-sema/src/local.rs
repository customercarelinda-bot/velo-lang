//! 局部函数在声明处获得静态符号。解析完成后只保留实际用到的外层声明。
use super::*;
use crate::body::Body;

#[derive(Clone)]
pub(crate) struct Nested {
    pub sig: Sig,
    pub captures: Vec<(usize, Borrow)>,
    checking: bool,
}

/// 单个顶层实例的反馈。只在跨层递归或捕获类型晚于局部函数确定时重查。
#[derive(Default)]
pub(crate) struct Hints {
    root: usize,
    back_edges: BTreeMap<String, Vec<(usize, Borrow)>>,
    pub late: BTreeMap<usize, Option<Ty>>,
    pub changed: bool,
}

impl World<'_> {
    pub(crate) fn check_root(
        &mut self,
        sig: Sig,
        f: &Function,
        args: Vec<Ty>,
        depth: usize,
        emit: bool,
    ) {
        self.hints = Hints {
            root: f.span.start,
            ..Hints::default()
        };
        let start = self.out.diagnostics.len();
        loop {
            self.hints.changed = false;
            self.check_body(
                sig.clone(),
                f,
                args.clone(),
                depth,
                emit,
                &mut Environment::default(),
            );
            if !self.hints.changed {
                break;
            }
            // 尚未收敛的签名可能产生临时错误，只保留最终一轮的诊断。
            self.out.diagnostics.truncate(start);
        }
    }
}

#[derive(Default)]
pub(crate) struct Environment {
    pub functions: BTreeMap<String, Nested>,
    // (声明, 共享借用, 名字可见)。被遮蔽的声明仍可能由兄弟函数静态捕获。
    pub locals: Vec<(Local, bool, bool)>,
    pub types: Subst,
    pub infer: Infer,
}

impl Body<'_, '_> {
    pub(crate) fn note_write(&mut self, i: usize) {
        let n = &self.locals[i].name;
        self.written.insert(n.span.start);
        if n.text == "self" && self.read_only.contains(&i) {
            self.w.writes.insert(n.span.start);
            if let Some(trace) = &mut self.w.trace {
                trace.writes.insert(n.span.start);
            }
        }
    }

    pub(crate) fn nested_function(&self, name: &str) -> Option<&Nested> {
        for (variables, functions) in self.scopes.iter().zip(&self.nested).rev() {
            if variables.contains_key(name) {
                return None;
            }
            if let Some(f) = functions.get(name) {
                return Some(f);
            }
        }
        None
    }

    pub(crate) fn local_function(&mut self, f: &Function) {
        let n = &f.signature.name;
        if self.scopes.last().unwrap().contains_key(&n.text)
            || self.nested.last().unwrap().contains_key(&n.text)
        {
            self.w.duplicate(n);
            return;
        }
        if !f.signature.generics.is_empty() || f.signature.is_async || flow::is_generator(f) {
            self.w.error(&f.span,"局部函数需要同步的具体签名 / Expected a synchronous non-generic local function","将泛型、异步函数或生成器移到模块级 / Move generic functions, async functions or generators to module scope");
            return;
        }
        // 使用相对位置，前一个函数伸缩时局部函数的链接名不变。
        let offset = n.span.start.saturating_sub(self.w.hints.root);
        let symbol = format!("{}$local_{}_{}", self.symbol, offset, n.text);
        let mut sig = self
            .w
            .signature(&f.signature, symbol, &self.scope, &[], false, false);
        sig.hints.noarc = self.noarc;
        noarc::implicit_views(&mut sig);
        self.w.defaults_for(&sig);
        self.nested.last_mut().unwrap().insert(
            n.text.clone(),
            Nested {
                sig: sig.clone(),
                captures: self
                    .w
                    .hints
                    .back_edges
                    .get(&sig.id)
                    .cloned()
                    .unwrap_or_default(),
                checking: true,
            },
        );
        let mut env = Environment {
            types: self.scope.types.clone(),
            infer: self.infer.clone(),
            ..Default::default()
        };
        for fs in &self.nested {
            env.functions.extend(fs.clone());
        }
        let indirect: BTreeSet<_> = env
            .functions
            .values()
            .flat_map(|fun| fun.captures.iter().map(|c| c.0))
            .collect();
        for (i, l) in self.locals.iter().enumerate() {
            let visible = self.lookup(&l.name.text) == Some(i) && l.name.text != n.text;
            if visible || indirect.contains(&l.name.span.start) {
                if let Some(Some(ty)) = self.w.hints.late.get(&l.name.span.start) {
                    env.infer.unify(&l.ty, ty);
                }
                env.locals
                    .push((l.clone(), self.read_only.contains(&i), visible));
            }
        }
        let captures = self
            .w
            .check_body(sig, f, vec![], self.depth + 1, self.emit, &mut env);
        self.infer = env.infer;
        let fun = self.nested.last_mut().unwrap().get_mut(&n.text).unwrap();
        fun.checking = false;
        if let Some(prior) = self.w.hints.back_edges.get_mut(&fun.sig.id) {
            if *prior != captures {
                *prior = captures.clone();
                self.w.hints.changed = true;
            }
        }
        fun.captures = captures;
    }

    pub(crate) fn capture_args(&mut self, nested: &Nested, span: &Span, args: &[Argument]) {
        if nested.checking && nested.sig.id != self.symbol {
            self.w
                .hints
                .back_edges
                .entry(nested.sig.id.clone())
                .or_default();
        }
        let captures = &nested.captures;
        if captures.is_empty() {
            return;
        }
        for &(key, mode) in captures {
            if let Some(i) = self.locals.iter().position(|l| l.name.span.start == key) {
                self.access.read(i, span);
                if self.moved.contains(&i) {
                    self.w.error(
                        span,
                        "捕获已转移的值 / Use of a moved capture",
                        "在转移前调用局部函数 / Call the local function before the move",
                    );
                }
                if mode == Borrow::RefMut {
                    self.note_write(i);
                    self.access.write(i, span);
                }
                if args.iter().enumerate().any(|(pos, a)| {
                    let slot = self
                        .plans
                        .get(&(span.start, span.end))
                        .and_then(|p| p.slots.get(pos))
                        .copied()
                        .unwrap_or(pos);
                    let formal = nested.sig.inputs.get(slot).map_or(a.mode, |p| p.0);
                    (formal == Borrow::RefMut || (formal == Borrow::Ref && mode == Borrow::RefMut))
                        && self
                            .root(&a.value)
                            .is_some_and(|j| self.access.owner(j) == self.access.owner(i))
                }) {
                    self.w.error(
                        span,
                        "捕获与实参借用冲突 / Conflicting capture and argument borrows",
                        "避免独占借用重叠 / Avoid overlapping exclusive borrows",
                    );
                }
            }
        }
        self.plans
            .entry((span.start, span.end))
            .or_default()
            .captures = captures.iter().map(|p| p.0).collect();
    }
}
