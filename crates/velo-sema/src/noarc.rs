//! Affine ownership and the provenance of non-owning values. A place is keyed
//! by its declaration, never by its spelling, so shadowing cannot end a loan.
//! Keep regions out of the ABI type: lifetime checking finishes before SSA.
use super::*;
use velo_ast::{ExprKind as E, StmtKind as S, UnaryOp as U};
mod expressions;

type Key = usize;
type Calls = BTreeMap<(usize, usize), String>;

pub(super) fn implicit_views(sig: &mut Sig) {
    if !sig.hints.noarc {
        return;
    }
    for ((mode, ty), param) in sig.inputs.iter_mut().zip(sig.params.iter()) {
        if *mode == Borrow::Value && !param.owned && resource(ty) {
            *mode = Borrow::Ref;
        }
    }
}

pub(super) fn borrowed_fields(item: &Item) -> BTreeSet<String> {
    fields(item)
        .iter()
        .filter(|field| borrowed(&field.ty).is_some())
        .map(|f| f.name.text.clone())
        .collect()
}
fn fields(item: &Item) -> &[Field] {
    match &item.kind {
        ItemKind::Struct { fields, .. } | ItemKind::Class { fields, .. } => fields,
        _ => &[],
    }
}
fn borrowed(ty: &Type) -> Option<(Borrow, Option<&str>)> {
    if let TypeKind::Borrow { mode, region, .. } = &ty.kind {
        Some((*mode, region.as_ref().map(|n| n.text.as_str())))
    } else {
        None
    }
}
pub(super) fn explicit(expr: &Expr) -> Option<Borrow> {
    match &expr.kind {
        E::Unary { op: U::Ref, .. } => Some(Borrow::Ref),
        E::Unary { op: U::RefMut, .. } => Some(Borrow::RefMut),
        E::Group(e) => explicit(e),
        _ => None,
    }
}
fn moved(expr: &Expr) -> bool {
    match &expr.kind {
        E::Unary { op: U::Move, .. } => true,
        E::Group(e) => moved(e),
        _ => false,
    }
}
fn resource(ty: &Ty) -> bool {
    matches!(ty, Ty::String | Ty::Fn(..) | Ty::Named(..)) && ty.simd_scalar().is_none()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Life {
    Local,
    Input(Key),
    Region(Key),
}
#[derive(Clone, Copy, Debug)]
struct Place {
    root: Key,
    through: Key,
    life: Life,
    mode: Borrow,
}
impl Place {
    fn local(key: Key) -> Self {
        Self {
            root: key,
            through: key,
            life: Life::Local,
            mode: Borrow::Value,
        }
    }
    fn borrowed(self) -> bool {
        self.mode != Borrow::Value || self.life != Life::Local
    }
}
struct Loan {
    owner: Key,
    alias: Key,
    mutable: bool,
    until: usize,
}
struct Checker<'b, 'a> {
    world: &'b World<'a>,
    inst: &'b mut Instance,
    f: &'b Function,
    calls: &'b Calls,
    places: BTreeMap<Key, Place>,
    last: BTreeMap<Key, usize>,
    loans: Vec<Loan>,
    // A reference installed in a region object can be used via another
    // handle even after the constructor's last syntactic use.
    stored: BTreeMap<Key, (Key, Borrow)>,
    regions: Vec<Name>,
    loops: Vec<Span>,
    errors: Vec<Diagnostic>,
}

const LIFE: &str =
    "请在所有者或区域退出前完成访问 / Finish using the view before its owner or region exits";
const MOVE: &str = "使用 move 传递唯一拥有的值，或改用只读借用 / Transfer a unique owner with move or pass a read-only view";
const LOAN: &str =
    "在最后一次借用结束后访问原值 / End the previous borrow before accessing the owner";
const LABEL: &str = "用 ref[区域名] T 声明引用的来源 / Specify the source with ref[region] T";
const REGION: &str =
    "在同一个区域内构造节点或集合 / Construct nodes and collections in the same region";

pub(super) fn check(w: &mut World<'_>, f: &Function, inst: &mut Instance, calls: &Calls) {
    if f.external.is_some() {
        return;
    }
    let mut c = Checker {
        world: w,
        inst,
        f,
        calls,
        places: BTreeMap::new(),
        last: BTreeMap::new(),
        loans: vec![],
        stored: BTreeMap::new(),
        regions: vec![],
        loops: vec![],
        errors: vec![],
    };
    for (&at, &key) in &c.inst.names {
        c.last.insert(key, at);
    }
    for ((_, at), plan) in &c.inst.plans {
        for &key in &plan.captures {
            c.last
                .entry(key)
                .and_modify(|n| *n = (*n).max(*at))
                .or_insert(*at);
        }
    }
    for (i, p) in f.signature.params.iter().enumerate() {
        let key = p.name.span.start;
        let (mode, ty) = &c.inst.params[i];
        if p.owned && (p.mode != Borrow::Value || p.default.is_some() || p.ty.is_none()) {
            c.error(
                &p.span,
                "转移参数不能同时借用或使用默认值 / Invalid owned parameter",
                MOVE,
            );
            continue;
        }
        if !p.owned && (*mode != Borrow::Value || (c.inst.hints.noarc && resource(ty))) {
            c.places.insert(
                key,
                Place {
                    root: key,
                    through: key,
                    life: Life::Input(key),
                    mode: if *mode == Borrow::RefMut {
                        Borrow::RefMut
                    } else {
                        Borrow::Ref
                    },
                },
            );
        }
    }
    if c.inst.borrowed_result {
        c.validate_result();
    }
    c.block(&f.body);
    w.out.diagnostics.extend(c.errors);
}

fn source_param(sig: &Signature) -> Option<usize> {
    let (mode, label) = borrowed(sig.result.as_ref()?)?;
    let mut inputs = sig.params.iter().enumerate().filter_map(|(i, p)| {
        if p.owned || (mode == Borrow::RefMut && p.mode != Borrow::RefMut) {
            return None;
        }
        let tag = p.ty.as_ref().and_then(borrowed).and_then(|(_, n)| n);
        (p.mode != Borrow::Value && (label.is_none() || label == tag)).then_some(i)
    });
    let result = inputs.next()?;
    inputs.next().is_none().then_some(result)
}

impl Checker<'_, '_> {
    fn error(&mut self, span: &Span, message: &'static str, help: &'static str) {
        self.errors.push(Diagnostic {
            span: span.clone(),
            message: message.into(),
            help,
        });
    }
    fn validate_result(&mut self) {
        let sig = &self.f.signature;
        if source_param(sig).is_none() {
            self.error(
                &sig.span,
                "返回借用缺少唯一输入来源，可能悬垂 / Dangling or ambiguous borrowed result",
                LABEL,
            );
        } else if self.mutable_result() && !resource(&self.inst.result) {
            self.error(
                &sig.span,
                "标量可变借用不能按值返回 / Mutable scalar reference cannot be returned by value",
                "通过可变参数直接写入标量 / Update the scalar through its mutable parameter",
            );
        }
    }
    fn mutable_result(&self) -> bool {
        self.f
            .signature
            .result
            .as_ref()
            .and_then(borrowed)
            .is_some_and(|(m, _)| m == Borrow::RefMut)
    }
    fn guarded(&self) -> bool {
        self.inst.hints.noarc || !self.regions.is_empty()
    }
    fn ty(&self, e: &Expr) -> &Ty {
        self.inst
            .expressions
            .get(&(e.span.start, e.span.end))
            .unwrap_or(&Ty::Error)
    }
    fn at(&self, e: &Expr) -> Option<Key> {
        match &e.kind {
            E::Name(n) => self.inst.names.get(&n.span.start).copied(),
            E::Group(x)
            | E::Member { object: x, .. }
            | E::Index { object: x, .. }
            | E::Slice { object: x, .. }
            | E::Unary {
                operand: x,
                op: U::Ref | U::RefMut | U::Move,
            } => self.at(x),
            _ => None,
        }
    }
    fn place(&self, key: Key) -> Place {
        self.places
            .get(&key)
            .copied()
            .unwrap_or_else(|| Place::local(key))
    }
    fn access(&mut self, place: Place, at: &Span, write: bool) {
        if write
            && place.mode == Borrow::Ref
            && (self.inst.hints.noarc
                || matches!(place.life, Life::Region(_))
                || self.inst.borrows.contains_key(&place.through))
        {
            self.error(
                at,
                "不能写只读引用 / Cannot write through a shared reference",
                LOAN,
            );
        }
        let stored_conflict = self
            .stored
            .get(&place.root)
            .is_some_and(|(_, mode)| write || *mode == Borrow::RefMut);
        if stored_conflict
            || self.loans.iter().any(|l| {
                l.owner == place.root
                    && l.alias != place.through
                    && (at.start <= l.until
                        || self
                            .loops
                            .iter()
                            .any(|body| l.alias < body.start && body.contains(&l.until)))
                    && (write || l.mutable)
            })
        {
            self.error(
                at,
                "活跃借用冲突，独占写入与其他访问不能并存 / Conflicting active borrows",
                LOAN,
            );
        }
    }
    fn bind(&mut self, name: &Name, ty: Option<&Type>, value: &Expr) {
        let annotation = ty.and_then(borrowed);
        let mode = annotation.map(|a| a.0).or_else(|| explicit(value));
        let source = self.expr(value);
        let key = name.span.start;
        let managed = resource(self.ty(value));
        // The slice descriptor itself is an owned value. Retain its provenance
        // for escape checks without telling the backend to skip its cleanup.
        if matches!(&value.kind, E::Slice { .. })
            && self.ty(value).args("Slice").is_some()
            && self.guarded()
        {
            if let Some(p) = source {
                self.places.insert(
                    key,
                    Place {
                        mode: Borrow::Ref,
                        through: key,
                        ..p
                    },
                );
            } else {
                self.error(
                    &value.span,
                    "切片的所有者是临时值 / Slice of a temporary owner",
                    LIFE,
                );
            }
            return;
        }
        let Some(mut p) = source else {
            if mode.is_some() {
                self.error(
                    &value.span,
                    "临时值不能作为持久借用 / Borrow of temporary value",
                    LIFE,
                );
            }
            return;
        };
        if let Some((_, Some(label))) = annotation {
            let valid = match p.life {
                Life::Region(id) => self
                    .regions
                    .iter()
                    .any(|a| a.span.start == id && a.text == label),
                Life::Input(id) => self.f.signature.params.iter().any(|a| {
                    a.name.span.start == id
                        && a.ty
                            .as_ref()
                            .and_then(borrowed)
                            .is_some_and(|(_, n)| n == Some(label))
                }),
                Life::Local => false,
            };
            if !valid {
                self.error(
                    &name.span,
                    "借用与标注的区域不一致 / Region label mismatch",
                    LABEL,
                );
            }
        }
        let borrowed_call = matches!(value.kind, E::Call { .. }) && p.mode != Borrow::Value;
        let explicit_loan = mode.is_some() || borrowed_call;
        if explicit_loan {
            let mode = mode.unwrap_or(p.mode);
            if let Some(given) = explicit(value) {
                if mode != given {
                    self.error(
                        &value.span,
                        "借用的可变性不匹配 / Borrow mutability mismatch",
                        LOAN,
                    );
                }
            }
            let mutable = mode == Borrow::RefMut;
            if mutable {
                let direct = match &value.kind {
                    E::Unary { operand, .. } => operand.as_ref(),
                    _ => value,
                };
                // A function may forward an exclusive input. Its call checks
                // writability and ties this loan to that original argument.
                let returned = borrowed_call && p.mode == Borrow::RefMut;
                let writable = matches!(direct.kind, E::Name(_))
                    && p.mode != Borrow::Ref
                    && self
                        .inst
                        .locals
                        .iter()
                        .any(|l| Some(l.name.span.start) == self.at(direct) && l.mutable);
                if !returned && !writable {
                    self.error(
                        &value.span,
                        "可变借用需要可写局部位置 / Mutable borrow requires a writable local",
                        LOAN,
                    );
                }
            }
            self.access(p, &value.span, mutable);
            let until = self.last.get(&key).copied().unwrap_or(key);
            self.loans.push(Loan {
                owner: p.root,
                alias: key,
                mutable,
                until,
            });
            p.mode = mode;
            p.through = key;
        } else if !managed {
            return;
        } else if !matches!(p.life, Life::Region(_)) {
            if self.inst.hints.noarc || self.inst.borrows.contains_key(&p.through) {
                self.error(
                    &value.span,
                    "资源不能隐式复制 / Affine value requires move or borrow",
                    MOVE,
                );
            }
            return;
        }
        self.places.insert(key, p);
        self.inst.borrows.insert(key, p.mode);
    }
    fn exit(&mut self, e: &Expr) {
        let source = self.expr(e);
        if self.inst.borrowed_result {
            let allowed =
                source_param(&self.f.signature).map(|i| self.f.signature.params[i].name.span.start);
            if !source.is_some_and(|p| matches!(p.life,Life::Input(k) if Some(k)==allowed)) {
                self.error(
                    &e.span,
                    "返回引用指向局部栈帧或区域 / Dangling reference returned",
                    LIFE,
                );
            } else if self.mutable_result()
                && (explicit(e) == Some(Borrow::Ref)
                    || !source.is_some_and(|p| p.mode == Borrow::RefMut))
            {
                self.error(
                    &e.span,
                    "只读借用不能作为可变引用返回 / Shared view cannot be returned as exclusive",
                    LOAN,
                );
            }
        } else if explicit(e).is_some()
            || source.is_some_and(|p| {
                matches!(e.kind, E::Name(_))
                    && self
                        .inst
                        .borrows
                        .get(&p.through)
                        .is_some_and(|m| *m != Borrow::Value)
                    || resource(self.ty(e))
                        && (matches!(p.life, Life::Region(_))
                            || self.inst.borrows.contains_key(&p.through)
                            || (self.inst.hints.noarc && p.borrowed()))
            })
        {
            self.error(
                &e.span,
                "借用或区域对象不能逃逸 / Dangling reference or region escape",
                LIFE,
            );
        } else if self.inst.hints.noarc && source.is_some() && resource(self.ty(e)) {
            self.error(
                &e.span,
                "返回拥有的资源需要显式移动 / Owned result requires move",
                MOVE,
            );
        }
    }
}

impl Checker<'_, '_> {
    fn nested_loop(&mut self, body: &Block) {
        self.loops.push(body.span.clone());
        self.block(body);
        self.loops.pop();
    }

    fn block(&mut self, block: &Block) {
        let mark = self.loans.len();
        // A defer is executed on exit. Captures stay live until then, even if
        // their last textual use comes before an assignment in this block.
        for stmt in &block.statements {
            if let S::Defer(b) = &stmt.kind {
                for (_, key) in self.inst.names.range(b.span.clone()) {
                    self.last
                        .entry(*key)
                        .and_modify(|end| *end = (*end).max(block.span.end));
                }
            }
        }
        for stmt in &block.statements {
            match &stmt.kind {
                S::Region { name, body } => {
                    self.regions.push(name.clone());
                    self.block(body);
                    self.stored.retain(|_, (id, _)| *id != name.span.start);
                    self.regions.pop();
                }
                S::Binding {
                    name, ty, value, ..
                } => self.bind(name, ty.as_ref(), value),
                S::Assign { target, value } => {
                    if let E::Name(n) = &target.kind {
                        if !self.inst.names.contains_key(&n.span.start) {
                            self.bind(n, None, value);
                            continue;
                        }
                    }
                    let src = self.expr(value);
                    let dst = self.expr(target);
                    if let Some(dst) = dst {
                        self.access(dst, &target.span, true);
                        if self.field_mode(target).is_some() {
                            self.error(
                                &target.span,
                                "不能更换借用字段的目标 / Cannot rebind a borrowed field",
                                LOAN,
                            );
                        }
                        if resource(self.ty(target))
                            && matches!(target.kind, E::Name(_))
                            && dst.borrowed()
                            && (self.inst.hints.noarc
                                || self.inst.borrows.contains_key(&dst.through))
                        {
                            self.error(&target.span,"不能重新绑定借用或区域对象 / Cannot replace a borrowed or region handle",LIFE);
                        }
                    }
                    if resource(self.ty(value)) || explicit(value).is_some() {
                        if self.inst.hints.noarc
                            && dst.is_some_and(|p| matches!(p.life, Life::Input(_)))
                        {
                            self.error(&target.span,"借用输入不能接管或释放资源 / Cannot replace owned data through an input borrow",MOVE);
                        }
                        let region = dst.and_then(|d| match d.life {
                            Life::Region(id) => Some(id),
                            _ => None,
                        });
                        self.store(value, src, region);
                    }
                }
                S::Multi { value, targets, .. } => {
                    self.expr(value);
                    for target in targets {
                        if let Some(id) = self.at(target) {
                            self.access(self.place(id), &target.span, true);
                        }
                    }
                    if self.guarded() && targets.iter().any(|x| resource(self.ty(x))) {
                        self.error(
                            &stmt.span,
                            "不能并行转移引用 / Parallel assignment of references is ambiguous",
                            MOVE,
                        );
                    }
                }
                S::Expr(e) => {
                    self.expr(e);
                }
                S::Return(Some(e)) => self.exit(e),
                S::Yield(e) | S::Raise(e) => {
                    let p = self.expr(e);
                    if p.is_some_and(|p| {
                        self.inst.hints.noarc
                            || matches!(p.life, Life::Region(_))
                            || self.inst.borrows.contains_key(&p.through)
                    }) && resource(self.ty(e))
                    {
                        self.error(
                            &e.span,
                            "借用不能跨越异常或挂起点 / Borrow escapes through yield or raise",
                            LIFE,
                        );
                    }
                }
                S::While { condition, body } => {
                    self.expr(condition);
                    self.nested_loop(body);
                }
                S::For {
                    iterable,
                    body,
                    pattern,
                } => {
                    let source = self.expr(iterable);
                    if self.inst.hints.noarc
                        && matches!(pattern.kind, PatternKind::Binding(_))
                        && self
                            .ty(iterable)
                            .args("Map")
                            .is_some_and(|a| a.get(1).is_some_and(resource))
                    {
                        self.error(
                            &pattern.span,
                            "映射条目不能接管元素所有权 / Map entry cannot own borrowed values",
                            "使用 for (key, value) 解包 / Destructure with for (key, value)",
                        );
                    }
                    if let (Some(p), PatternKind::Binding(n)) = (source, &pattern.kind) {
                        if self.guarded()
                            && self
                                .ty(iterable)
                                .args("Vec")
                                .is_some_and(|a| a.first().is_some_and(resource))
                        {
                            self.places.insert(
                                n.span.start,
                                Place {
                                    mode: Borrow::Ref,
                                    through: n.span.start,
                                    ..p
                                },
                            );
                            self.inst.borrows.insert(n.span.start, Borrow::Ref);
                        }
                    }
                    self.nested_loop(body);
                }
                S::Loop(body) => self.nested_loop(body),
                S::Unsafe(body) | S::Defer(body) => self.block(body),
                S::Try { body, handlers } => {
                    self.block(body);
                    for h in handlers {
                        self.block(&h.body);
                    }
                }
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (cond, b) in branches {
                        self.expr(cond);
                        self.block(b);
                    }
                    if let Some(b) = otherwise {
                        self.block(b);
                    }
                }
                S::Match { value, arms } => {
                    self.expr(value);
                    for a in arms {
                        if let Some(g) = &a.guard {
                            self.expr(g);
                        }
                        self.block(&a.body);
                    }
                }
                S::LocalFunction(_) | S::Return(None) | S::Break | S::Continue => {}
            }
        }
        self.loans.truncate(mark);
    }
}
