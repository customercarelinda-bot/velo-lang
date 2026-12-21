//! 元组是固定宽度的积类型。并行赋值先解析旧作用域中的全部右值，再提交绑定。
use super::*;
use crate::body::Body;
use velo_ast::ExprKind as E;

impl Ty {
    pub fn tuple(items: Vec<Ty>) -> Self {
        Ty::Named(format!("$Tuple{}", items.len()), items)
    }

    pub fn tuple_fields(&self) -> Option<&[Ty]> {
        match self {
            Self::Named(name, items) if name.starts_with("$Tuple") => Some(items),
            _ => None,
        }
    }
}

enum Place {
    Ignore,
    New,
    Existing(Ty, Option<usize>),
}

impl Body<'_, '_> {
    pub(crate) fn tuple_expr(&mut self, items: &[Expr], hint: Option<&Ty>) -> Ty {
        let hints = hint.and_then(Ty::tuple_fields);
        Ty::tuple(
            items
                .iter()
                .enumerate()
                .map(|(i, e)| self.by_value(e, hints.and_then(|types| types.get(i))))
                .collect(),
        )
    }

    fn tuple_place(&mut self, target: &Expr, declaration: bool) -> Place {
        if let E::Name(name) = &target.kind {
            if name.text == "_" {
                return Place::Ignore;
            }
            if declaration || self.fresh_binding(name) {
                return Place::New;
            }
            if let Some(id) = self.lookup(&name.text) {
                self.names
                    .insert(name.span.start, self.locals[id].name.span.start);
                let ty = self.locals[id].ty.clone();
                self.expressions
                    .insert((target.span.start, target.span.end), ty.clone());
                return Place::Existing(ty, Some(id));
            }
        }
        if declaration || !matches!(target.kind, E::Index { .. } | E::Member { .. } | E::Name(_)) {
            self.w.error(
                &target.span,
                "无效的解包目标 / Invalid unpacking target",
                "声明时使用名称，赋值时使用可写位置，或使用 _ 忽略 / Use a name, a writable place or _",
            );
            return Place::Ignore;
        }
        Place::Existing(self.assignment_type(target), None)
    }

    pub(crate) fn multi_assign(&mut self, mutable: Option<bool>, targets: &[Expr], value: &Expr) {
        let mut seen = BTreeSet::new();
        let places: Vec<_> = targets
            .iter()
            .map(|target| {
                if let E::Name(name) = &target.kind {
                    if name.text != "_" && !seen.insert(&name.text) {
                        self.w.duplicate(name);
                        return Place::Ignore;
                    }
                }
                self.tuple_place(target, mutable.is_some())
            })
            .collect();

        let hint = |place: &Place| match place {
            Place::Existing(ty, _) => Some(ty.clone()),
            _ => None,
        };
        // A partially new LHS still constrains numeric literals on the RHS.
        let (ty, sources) = if let E::Tuple(items) = &value.kind {
            let types = items
                .iter()
                .enumerate()
                .map(|(i, item)| self.by_value(item, places.get(i).and_then(hint).as_ref()))
                .collect();
            let ty = Ty::tuple(types);
            self.expressions
                .insert((value.span.start, value.span.end), ty.clone());
            (ty, items.as_slice())
        } else {
            let expected = places
                .iter()
                .map(hint)
                .collect::<Option<Vec<_>>>()
                .map(Ty::tuple);
            // A Vec has a runtime length. Its element type constrains each
            // destination separately, never the tuple as a whole.
            let actual = self.by_value(value, None);
            if actual.args("Vec").is_none() {
                if let Some(expected) = &expected {
                    self.infer.unify(expected, &actual);
                }
            }
            (self.infer.resolve(&actual), &[][..])
        };
        let elements;
        let types = if let Some([element]) = ty.args("Vec") {
            elements = vec![element.clone(); targets.len()];
            elements.as_slice()
        } else {
            ty.tuple_fields().unwrap_or_default()
        };
        if ty != Ty::Error && types.len() != targets.len() {
            let count = targets.len();
            self.w.error(
                &value.span,
                format!("无法将 {ty} 解包为 {count} 项 / Cannot unpack {ty} into {count} fields"),
                "让目标数量与右侧元组元素数量一致 / Match the number of targets to the tuple arity",
            );
        }
        // Check every old place before new declarations can shadow its owner.
        for (target, place) in targets.iter().zip(&places) {
            if matches!(place, Place::Existing(..)) {
                self.require_assignment(target);
            }
        }
        let owners = self.unpack_sources(value, targets.len());
        for (i, ((target, place), owner)) in targets.iter().zip(places).zip(owners).enumerate() {
            let actual = types.get(i).unwrap_or(&Ty::Error);
            let id = match place {
                Place::Ignore => continue,
                Place::New => {
                    let E::Name(name) = &target.kind else {
                        continue;
                    };
                    self.declare(name, actual.clone(), mutable.unwrap_or(false))
                }
                Place::Existing(expected, id) => {
                    if sources.is_empty() {
                        self.expect(&expected, actual, &target.span);
                    }
                    let Some(id) = id else { continue };
                    self.moved.remove(&id);
                    id
                }
            };
            self.track_source(id, owner, actual);
        }
    }
}
