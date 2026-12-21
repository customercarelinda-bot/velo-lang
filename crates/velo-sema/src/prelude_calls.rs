//! Overloads whose arity or result depends on the input representation.
use super::*;
use crate::body::Body;

impl Body<'_, '_> {
    pub(super) fn prelude_call(
        &mut self,
        id: &str,
        types: &[Type],
        args: &[Argument],
        hint: Option<&Ty>,
        span: &Span,
    ) -> Option<Ty> {
        let mut id = match id {
            // Give a single untyped [] the same display context as one item
            // of a variadic print. Keep explicitly typed calls generic.
            "std.io.print" | "std.io.println"
                if args.len() != 1
                    || (types.is_empty()
                        && args[0].name.is_none()
                        && matches!(&args[0].value.kind, ExprKind::Vector(v) if v.is_empty())) =>
            {
                "$print"
            }
            "$len" | "$abs" | "$sum" | "$min" | "$max" => id,
            "std.prelude.pow" if args.len() == 2 && args.iter().all(|a| a.name.is_none()) => "$pow",
            _ => return None,
        };
        let variadic = matches!(id, "$min" | "$max");
        if !types.is_empty() {
            self.w.arity(span, 0, types.len());
        }
        if id != "$print" && id != "$pow" && (args.is_empty() || (!variadic && args.len() != 1)) {
            self.w.error(
                span,
                "内置函数的参数数量不符 / Incorrect builtin arity",
                "检查参数数量 / Check the argument count",
            );
            return Some(Ty::Error);
        }
        let mut ts = vec![];
        for arg in args {
            if arg.name.is_some() || arg.mode != Borrow::Value {
                self.w.error(
                    &arg.span,
                    "此处需要位置参数 / Expected a positional argument",
                    "省略参数名与借用标记 / Omit labels and borrow markers",
                );
            }
            let expected = if id == "$print" || id == "$len" {
                None
            } else if let Some(first) = ts.first() {
                Some(first)
            } else if id == "$abs" || variadic && args.len() > 1 {
                hint
            } else {
                None
            };
            // An unannotated empty literal has no element to constrain it.
            let empty = matches!(&arg.value.kind, ExprKind::Vector(items) if items.is_empty());
            let fallback = (empty && matches!(id, "$len" | "$sum" | "$print")).then(|| {
                named(
                    "Vec",
                    vec![
                        hint.filter(|t| id == "$sum" && matches!(t, Ty::Float | Ty::UInt))
                            .cloned()
                            .unwrap_or(Ty::Int),
                    ],
                )
            });
            let t = self.expr(&arg.value, expected.or(fallback.as_ref()));
            if id == "$print" {
                self.resolve_display(&t, &arg.value);
                self.checks
                    .push((t.clone(), named("Display", vec![]), arg.span.clone()));
            }
            ts.push(t);
        }
        let output = if id == "$print" {
            Ty::Unit
        } else {
            let first = self.infer.resolve(&ts[0]);
            let seq = first
                .args("Vec")
                .or_else(|| first.args("Slice"))
                .or_else(|| first.args("Array"));
            let item = if args.len() == 1 {
                seq.and_then(|xs| xs.first())
            } else {
                None
            };
            let scalar = item.unwrap_or(&first);
            let numeric = matches!(scalar, Ty::Int | Ty::UInt | Ty::Float);
            match id {
                "$len" if seq.is_some() || first == Ty::String || first.args("Map").is_some() => {
                    Ty::Int
                }
                "$len" if matches!(first, Ty::Named(..) | Ty::Param(_)) => {
                    // Reuse the ordinary method search, including visibility,
                    // generic bounds and dependencies recorded for incremental checks.
                    let field = Name {
                        text: "len".into(),
                        span: span.clone(),
                    };
                    let Some((sig, env)) = self.w.method(&first, &field, &self.scope, true) else {
                        return Some(Ty::Error);
                    };
                    let sig = self.prepare(sig, env, &[], span);
                    if sig.inputs.len() != 1
                        || sig.inputs[0].0 == Borrow::RefMut
                        || sig.output() != Ty::Int
                    {
                        self.w.error(span, "无效的长度方法 / Invalid len method", "需要只读、无额外参数且返回 Int 的 len 方法 / Expected a read-only len() -> Int");
                        return Some(Ty::Error);
                    }
                    return Some(self.apply(sig, Some(&args[0].value), &[], hint, span));
                }
                "$abs" if numeric && item.is_none() => first.clone(),
                "$pow" if first == Ty::Int => {
                    id = "std.prelude.pow";
                    Ty::Int
                }
                "$pow" if first == Ty::Float => Ty::Float,
                "$sum" if numeric && item.is_some() => scalar.clone(),
                "$min" | "$max"
                    if (item.is_some() || args.len() > 1)
                        && (numeric || matches!(scalar, Ty::String | Ty::Char)) =>
                {
                    scalar.clone()
                }
                _ => {
                    if !matches!(first, Ty::Error) {
                        self.w.error(span, format!("{} 参数类型不兼容 / Invalid operand {first} for {}", &id[1..], &id[1..]),
                            "检查集合的元素类型及参数数量 / Check element type and number of arguments");
                    }
                    Ty::Error
                }
            }
        };
        self.calls.push((span.clone(), id.into(), vec![]));
        Some(output)
    }
}
