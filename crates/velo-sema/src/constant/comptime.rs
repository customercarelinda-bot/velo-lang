//! 与常量求值器共享数值溢出、短路和资源预算。只解释纯 AST，不调用宿主代码。
use super::*;
use crate::{bind, types::Subst};
use velo_ast::{Argument, Borrow, Type};

#[derive(Default)]
pub(super) struct Frame {
    pub locals: BTreeMap<String, V>,
    pub types: Subst,
    pub mutable: BTreeSet<String>,
    /// 阻止同名的模块常量绕过函数局部变量的遮蔽。
    pub runtime_names: BTreeSet<String>,
}

pub(super) fn invalid(span: &Span) -> Diagnostic {
    error(
        span,
        "编译期调用的实参与形参不符 / Invalid comptime arguments",
        "检查名称、顺序、数量及实参类型 / Check argument names, order, count and types",
    )
}

pub(super) fn dummy(ty: &Ty, at: &Span) -> Result<V> {
    Ok(match ty {
        Ty::Int => V::Int(0),
        Ty::UInt => V::UInt(0),
        Ty::Float => V::Float(0.),
        Ty::Char => V::Char('\0'),
        Ty::String => V::String(String::new()),
        Ty::Bool => V::Bool(false),
        Ty::Unit => V::Unit,
        _ => return Err(non_constant(at)),
    })
}

impl Evaluator<'_> {
    pub(super) fn call(
        &mut self,
        callee: &Expr,
        args: &[Argument],
        type_args: &[Type],
        run: bool,
        depth: usize,
        at: &Span,
    ) -> Result<V> {
        if let E::Member { object, field } = &callee.kind {
            if field.text == "len" && args.is_empty() && type_args.is_empty() {
                let value = self.expr(object, false, run, depth)?;
                return self.field(&value, field);
            }
        }
        let raw = path(callee).ok_or_else(|| non_constant(at))?;
        if self.frame.locals.contains_key(&raw) {
            return Err(non_constant(at));
        }
        let id = self
            .names
            .resolve(callee.span.start, &raw)
            .map_err(|_| non_constant(at))?;
        if let Some(def) = self.records.get(&id) {
            if matches!(def.item.kind, ItemKind::Struct { .. }) {
                return self.construct(&id, def, args, type_args, run, depth, at);
            }
        }
        let (sig, f) = self
            .functions
            .get(&id)
            .filter(|(s, _)| s.comptime && !s.is_async && !s.receiver)
            .ok_or_else(|| non_constant(at))?;
        if let Some(trace) = self.trace {
            trace.borrow_mut().insert(id.clone());
        }
        if !type_args.is_empty() && type_args.len() != sig.generics.len() {
            return Err(invalid(at));
        }
        let mut frame = Frame::default();
        for (name, ty) in sig.generics.iter().zip(type_args) {
            frame.types.insert(
                name.clone(),
                self.type_argument(ty, name.starts_with('#'), depth)?,
            );
        }
        let mut named = false;
        for (index, arg) in args.iter().enumerate() {
            let slot = if let Some(n) = &arg.name {
                named = true;
                sig.params
                    .iter()
                    .position(|p| p.name.text == n.text)
                    .ok_or_else(|| invalid(&n.span))?
            } else if named {
                return Err(invalid(&arg.span));
            } else {
                index
            };
            let (mode, expected) = sig.inputs.get(slot).ok_or_else(|| invalid(&arg.span))?;
            let name = &sig.params[slot].name.text;
            if frame.locals.contains_key(name)
                || *mode == Borrow::RefMut
                || (*mode != arg.mode && !(*mode == Borrow::Ref && arg.mode == Borrow::Value))
            {
                return Err(invalid(&arg.span));
            }
            let hint = expected.subst(&frame.types);
            let value = if run && hint.concrete() {
                self.initializer(&arg.value, &hint, depth)?
            } else {
                self.expr(&arg.value, hint == Ty::UInt, run, depth)?
            };
            let actual = value.ty().ok_or_else(|| invalid(&arg.span))?;
            if !bind(expected, &actual, &mut frame.types) {
                return Err(conflict(&arg.span, &expected.subst(&frame.types), &actual));
            }
            frame.locals.insert(name.clone(), value);
        }
        for (p, (_, ty)) in sig.params.iter().zip(&sig.inputs) {
            if !frame.locals.contains_key(&p.name.text) {
                let expr = p.default.as_ref().ok_or_else(|| invalid(at))?;
                let outer = std::mem::take(&mut self.frame);
                let result = self.initializer(expr, &ty.subst(&frame.types), depth);
                self.frame = outer;
                frame.locals.insert(p.name.text.clone(), result?);
            }
        }
        let ts = sig
            .generics
            .iter()
            .map(|g| frame.types.get(g).cloned().ok_or_else(|| invalid(at)))
            .collect::<Result<Vec<_>>>()?;
        if !ts.is_empty() {
            self.uses.entry((id, ts)).or_insert_with(|| at.clone());
        }
        let result = sig.result.subst(&frame.types);
        if !run {
            return dummy(&result, at);
        }
        let outer = std::mem::replace(&mut self.frame, frame);
        let value = self.run_block(&f.body, Some(&result), depth);
        self.frame = outer;
        let value = value?;
        if value.ty().as_ref() != Some(&result) {
            return Err(mismatch(at));
        }
        Ok(value)
    }
}
