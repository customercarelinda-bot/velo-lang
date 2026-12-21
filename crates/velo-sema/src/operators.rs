//! 运算符必须走普通方法解析。保留静态调用计划，避免复制或反复求值接收者。
use super::*;
use crate::body::Body;

pub(crate) fn binary(op: BinaryOp) -> Option<&'static str> {
    use BinaryOp::*;
    Some(match op {
        Add => "__add__",
        Sub => "__sub__",
        Mul => "__mul__",
        Div => "__div__",
        Rem => "__mod__",
        Eq | Ne => "__eq__",
        Lt => "__lt__",
        _ => return None,
    })
}

impl World<'_> {
    pub(crate) fn has_operator(&self, ty: &Ty, name: &str) -> bool {
        matches!(ty, Ty::Named(..))
            && self.implementations.iter().any(|imp| {
                imp.interface.is_none()
                    && imp.methods.contains_key(name)
                    && bind(&imp.target, ty, &mut Subst::new())
            })
    }

    pub(crate) fn check_operator(&mut self, name: &str, sig: &Sig, target: &Ty, via_trait: bool) {
        let arity = match name {
            "__add__" | "__sub__" | "__mul__" | "__div__" | "__mod__" | "__eq__" | "__lt__"
            | "__index__" | "__matmul__" => 2,
            "__neg__" | "__str__" => 1,
            "__index_set__" => 3,
            "__call__" => sig.inputs.len(),
            _ => return,
        };
        let record = matches!(target, Ty::Named(n,_) if self.defs.get(n).is_some_and(|d|
                matches!(d.item.kind,ItemKind::Struct{..}|ItemKind::Class{..})));
        let valid = match name {
            "__eq__" | "__lt__" => sig.result == Ty::Bool,
            "__str__" => {
                sig.result == Ty::String
                    && sig
                        .inputs
                        .first()
                        .is_some_and(|(m, _)| *m != Borrow::RefMut)
                    && sig.generics.len() == sig.outer
            }
            "__index_set__" => {
                sig.result == Ty::Unit
                    && sig
                        .inputs
                        .iter()
                        .skip(1)
                        .all(|(mode, _)| *mode != Borrow::RefMut)
                    && sig
                        .inputs
                        .first()
                        .is_some_and(|(m, _)| *m == Borrow::RefMut)
            }
            "__call__" => true,
            _ => sig.result != Ty::Unit,
        };
        if !record
            || via_trait
            || !sig.receiver
            || sig.is_async
            || sig.inputs.len() != arity
            || !valid
        {
            self.error(&sig.span, format!("运算符方法签名错误 / Invalid {name} signature"),
                "在固有 impl 中声明同步 self 方法，比较返回 Bool，__str__ 只读并返回 String，__index_set__(mut self, i, value) 返回 Unit / Check receiver, arity and return type");
        }
    }
}

impl Body<'_, '_> {
    /// 单赋值和并行赋值都只解析 setter。右值先产生，不能为写入额外调用一次 getter。
    pub(crate) fn assignment_type(&mut self, target: &Expr) -> Ty {
        if let ExprKind::Group(inner) = &target.kind {
            let ty = self.assignment_type(inner);
            self.expressions
                .insert((target.span.start, target.span.end), ty.clone());
            return ty;
        }
        let ExprKind::Index { object, index } = &target.kind else {
            return self.expr(target, None);
        };
        let ty = self.expr(object, None);
        let site = (target.span.start, target.span.end);
        let result = if self.w.has_operator(&ty, "__index_set__") {
            let field = Name {
                text: "__index_set__".into(),
                span: object.span.clone(),
            };
            let Some((sig, env)) = self.w.method(&ty, &field, &self.scope, true) else {
                return Ty::Error;
            };
            let sig = self.prepare(sig, env, &[], &target.span);
            let [_, (_, idx), (_, value)] = sig.inputs.as_slice() else {
                return Ty::Error;
            };
            self.expr(index, Some(idx));
            self.plans.entry(site).or_default().operator = true;
            self.infer.resolve(value)
        } else {
            self.index(&ty, index, &target.span)
        };
        self.expressions.insert(site, result.clone());
        result
    }
    pub(crate) fn operator(
        &mut self,
        ty: &Ty,
        name: &str,
        receiver: &Expr,
        operands: &[&Expr],
        hint: Option<&Ty>,
        span: &Span,
    ) -> Ty {
        let args = operands
            .iter()
            .map(|&x| Argument {
                name: None,
                mode: Borrow::Value,
                value: x.clone(),
                span: x.span.clone(),
            })
            .collect::<Vec<_>>();
        self.operator_call(ty, name, receiver, &args, &[], hint, span)
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn operator_call(
        &mut self,
        ty: &Ty,
        name: &str,
        receiver: &Expr,
        args: &[Argument],
        explicit: &[Type],
        hint: Option<&Ty>,
        span: &Span,
    ) -> Ty {
        let field = Name {
            text: name.into(),
            span: receiver.span.clone(),
        };
        let Some((sig, env)) = self.w.method(ty, &field, &self.scope, true) else {
            return Ty::Error;
        };
        let sig = self.prepare(sig, env, explicit, span);
        let result = self.apply(sig, Some(receiver), args, hint, span);
        self.plans
            .entry((span.start, span.end))
            .or_default()
            .operator = true;
        result
    }

    pub(crate) fn resolve_display(&mut self, ty: &Ty, expr: &Expr) {
        if !self.w.has_operator(ty, "__str__") {
            return;
        }
        let field = Name {
            text: "__str__".into(),
            span: expr.span.clone(),
        };
        if let Some((sig, env)) = self.w.method(ty, &field, &self.scope, true) {
            let start = self.calls.len();
            self.prepare(sig, env, &[], &expr.span);
            self.displays.extend(self.calls.drain(start..));
        }
    }
}

/// 一种具体类型在整个程序中保持同一调用约定。动态容器和枚举按字存储拥有的
/// ARC 句柄，所以已逃逸的普通结构体不能启用小对象栈优化。
pub(crate) fn protect_escaping_records(a: &mut Analysis) {
    let mut stored = BTreeSet::new();
    for l in a.layouts.values() {
        if let Ty::Named(name, args) = &l.ty {
            if l.fields.is_empty() && name != "Array" {
                stored.extend(args.iter().map(ToString::to_string));
            }
        }
        stored.extend(l.variants.values().flatten().map(ToString::to_string));
    }
    for id in stored {
        if let Some(l) = a.layouts.get_mut(&id) {
            l.stack_candidate = false;
        }
    }
}
