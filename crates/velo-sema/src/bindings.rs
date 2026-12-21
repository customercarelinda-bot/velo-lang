//! 以声明处名字解析实参，保留源顺序，直到 SSA 调用指令才排列 ABI 槽位。
use super::body::Body;
use super::*;

impl World<'_> {
    pub(crate) fn shared_input(&self, t: &Ty) -> bool {
        let Ty::Named(n, _) = t else {
            return false;
        };
        matches!(
            n.as_str(),
            "Vec"
                | "Array"
                | "Map"
                | "Slice"
                | "std.collections.Set"
                | "std.collections.Deque"
                | "std.collections.PriorityQueue"
        ) || self
            .defs
            .get(n)
            .is_some_and(|d| matches!(d.item.kind, ItemKind::Struct { .. }))
    }
    pub(crate) fn defaults_for(&mut self, sig: &Sig) {
        let mut optional = false;
        for (p, (mode, ty)) in sig.params.iter().zip(&sig.inputs) {
            if let Some(expr) = &p.default {
                optional = true;
                if *mode == Borrow::RefMut || p.ty.is_none() {
                    self.error(&p.span,"可写参数或接收者不能有默认值 / Invalid default for mutable parameter or receiver","传入可写位置 / Supply a writable place");
                    continue;
                }
                match constant::default_value(self, expr, ty) {
                    Ok(v) => {
                        self.defaults.insert(p.name.span.start, v);
                    }
                    Err(d) => self.out.diagnostics.push(d),
                }
            } else if optional {
                self.error(
                    &p.span,
                    "必填参数不能在默认参数之后 / Required parameter after default",
                    "把必填参数移到前面 / Put required parameters first",
                );
            }
        }
    }
}

impl Body<'_, '_> {
    pub(crate) fn fresh_binding(&self, n: &Name) -> bool {
        self.lookup(&n.text).is_none()
            && !self.scope.types.contains_key(&format!("#{}", n.text))
            && self.nested_function(&n.text).is_none()
            && !prelude::predefined(&n.text)
            && self.w.names.resolve(n.span.start, &n.text).is_err()
    }
    pub(crate) fn bind_args(&mut self, sig: &Sig, args: &[Argument], span: &Span) -> CallPlan {
        let offset = usize::from(sig.receiver);
        let mut plan = CallPlan::default();
        let mut used = vec![false; sig.inputs.len()];
        if sig.receiver {
            plan.slots.push(0);
            used[0] = true;
        }
        let mut named = false;
        let mut invalid = false;
        for (i, arg) in args.iter().enumerate() {
            let slot = if let Some(label) = &arg.name {
                named = true;
                let at = sig
                    .params
                    .iter()
                    .position(|p| p.name.text == label.text)
                    .or_else(|| {
                        self.w
                            .defs
                            .get(&sig.id)?
                            .fields
                            .iter()
                            .position(|(n, _, _)| n.text == label.text)
                    });
                match at.filter(|j| *j >= offset) {
                    Some(j) => j,
                    None => {
                        self.w.error(
                            &label.span,
                            format!("未知参数 {} / Unknown argument {}", label.text, label.text),
                            "核对参数名 / Check the parameter label",
                        );
                        invalid = true;
                        usize::MAX
                    }
                }
            } else {
                if named {
                    self.w.error(
                        &arg.span,
                        "位置实参不能跟在命名实参后 / Positional argument after named argument",
                        "把位置实参放在前面 / Put positional arguments first",
                    );
                    invalid = true;
                }
                offset + i
            };
            if let Some(seen) = used.get_mut(slot) {
                if *seen {
                    self.w.error(
                        &arg.span,
                        "参数重复 / Duplicate argument",
                        "每个形参只传一次 / Specify each argument once",
                    );
                    invalid = true;
                }
                *seen = true;
            }
            plan.slots.push(slot);
        }
        let mut missing = false;
        for (i, supplied) in used.iter().enumerate() {
            if *supplied {
                continue;
            }
            if let Some(v) = sig
                .params
                .get(i)
                .and_then(|p| self.w.defaults.get(&p.name.span.start))
            {
                plan.defaults.push((i, v.clone()));
            } else {
                missing = true;
            }
        }
        let n = sig.inputs.len() - offset;
        if !invalid && (missing || args.len() > n) {
            self.w.error(
                span,
                format!(
                    "参数数量不符，需要 {n} 个，实际 {} 个 / Expected {n} arguments, found {}",
                    args.len(),
                    args.len()
                ),
                "提供所有必填参数并核对参数个数 / Supply all required arguments",
            );
        }
        plan
    }
}
