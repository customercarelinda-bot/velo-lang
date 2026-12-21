//! 编译期语句执行。循环的每次回边和每个表达式都消耗同一份预算。
use super::*;
use velo_ast::{Block, Name, PatternKind, StmtKind as S};

enum Flow {
    Next,
    Break,
    Continue,
    Return(V),
}

type Scope = BTreeMap<String, (Option<V>, bool)>;

impl Evaluator<'_> {
    pub(super) fn run_block(
        &mut self,
        body: &Block,
        expected: Option<&Ty>,
        depth: usize,
    ) -> Result<V> {
        match self.block(body, expected, None, depth)? {
            Flow::Return(v) => Ok(v),
            Flow::Next => Ok(V::Unit),
            Flow::Break | Flow::Continue => Err(error(
                &body.span,
                "循环控制语句不在循环中 / Loop control outside a loop",
                "将 break 或 continue 放在循环内 / Move break or continue inside a loop",
            )),
        }
    }

    fn declare(&mut self, scope: &mut Scope, name: &Name, value: V, mutable: bool) -> Result<()> {
        if scope.contains_key(&name.text) {
            return Err(error(
                &name.span,
                "编译期变量重复声明 / Duplicate comptime binding",
                "改名或对 var 赋值 / Rename the binding or assign to a var",
            ));
        }
        let old = self.frame.locals.insert(name.text.clone(), value);
        let old_mut = self.frame.mutable.remove(&name.text);
        scope.insert(name.text.clone(), (old, old_mut));
        if mutable {
            self.frame.mutable.insert(name.text.clone());
        }
        Ok(())
    }

    fn block(
        &mut self,
        body: &Block,
        expected: Option<&Ty>,
        iterator: Option<(&Name, V)>,
        depth: usize,
    ) -> Result<Flow> {
        self.tick(&body.span, depth)?;
        let mut scope = Scope::new();
        if let Some((name, v)) = iterator {
            self.declare(&mut scope, name, v, false)?;
        }
        let mut flow = Flow::Next;
        for stmt in &body.statements {
            self.tick(&stmt.span, depth)?;
            let depth = depth + 1;
            flow = match &stmt.kind {
                S::Break => Flow::Break,
                S::Continue => Flow::Continue,
                S::Return(value) => Flow::Return(match (value, expected) {
                    (Some(expr), Some(ty)) => self.initializer(expr, ty, depth)?,
                    (Some(expr), None) => self.expr(expr, false, true, depth)?,
                    (None, _) => V::Unit,
                }),
                S::Binding {
                    mutable,
                    name,
                    ty,
                    value,
                } => {
                    let v = if let Some(t) = ty {
                        let ty = self.annotation(t, depth)?;
                        self.initializer(value, &ty, depth)?
                    } else {
                        self.expr(value, false, true, depth)?
                    };
                    self.declare(&mut scope, name, v, *mutable)?;
                    Flow::Next
                }
                S::Assign { target, value } => {
                    if let E::Name(n) = &target.kind {
                        if !self.frame.locals.contains_key(&n.text)
                            && self.reference(target).is_err()
                        {
                            let v = self.expr(value, false, true, depth)?;
                            self.declare(&mut scope, n, v, false)?;
                            continue;
                        }
                    }
                    self.assign(target, value, depth)?;
                    Flow::Next
                }
                S::If {
                    branches,
                    otherwise,
                } => {
                    let mut selected = otherwise.as_ref();
                    for (test, body) in branches {
                        if self.initializer(test, &Ty::Bool, depth)? == V::Bool(true) {
                            selected = Some(body);
                            break;
                        }
                    }
                    if let Some(b) = selected {
                        self.block(b, expected, None, depth)?
                    } else {
                        Flow::Next
                    }
                }
                S::While { body, .. } | S::Loop(body) => loop {
                    if let S::While { condition, .. } = &stmt.kind {
                        if self.initializer(condition, &Ty::Bool, depth)? == V::Bool(false) {
                            break Flow::Next;
                        }
                    }
                    match self.block(body, expected, None, depth)? {
                        Flow::Break => break Flow::Next,
                        f @ Flow::Return(_) => break f,
                        Flow::Next | Flow::Continue => {}
                    }
                },
                S::For {
                    pattern,
                    iterable,
                    body,
                } => {
                    let binding = match &pattern.kind {
                        PatternKind::Binding(n) => Some(n),
                        PatternKind::Wildcard => None,
                        _ => return Err(non_constant(&pattern.span)),
                    };
                    let iterate = |this: &mut Self, v| {
                        this.block(body, expected, binding.map(|n| (n, v)), depth)
                    };
                    let mut outcome = Flow::Next;
                    if let E::Range {
                        start,
                        end,
                        inclusive,
                    } = &iterable.kind
                    {
                        let V::Int(a) = self.initializer(start, &Ty::Int, depth)? else {
                            return Err(mismatch(&start.span));
                        };
                        let V::Int(b) = self.initializer(end, &Ty::Int, depth)? else {
                            return Err(mismatch(&end.span));
                        };
                        for i in a..=b {
                            if i == b && !*inclusive {
                                break;
                            }
                            match iterate(self, V::Int(i))? {
                                Flow::Break => break,
                                f @ Flow::Return(_) => {
                                    outcome = f;
                                    break;
                                }
                                Flow::Next | Flow::Continue => {}
                            }
                        }
                    } else {
                        let V::Array(_, values) = self.expr(iterable, false, true, depth)? else {
                            return Err(mismatch(&iterable.span));
                        };
                        for v in values.iter() {
                            match iterate(self, v.clone())? {
                                Flow::Break => break,
                                f @ Flow::Return(_) => {
                                    outcome = f;
                                    break;
                                }
                                Flow::Next | Flow::Continue => {}
                            }
                        }
                    }
                    outcome
                }
                S::Expr(e) => {
                    self.expr(e, false, true, depth)?;
                    Flow::Next
                }
                _ => return Err(non_constant(&stmt.span)),
            };
            if !matches!(flow, Flow::Next) {
                break;
            }
        }
        // 必须在 break、continue、return 上同样恢复被遮蔽的外层绑定。
        for (name, (old, was_mut)) in scope {
            self.frame.mutable.remove(&name);
            if was_mut {
                self.frame.mutable.insert(name.clone());
            }
            if let Some(value) = old {
                self.frame.locals.insert(name, value);
            } else {
                self.frame.locals.remove(&name);
            }
        }
        Ok(flow)
    }
}
