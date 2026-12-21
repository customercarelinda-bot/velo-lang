use super::*;
use crate::{Expr, Stmt};
use naga::{BinaryOperator as B, Block, Literal};

fn stop_when(condition: Value) -> S {
    let mut accept = Block::new();
    accept.push(S::Break, SITE);
    S::If {
        condition,
        accept,
        reject: Block::new(),
    }
}

impl Builder {
    pub(super) fn statements(&mut self, stmts: &[Stmt]) -> Result<Block> {
        let mut block = Block::new();
        for stmt in stmts {
            let s = match stmt {
                Stmt::Set(i, v) => S::Store {
                    pointer: self.local(*i)?,
                    value: self.expr(&mut block, v)?,
                },
                Stmt::Write(a, i, v) => {
                    let pointer = self.address(&mut block, *a, i)?;
                    S::Store {
                        pointer,
                        value: self.expr(&mut block, v)?,
                    }
                }
                Stmt::If {
                    condition,
                    accept,
                    reject,
                } => S::If {
                    condition: self.expr(&mut block, condition)?,
                    accept: self.statements(accept)?,
                    reject: self.statements(reject)?,
                },
                Stmt::While { condition, body } => {
                    let mut check = Block::new();
                    let condition = self.expr(&mut check, condition)?;
                    let stop = self.emit(
                        &mut check,
                        E::Unary {
                            op: naga::UnaryOperator::LogicalNot,
                            expr: condition,
                        },
                    );
                    check.push(stop_when(stop), SITE);
                    check.extend_block(self.statements(body)?);
                    S::Loop {
                        body: check,
                        continuing: Block::new(),
                        break_if: None,
                    }
                }
                Stmt::For {
                    index,
                    start,
                    end,
                    inclusive,
                    body,
                } => self.for_loop(&mut block, *index, start, end, *inclusive, body)?,
                Stmt::Barrier => S::ControlBarrier(naga::Barrier::WORK_GROUP),
                Stmt::Break => S::Break,
                Stmt::Continue => S::Continue,
                Stmt::Return => S::Return { value: None },
            };
            block.push(s, SITE);
            if matches!(stmt, Stmt::Break | Stmt::Continue | Stmt::Return) {
                break;
            }
        }
        Ok(block)
    }

    fn for_loop(
        &mut self,
        parent: &mut Block,
        index: usize,
        start: &Expr,
        end: &Expr,
        inclusive: bool,
        stmts: &[Stmt],
    ) -> Result<S> {
        let pointer = self.local(index)?;
        let one = match start.ty.scalar {
            Scalar::I32 => Literal::I32(1),
            Scalar::U32 => Literal::U32(1),
            _ => return Err("GPU range requires i32 or u32".into()),
        };
        // Evaluate both bounds in the preheader exactly once. A continue
        // targets the continuing block, so it cannot skip the increment.
        let initial = self.expr(parent, start)?;
        let limit = self.expr(parent, end)?;
        parent.push(
            S::Store {
                pointer,
                value: initial,
            },
            SITE,
        );
        let mut body = Block::new();
        let current = self.emit(&mut body, E::Load { pointer });
        let op = if inclusive {
            B::Greater
        } else {
            B::GreaterEqual
        };
        let done = self.emit(
            &mut body,
            E::Binary {
                op,
                left: current,
                right: limit,
            },
        );
        body.push(stop_when(done), SITE);
        body.extend_block(self.statements(stmts)?);

        let mut continuing = Block::new();
        let one = self.literal(one);
        let next = self.emit(
            &mut continuing,
            E::Binary {
                op: B::Add,
                left: current,
                right: one,
            },
        );
        continuing.push(
            S::Store {
                pointer,
                value: next,
            },
            SITE,
        );
        // A range ending at MAX must not restart at MIN after the increment.
        let break_if = inclusive.then(|| {
            self.emit(
                &mut continuing,
                E::Binary {
                    op: B::Equal,
                    left: current,
                    right: limit,
                },
            )
        });
        Ok(S::Loop {
            body,
            continuing,
            break_if,
        })
    }
}
