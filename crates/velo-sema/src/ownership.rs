//! 以局部声明编号跟踪直接别名和切片借用。最后一次读取之后的写入仍然合法。
use super::*;
use crate::body::Body;
use velo_ast::ExprKind as E;

#[derive(Default)]
pub(crate) struct Access {
    pub mutable_parameters: BTreeSet<usize>,
    pub drop_receiver: Option<usize>,
    /// defer 执行前，该层及外层绑定必须保持有效。
    pub deferred: BTreeMap<usize, usize>,
    pub raises: Vec<BTreeSet<usize>>,
    loops: Vec<LoopMoves>,
    move_sites: BTreeMap<usize, Span>,
    sources: BTreeMap<usize, usize>,
    tuple_sources: BTreeMap<usize, Vec<Option<BindingSource>>>,
    // 新向量本身可写，但其元素可能来自只读借用。深度表示还需几次下标或迭代。
    borrowed_elements: BTreeMap<usize, usize>,
    comprehension_depth: BTreeMap<(usize, usize), usize>,
    reads: Vec<(usize, usize)>,
    loans: Vec<(usize, usize, usize)>,
    writes: Vec<(Option<usize>, Span)>,
}

struct LoopMoves {
    outer: usize,
    entry: BTreeSet<usize>,
    exits: BTreeSet<usize>,
}

impl Access {
    pub(super) fn transferred_bindings(&self, locals: &[Local]) -> BTreeSet<usize> {
        self.move_sites
            .keys()
            .map(|&i| locals[i].name.span.start)
            .collect()
    }
    pub fn read(&mut self, id: usize, span: &Span) {
        self.reads.push((id, span.start));
    }
    pub fn begin_closure(&self, count: usize) -> (usize, usize) {
        (self.reads.len(), count)
    }
    pub fn end_closure(&self, (first, limit): (usize, usize)) -> BTreeSet<usize> {
        self.reads[first..]
            .iter()
            .filter_map(|(id, _)| (*id < limit).then_some(*id))
            .collect()
    }
    pub fn owner(&self, id: usize) -> usize {
        self.sources.get(&id).copied().unwrap_or(id)
    }
    pub fn write(&mut self, id: usize, span: &Span) {
        self.writes.push((Some(self.owner(id)), span.clone()));
    }
    pub fn begin_map_iteration(&self, id: usize) -> (usize, usize) {
        (self.owner(id), self.writes.len())
    }
    pub fn map_write_since(&self, (owner, first): (usize, usize)) -> Option<&Span> {
        self.writes[first..]
            .iter()
            .find_map(|(target, span)| (*target == Some(owner)).then_some(span))
    }
    pub fn suspend(&mut self, span: &Span) {
        self.writes.push((None, span.clone()));
    }

    pub fn validate(self, w: &mut World<'_>) {
        if self.loans.is_empty() {
            return;
        }
        let mut uses: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (id, at) in self.reads {
            uses.entry(id).or_default().insert(at);
        }
        let mut next_binding = BTreeMap::new();
        for (owner, slice, begin) in self.loans.into_iter().rev() {
            let limit = next_binding.insert(slice, begin).unwrap_or(usize::MAX);
            let Some(&end) = uses
                .get(&slice)
                .and_then(|reads| reads.range(..limit).next_back())
            else {
                continue;
            };
            for (target, span) in &self.writes {
                if span.start <= begin || span.start >= end {
                    continue;
                }
                match target{
                    Some(id) if *id==owner=>w.error(span,"切片仍在使用，不能修改或移动所有者 / Cannot mutate or move a borrowed slice owner",
                        "将写入移到切片的最后一次使用之后 / Mutate after the slice's last use"),
                    None=>w.error(span,"切片借用跨越挂起点 / Slice borrow crosses suspension",
                        "在挂起前结束借用，或在恢复后重新切片 / Recreate the slice after suspension"),
                    _=>{}
                }
            }
        }
    }
}

impl World<'_> {
    pub fn linear(&self, t: &Ty) -> bool {
        fn visit(w: &World<'_>, t: &Ty, seen: &mut BTreeSet<String>) -> bool {
            let Ty::Named(n, args) = t else {
                return false;
            };
            if matches!(n.as_str(), "Future" | "Task" | "Iterator") {
                return true;
            }
            if w.reference(t) {
                return false;
            }
            if let Some(def) = w.defs.get(n) {
                if !seen.insert(n.clone()) {
                    return false;
                }
                let env = def
                    .params
                    .iter()
                    .cloned()
                    .zip(args.iter().cloned())
                    .collect();
                let result = def
                    .fields
                    .iter()
                    .map(|(_, _, t)| t)
                    .chain(def.variants.values().flatten())
                    .any(|field| visit(w, &field.subst(&env), seen));
                seen.remove(n);
                return result;
            }
            args.iter().any(|arg| visit(w, arg, seen))
        }
        visit(self, t, &mut BTreeSet::new())
    }
}

impl Body<'_, '_> {
    pub(super) fn require_assignment(&mut self, place: &Expr) {
        self.require_write(place, false);
        let mut dst = place;
        while let E::Group(inner) = &dst.kind {
            dst = inner;
        }
        if let (E::Name(name), Some(receiver)) = (&dst.kind, self.access.drop_receiver) {
            if self.lookup(&name.text) == Some(receiver) {
                self.w.error(
                    &place.span,
                    "不能在析构期间重新绑定 self / Cannot replace self in __drop__",
                    "仅修改字段或释放持有的资源 / Modify fields or release the held resources",
                );
            }
        }
    }

    pub(super) fn begin_move_loop(&mut self, outer: usize) {
        self.access.loops.push(LoopMoves {
            outer,
            entry: self.moved.clone(),
            exits: BTreeSet::new(),
        });
    }

    /// break 送往循环出口，continue 和自然回边则必须保证下一轮的所有权仍然有效。
    pub(super) fn loop_move_edge(&mut self, exits: bool) {
        let Some(state) = self.access.loops.last_mut() else {
            return;
        };
        if exits {
            state.exits.extend(self.moved.iter().copied());
            return;
        }
        for &id in self.moved.difference(&state.entry) {
            if id < state.outer
                && matches!(self.locals[id].ty, Ty::String | Ty::Named(..) | Ty::Fn(..))
            {
                let at = self
                    .access
                    .move_sites
                    .get(&id)
                    .unwrap_or(&self.locals[id].name.span);
                self.w.error(
                    at,
                    "循环可能重复转移外层资源 / Cannot repeatedly move an outer resource",
                    "在下一轮前重新赋值，或在转移后退出循环 / Reinitialize the resource or exit the loop after moving it",
                );
            }
        }
    }

    pub(super) fn end_move_loop(&mut self, body: &Block, zero_iterations: bool) {
        let next = crate::body::falls_through(body);
        if next {
            self.loop_move_edge(false);
        }
        let state = self.access.loops.pop().unwrap();
        if !next || !zero_iterations {
            self.moved.clear();
        }
        if zero_iterations {
            self.moved.extend(state.entry);
        }
        self.moved.extend(state.exits);
    }

    pub fn by_value(&mut self, value: &Expr, hint: Option<&Ty>) -> Ty {
        let t = self.expr(value, hint);
        if self.w.linear(&t) {
            if let Some(id) = self.root(value) {
                self.transfer(id, &value.span);
            }
        }
        t
    }

    pub fn transfer(&mut self, id: usize, span: &Span) {
        if self.read_only.contains(&id)
            || (self.access.mutable_parameters.contains(&id)
                && self.w.has_operator(&self.locals[id].ty, "__drop__"))
        {
            self.w.error(
                span,
                "不可转移借用值 / Cannot move out of a borrow",
                "传入拥有所有权的值 / Pass an owned value",
            );
        }
        if self.access.deferred.contains_key(&id) {
            self.w.error(
                span,
                "defer 仍需使用该值 / Cannot move a value used by defer",
                "在转移所有权前执行清理，或在内层作用域使用 defer / Finish deferred uses before moving the value",
            );
        }
        self.access.write(id, span);
        self.access.move_sites.insert(id, span.clone());
        self.moved.insert(id);
    }

    pub fn track_binding(&mut self, id: usize, expr: &Expr, t: &Ty) {
        let source = self.binding_source(expr);
        self.track_source(id, source, t);
    }

    pub(crate) fn borrowed_depth(&self, expr: &Expr) -> Option<usize> {
        if matches!(
            self.expressions.get(&(expr.span.start, expr.span.end)),
            Some(Ty::Bool | Ty::Char | Ty::Int | Ty::UInt | Ty::Float | Ty::Unit | Ty::String)
        ) {
            return None;
        }
        self.binding_source(expr)?.borrowed_depth()
    }

    pub(crate) fn track_comprehension(&mut self, expr: &Expr, value: &Expr) {
        if let Some(depth) = self.borrowed_depth(value) {
            self.access
                .comprehension_depth
                .insert((expr.span.start, expr.span.end), depth + 1);
        }
    }

    /// Preserve the owner from the old environment during a parallel assignment.
    fn binding_source(&self, expr: &Expr) -> Option<BindingSource> {
        let mut value = expr;
        while let E::Group(inner)
        | E::Unary {
            op: UnaryOp::Move,
            operand: inner,
        } = &value.kind
        {
            value = inner;
        }
        if let E::Tuple(items) = &value.kind {
            return Some(BindingSource::Tuple(
                items.iter().map(|item| self.binding_source(item)).collect(),
            ));
        }
        match &value.kind {
            E::Comprehension { .. } => {
                return self
                    .access
                    .comprehension_depth
                    .get(&(value.span.start, value.span.end))
                    .copied()
                    .map(BindingSource::Nested);
            }
            E::Vector(items) => {
                return items
                    .iter()
                    .filter_map(|item| self.borrowed_depth(item))
                    .min()
                    .map(|n| BindingSource::Nested(n + 1));
            }
            E::Dictionary(items) => {
                return items
                    .iter()
                    .filter_map(|(_, item)| self.borrowed_depth(item))
                    .min()
                    .map(|n| BindingSource::Nested(n + 1));
            }
            E::Binary {
                op: BinaryOp::Mul,
                left,
                ..
            } if matches!(left.kind, E::Vector(_)) => {
                return self.binding_source(left);
            }
            E::Index { object, .. } => {
                if let Some(depth) = self.borrowed_depth(object) {
                    return Some(BindingSource::Nested(depth.saturating_sub(1)));
                }
            }
            _ => {}
        }
        let mut src = value;
        while let E::Slice { object, .. } = &src.kind {
            src = object;
        }
        let source = self.root(src)?;
        if let Some(items) = self.access.tuple_sources.get(&source) {
            return Some(BindingSource::Tuple(items.clone()));
        }
        let owner = self.access.owner(source);
        Some(BindingSource::Alias {
            owner,
            at: value.span.start,
            read_only: if self.read_only.contains(&source) || self.read_only.contains(&owner) {
                Some(0)
            } else {
                self.access.borrowed_elements.get(&source).copied()
            },
        })
    }

    pub(crate) fn unpack_sources(&self, expr: &Expr, count: usize) -> Vec<Option<BindingSource>> {
        match self.binding_source(expr) {
            Some(BindingSource::Tuple(mut items)) => {
                items.resize(count, None);
                items
            }
            source => vec![source; count],
        }
    }

    pub(crate) fn track_source(&mut self, id: usize, source: Option<BindingSource>, t: &Ty) {
        if let Some(types) = t.tuple_fields() {
            let fields = match source {
                Some(BindingSource::Tuple(fields)) => fields,
                alias => vec![alias; types.len()],
            };
            self.access.tuple_sources.insert(id, fields);
            return;
        }
        if self.w.reference(t) || t.args("Slice").is_some() {
            match source.as_ref().and_then(BindingSource::borrowed_depth) {
                Some(0) => {
                    self.read_only.insert(id);
                }
                Some(depth) => {
                    self.access.borrowed_elements.insert(id, depth);
                }
                None => {}
            }
        }
        let Some(BindingSource::Alias { owner, at, .. }) = source else {
            return;
        };
        if t.args("Slice").is_some() {
            self.access.loans.push((owner, id, at));
            self.access.sources.insert(id, owner);
        } else if self.w.reference(t) {
            self.access.sources.insert(id, owner);
        }
    }
}

#[derive(Clone)]
pub(crate) enum BindingSource {
    Tuple(Vec<Option<BindingSource>>),
    Nested(usize),
    Alias {
        owner: usize,
        at: usize,
        read_only: Option<usize>,
    },
}

impl BindingSource {
    fn borrowed_depth(&self) -> Option<usize> {
        match self {
            Self::Alias { read_only, .. } => *read_only,
            Self::Nested(depth) => Some(*depth),
            Self::Tuple(items) => items
                .iter()
                .flatten()
                .filter_map(Self::borrowed_depth)
                .min(),
        }
    }
}
