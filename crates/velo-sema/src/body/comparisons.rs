//! The right operand of each link is the left operand of the next. Do not
//! type-check it twice: calls, moves, borrows and captures all have identity.
use super::*;

impl Body<'_, '_> {
    pub(super) fn comparisons(&mut self, operands: &[Expr], operators: &[CompareOp]) -> Ty {
        let Some((first, rest)) = operands.split_first() else {
            return Ty::Error;
        };
        // Like an ordinary comparison, defer an initial unsuffixed integer
        // until the first typed operand can supply its signedness.
        let mut left = (!matches!(first.kind, E::Literal(Literal::Integer(_))))
            .then(|| self.expr(first, None));
        for ((a, b), op) in operands.iter().zip(rest).zip(operators) {
            let pair = a.span.start..b.span.end;
            let right = match op {
                CompareOp::Binary(op) => {
                    let right = self.expr(b, left.as_ref());
                    let ty = left
                        .take()
                        .map(|t| self.infer.resolve(&t))
                        .unwrap_or_else(|| self.expr(a, Some(&right)));
                    self.check_link(*op, &ty, &pair);
                    right
                }
                CompareOp::In | CompareOp::NotIn => {
                    let hint = match &b.kind {
                        E::Vector(_) => left.clone().map(|t| named("Vec", vec![t])),
                        _ => None,
                    };
                    let seq = self.expr(b, hint.as_ref());
                    let (key, scan) = match &seq {
                        Ty::Named(n, args)
                            if matches!(n.as_str(), "Vec" | "Slice" | "Array")
                                && !args.is_empty() =>
                        {
                            (args[0].clone(), true)
                        }
                        Ty::Named(n, args)
                            if matches!(n.as_str(), "Map" | "std.collections.Set")
                                && !args.is_empty() =>
                        {
                            (args[0].clone(), false)
                        }
                        Ty::String => (Ty::String, false),
                        Ty::Error => (Ty::Error, false),
                        _ => {
                            self.w.error(&b.span, format!("无法检查 {seq} 中的成员 / Invalid container for membership: {seq}"),
                                "使用 Vec、Slice、Array、Map、Set 或字符串 / Use a collection or a string");
                            (Ty::Error, false)
                        }
                    };
                    if let Some(value) = left.take() {
                        self.expect(&key, &value, &a.span);
                    } else {
                        self.expr(a, Some(&key));
                    }
                    if scan {
                        self.check_link(B::Eq, &self.infer.resolve(&key), &pair);
                    }
                    self.infer.resolve(&seq)
                }
            };
            left = Some(right);
        }
        Ty::Bool
    }

    fn check_link(&mut self, op: B, ty: &Ty, span: &Span) {
        if *ty == Ty::Error {
            return;
        }
        if let Some(name) = operators::binary(op).filter(|n| self.w.has_operator(ty, n)) {
            let field = Name {
                text: name.into(),
                span: span.clone(),
            };
            if let Some((sig, env)) = self.w.method(ty, &field, &self.scope, true) {
                let sig = self.prepare(sig, env, &[], span);
                if let [(_, a), (_, b)] = &sig.inputs[..] {
                    self.expect(a, ty, span);
                    self.expect(b, ty, span);
                }
                if sig.inputs.iter().any(|(mode, _)| *mode == Borrow::RefMut)
                    || sig.params.iter().any(|p| p.owned)
                {
                    self.w.error(span, "比较链和成员测试需要只读比较 / Read-only comparison required",
                        "比较方法应当只读借用两个操作数 / Compare operands without taking ownership");
                }
            }
        } else {
            self.check_binary(op, ty, span);
        }
    }
}
