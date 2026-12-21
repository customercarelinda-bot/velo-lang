use crate::{Builtin, Expr, ExprKind as K, Kernel, Stmt};
use std::collections::BTreeSet;

#[derive(Default)]
struct Analysis {
    varying: BTreeSet<usize>,
    divergent_loops: BTreeSet<usize>,
    next_loop: usize,
    next_barrier: usize,
    bad: Vec<usize>,
}

/// Zero-based indices of barriers which are not provably workgroup-uniform,
/// in lexical order (an if's accept branch precedes its reject branch).
pub fn divergent_barriers(kernel: &Kernel) -> Vec<usize> {
    let mut analysis = Analysis::default();
    loop {
        let before = analysis.varying.len() + analysis.divergent_loops.len();
        analysis.next_loop = 0;
        analysis.next_barrier = 0;
        analysis.bad.clear();
        analysis.block(&kernel.body, false);
        if analysis.next_barrier == 0
            || before == analysis.varying.len() + analysis.divergent_loops.len()
        {
            return analysis.bad;
        }
    }
}

#[derive(Default)]
struct Exits {
    returns: bool,
    breaks: bool,
    continues: bool,
}

impl Analysis {
    fn varying(&self, expr: &Expr) -> bool {
        match &expr.kind {
            K::Builtin(b) => matches!(
                b,
                Builtin::GlobalId | Builtin::LocalId | Builtin::LocalIndex
            ),
            K::Read(..) => true,
            K::Local(id) => self.varying.contains(id),
            K::I32(_) | K::U32(_) | K::Bool(_) | K::F32(_) | K::Len(_) => false,
            K::Component(x, _) | K::Swizzle(x, _) | K::Splat(x) | K::Cast(x) | K::Unary(_, x) => {
                self.varying(x)
            }
            K::Binary(_, a, b) => self.varying(a) || self.varying(b),
            K::Compose(parts) => parts.iter().any(|e| self.varying(e)),
        }
    }

    // Taint variables assigned under divergent control as well as values
    // derived directly from invocation IDs or shared/storage memory.
    fn block(&mut self, body: &[Stmt], divergent: bool) -> Exits {
        let mut exits = Exits::default();
        for stmt in body {
            let split = divergent || exits.returns || exits.breaks || exits.continues;
            match stmt {
                Stmt::Set(id, rhs) => {
                    if split || self.varying(rhs) {
                        self.varying.insert(*id);
                    }
                }
                Stmt::Write(..) => {}
                Stmt::If {
                    condition,
                    accept,
                    reject,
                } => {
                    let branch_split = split || self.varying(condition);
                    for arm in [accept, reject] {
                        let inner = self.block(arm, branch_split);
                        exits.returns |= inner.returns;
                        exits.breaks |= inner.breaks;
                        exits.continues |= inner.continues;
                    }
                }
                Stmt::For {
                    index,
                    start,
                    end,
                    body,
                    ..
                } => {
                    let loop_split = split || self.varying(start) || self.varying(end);
                    if loop_split || self.divergent_loops.contains(&self.next_loop) {
                        self.varying.insert(*index);
                    }
                    exits.returns |= self.loop_body(body, loop_split);
                }
                Stmt::While { condition, body } => {
                    exits.returns |= self.loop_body(body, split || self.varying(condition));
                }
                Stmt::Return => exits.returns |= split,
                Stmt::Break => exits.breaks |= split,
                Stmt::Continue => exits.continues |= split,
                Stmt::Barrier => {
                    if split {
                        self.bad.push(self.next_barrier);
                    }
                    self.next_barrier += 1;
                }
            }
        }
        exits
    }

    fn loop_body(&mut self, body: &[Stmt], split: bool) -> bool {
        let id = self.next_loop;
        self.next_loop += 1;
        let exits = self.block(body, split || self.divergent_loops.contains(&id));
        // A divergent break or return can skip a barrier at the *start* of
        // the next iteration. A continue rejoins the loop at its backedge.
        if exits.breaks || exits.returns {
            self.divergent_loops.insert(id);
        }
        exits.returns
    }
}
