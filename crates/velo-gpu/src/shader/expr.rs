use super::*;
use crate::{Expr, ExprKind};
use naga::{BinaryOperator as B, Block, Literal, SwizzleComponent as Sw, UnaryOperator as U};
use velo_ast::{BinaryOp, UnaryOp};

impl Builder {
    pub(super) fn expr(&mut self, block: &mut Block, e: &Expr) -> Result<Value> {
        let value = match &e.kind {
            ExprKind::Bool(b) => return Ok(self.literal(Literal::Bool(*b))),
            ExprKind::F32(f) => return Ok(self.literal(Literal::F32(*f))),
            ExprKind::I32(i) => return Ok(self.literal(Literal::I32(*i))),
            ExprKind::U32(u) => return Ok(self.literal(Literal::U32(*u))),
            ExprKind::Builtin(b) => return self.builtin(*b),
            ExprKind::Local(i) => E::Load {
                pointer: self.local(*i)?,
            },
            ExprKind::Read(a, i) => E::Load {
                pointer: self.address(block, *a, i)?,
            },
            ExprKind::Len(i) => E::ArrayLength(self.base(Array::Buffer(*i))?),
            ExprKind::Component(v, i) => E::AccessIndex {
                base: self.expr(block, v)?,
                index: *i as u32,
            },
            ExprKind::Swizzle(v, indices) => {
                let size = lanes(e.ty.lanes)?;
                if indices.len() != e.ty.lanes as usize {
                    return Err("wrong swizzle width".into());
                }
                let mut pattern = [Sw::X; 4];
                for (dst, index) in pattern.iter_mut().zip(indices) {
                    *dst = [Sw::X, Sw::Y, Sw::Z, Sw::W]
                        .get(*index as usize)
                        .copied()
                        .ok_or("invalid GPU vector component")?;
                }
                E::Swizzle {
                    size,
                    vector: self.expr(block, v)?,
                    pattern,
                }
            }
            ExprKind::Unary(op, x) => {
                let expr = self.expr(block, x)?;
                let op = match op {
                    UnaryOp::Plus => return Ok(expr),
                    UnaryOp::Minus => U::Negate,
                    UnaryOp::Not => U::LogicalNot,
                    _ => return Err(format!("unsupported GPU unary operator {op:?}")),
                };
                E::Unary { op, expr }
            }
            // The SPIR-V reader maps OpLogicalOr/And to scalar-only logical
            // operators. Select preserves the mask's per-lane semantics in
            // both writers and survives validation after a round trip.
            ExprKind::Binary(op @ (BinaryOp::And | BinaryOp::Or), l, r) if e.ty.lanes > 1 => {
                let condition = self.expr(block, l)?;
                let rhs = self.expr(block, r)?;
                let (accept, reject) = match op {
                    BinaryOp::And => (rhs, condition),
                    _ => (condition, rhs),
                };
                E::Select {
                    condition,
                    accept,
                    reject,
                }
            }
            ExprKind::Binary(op, l, r) => {
                let op = match op {
                    BinaryOp::Add => B::Add,
                    BinaryOp::Sub => B::Subtract,
                    BinaryOp::Mul => B::Multiply,
                    BinaryOp::Div => B::Divide,
                    BinaryOp::Rem => B::Modulo,
                    BinaryOp::Eq => B::Equal,
                    BinaryOp::Ne => B::NotEqual,
                    BinaryOp::Lt => B::Less,
                    BinaryOp::Le => B::LessEqual,
                    BinaryOp::Gt => B::Greater,
                    BinaryOp::Ge => B::GreaterEqual,
                    BinaryOp::And => B::LogicalAnd,
                    BinaryOp::Or => B::LogicalOr,
                    BinaryOp::Is => return Err("object identity is unavailable on the GPU".into()),
                };
                let left = self.expr(block, l)?;
                let right = self.expr(block, r)?;
                // Naga guards signed MIN / -1 with a logical AND. In
                // SPIR-V this can hit the same vector-mask issue as above.
                // Split only these signed operations, reusing both operands.
                if matches!(op, B::Divide | B::Modulo)
                    && e.ty.scalar == Scalar::I32
                    && e.ty.lanes > 1
                {
                    let ty = self.ty(e.ty)?;
                    let mut components = Vec::with_capacity(e.ty.lanes as usize);
                    for index in 0..u32::from(e.ty.lanes) {
                        let left = self.emit(block, E::AccessIndex { base: left, index });
                        let right = self.emit(block, E::AccessIndex { base: right, index });
                        components.push(self.emit(block, E::Binary { op, left, right }));
                    }
                    E::Compose { ty, components }
                } else {
                    E::Binary { op, left, right }
                }
            }
            ExprKind::Cast(x) => {
                let to = scalar(e.ty.scalar);
                E::As {
                    expr: self.expr(block, x)?,
                    kind: to.kind,
                    convert: Some(to.width),
                }
            }
            ExprKind::Compose(items) => {
                let components = items
                    .iter()
                    .map(|x| self.expr(block, x))
                    .collect::<Result<_>>()?;
                E::Compose {
                    ty: self.ty(e.ty)?,
                    components,
                }
            }
            ExprKind::Splat(x) => E::Splat {
                size: lanes(e.ty.lanes)?,
                value: self.expr(block, x)?,
            },
        };
        Ok(self.emit(block, value))
    }

    pub(super) fn literal(&mut self, literal: Literal) -> Value {
        self.function.expressions.append(E::Literal(literal), SITE)
    }

    pub(super) fn address(&mut self, block: &mut Block, a: Array, i: &Expr) -> Result<Value> {
        let base = self.base(a)?;
        let index = self.expr(block, i)?;
        Ok(self.emit(block, E::Access { base, index }))
    }
}
