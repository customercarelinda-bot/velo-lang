//! Lower VeloPlay properties and pseudo-namespace members after parsing. Bindings
//! take priority and input() by itself continues to use the ordinary prelude.
use super::*;

const NAMESPACES: &[&str] = &[
    "time",
    "input",
    "Key",
    "Mouse",
    "Pad",
    "EventKind",
    "Color",
    "Blend",
    "Filter",
    "Shader",
    "Align",
    "Wave",
    "audio",
    "sfx",
    "Synth",
];
// Unlike the pseudo-namespaces above, these are real types/functions and
// modules. Only provide their conveniences for actual game imports or @game.
const GAMEPLAY: &[&str] = &[
    "Vec3",
    "Quat",
    "PhysicsWorld",
    "Vec2",
    "Rect",
    "Circle",
    "Polygon",
    "ui",
    "physics",
];

#[derive(Clone)]
pub(super) struct Scope<'a> {
    names: BTreeMap<String, String>,
    slides: &'a Slides,
}

fn game_module(p: &[Name]) -> bool {
    matches!(p,[std,game,..] if std.text=="std" && game.text=="game")
}

fn audio_module(p: &[Name]) -> bool {
    matches!(p,[std,game,audio] if std.text=="std" && game.text=="game" && audio.text=="audio")
}

fn game_path(e: &Expr) -> bool {
    let is_game = |e: &Expr| {
        matches!(&e.kind, ExprKind::Member{object,field} if field.text=="game"
        && matches!(&object.kind,ExprKind::Name(n) if n.text=="std"))
    };
    is_game(e)
        || matches!(&e.kind,ExprKind::Member{object,field} if field.text=="audio" && is_game(object))
}
fn game_child(e: &Expr, child: &str) -> bool {
    matches!(&e.kind,ExprKind::Member{object,field} if field.text==child && game_path(object))
}

fn property(ns: &str, field: &str) -> bool {
    matches!(
        (ns, field),
        ("time", "scale") | ("audio", "master_volume" | "music_volume" | "sfx_volume")
    )
}

fn float_literal(value: &mut Expr) {
    match &mut value.kind {
        ExprKind::Literal(Literal::Integer(raw))
            if raw.bytes().all(|b| b.is_ascii_digit() || b == b'_') =>
        {
            value.kind = ExprKind::Literal(Literal::Float(format!("{raw}.0")))
        }
        ExprKind::Unary {
            op: UnaryOp::Plus | UnaryOp::Minus,
            operand,
        } => float_literal(operand),
        _ => {}
    }
}

impl<'a> Scope<'a> {
    pub(super) fn collect(
        items: &mut [Item],
        implicit: &mut BTreeSet<&str>,
        slides: &'a Slides,
        game: bool,
    ) -> Self {
        let mut scope = Self {
            names: NAMESPACES
                .iter()
                .chain(GAMEPLAY.iter().filter(|_| game))
                .map(|&n| (n.to_owned(), n.to_owned()))
                .collect(),
            slides,
        };
        for item in items {
            let declared = match &mut item.kind {
                ItemKind::Import { path, alias }
                    if game_module(path)
                        && path.len() == 3
                        && matches!(&*path[2].text, "ui" | "physics") =>
                {
                    let local = alias.as_ref().unwrap_or(&path[2]);
                    implicit.remove(local.text.as_str());
                    scope.names.insert(local.text.clone(), path[2].text.clone());
                    None
                }
                ItemKind::Import { path, alias } if audio_module(path) => {
                    let local = alias.as_ref().unwrap_or(&path[2]);
                    implicit.remove(local.text.as_str());
                    scope.names.insert(local.text.clone(), "audio".into());
                    None
                }
                ItemKind::Import { path, alias } => alias.as_ref().or_else(|| path.last()),
                ItemKind::FromImport { path, names } => {
                    names.retain(|i| {
                        let local = i.alias.as_ref().unwrap_or(&i.name);
                        implicit.remove(local.text.as_str());
                        if game_module(path)
                            && (NAMESPACES.contains(&i.name.text.as_str())
                                || GAMEPLAY.contains(&i.name.text.as_str()))
                        {
                            scope.names.insert(local.text.clone(), i.name.text.clone());
                            !matches!(i.name.text.as_str(), "time" | "input" | "audio" | "sfx")
                        } else {
                            scope.hide(local);
                            true
                        }
                    });
                    None
                }
                ItemKind::Global { name, .. }
                | ItemKind::Module(name)
                | ItemKind::Alias { name, .. } => Some(&*name),
                ItemKind::Struct { header, .. }
                | ItemKind::Enum { header, .. }
                | ItemKind::Class { header, .. }
                | ItemKind::Trait { header, .. } => Some(&header.name),
                ItemKind::Function(f) => Some(&f.signature.name),
                _ => None,
            };
            if let Some(n) = declared {
                implicit.remove(n.text.as_str());
                scope.hide(n);
            }
        }
        scope
    }

    fn hide(&mut self, n: &Name) {
        self.names.remove(&n.text);
    }

    pub(super) fn rewrite(&mut self, items: &mut [Item], script: &mut [Stmt]) {
        for item in items {
            match &mut item.kind {
                ItemKind::Function(f) => self.function(f),
                ItemKind::Impl { methods, .. } => {
                    for m in methods {
                        self.function(&mut m.function)
                    }
                }
                ItemKind::Global { value, .. } => self.expr(value),
                ItemKind::Comptime(b) => self.block(b),
                _ => {}
            }
        }
        self.statements(script);
    }

    fn function(&self, f: &mut Function) {
        let mut inner = self.clone();
        for p in &mut f.signature.params {
            if let Some(default) = &mut p.default {
                self.expr(default)
            }
            inner.hide(&p.name);
        }
        inner.statements(&mut f.body.statements);
    }

    fn bind(&mut self, p: &Pattern) {
        match &p.kind {
            PatternKind::Binding(n) => self.hide(n),
            PatternKind::Constructor { fields, .. } => {
                for f in fields {
                    self.bind(f)
                }
            }
            _ => {}
        }
    }

    fn bound(&self, p: &Pattern) -> Self {
        let mut inner = self.clone();
        inner.bind(p);
        inner
    }

    fn block(&self, b: &mut Block) {
        self.clone().statements(&mut b.statements)
    }

    fn statements(&mut self, stmts: &mut [Stmt]) {
        use StmtKind as S;
        for s in stmts {
            match &mut s.kind {
                S::Assign { target, value } => {
                    self.expr(value);
                    if let Some(callee) = self.setter(target) {
                        let old = std::mem::replace(&mut s.kind, S::Break);
                        let S::Assign { value, .. } = old else {
                            unreachable!()
                        };
                        s.kind = S::Expr(call(callee, vec![value], s.span.clone()));
                    } else if let ExprKind::Name(n) = &target.kind {
                        self.hide(n)
                    } else {
                        self.expr(target)
                    }
                }
                S::Binding { name, value, .. } => {
                    self.expr(value);
                    self.hide(name)
                }
                S::Multi { targets, value, .. } => {
                    self.expr(value);
                    for t in targets {
                        if let ExprKind::Name(n) = &t.kind {
                            self.hide(n)
                        } else {
                            self.expr(t)
                        }
                    }
                }
                S::LocalFunction(f) => {
                    self.hide(&f.signature.name);
                    self.function(f)
                }
                S::Region { name, body } => {
                    let mut inner = self.clone();
                    inner.hide(name);
                    inner.statements(&mut body.statements)
                }
                S::Expr(e) | S::Raise(e) | S::Yield(e) | S::Return(Some(e)) => self.expr(e),
                S::Loop(b) | S::Unsafe(b) | S::Defer(b) => self.block(b),
                S::While { condition, body } => {
                    self.expr(condition);
                    self.block(body)
                }
                S::For {
                    pattern,
                    iterable,
                    body,
                } => {
                    self.expr(iterable);
                    self.bound(pattern).statements(&mut body.statements)
                }
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (e, b) in branches {
                        self.expr(e);
                        self.block(b)
                    }
                    if let Some(b) = otherwise {
                        self.block(b)
                    }
                }
                S::Try { body, handlers } => {
                    self.block(body);
                    for h in handlers {
                        self.bound(&h.pattern).statements(&mut h.body.statements)
                    }
                }
                S::Match { value, arms } => {
                    self.expr(value);
                    for a in arms {
                        let mut inner = self.bound(&a.pattern);
                        if let Some(g) = &mut a.guard {
                            inner.expr(g)
                        }
                        inner.statements(&mut a.body.statements);
                    }
                }
                S::Break | S::Continue | S::Return(None) => {}
            }
        }
    }

    fn namespace(&self, e: &Expr) -> Option<&str> {
        if let ExprKind::Name(n) = &e.kind {
            self.names.get(&n.text).map(String::as_str)
        } else {
            None
        }
    }

    fn setter(&self, target: &Expr) -> Option<Expr> {
        let ExprKind::Member { object, field } = &target.kind else {
            return None;
        };
        let ns = self.namespace(object)?;
        property(ns, &field.text).then(|| {
            let setter = format!("std.game.{ns}_set_{}", field.text);
            qualified(path(&setter, &target.span), &target.span)
        })
    }

    fn member(&self, name: &Name, field: &Name) -> Option<&str> {
        let ns = self.names.get(&name.text)?.as_str();
        // Synth is a real type. The audio module also contains real types and
        // fully qualified exports that should remain ordinary member accesses.
        if ns == "Synth"
            || GAMEPLAY.contains(&ns)
            || (ns == "audio"
                && !property(ns, &field.text)
                && (field.text.starts_with(char::is_uppercase)
                    || field.text.starts_with("audio_")
                    || field.text.starts_with("sfx_")
                    || field.text == "rand"))
        {
            None
        } else {
            Some(ns)
        }
    }

    fn synth_args(&self, callee: &Expr, args: &mut [Argument]) {
        let ExprKind::Member { object, .. } = &callee.kind else {
            return;
        };
        let synth = match &object.kind {
            ExprKind::Name(_) => self.namespace(object) == Some("Synth"),
            ExprKind::Member { field, object } if field.text == "Synth" => {
                self.namespace(object) == Some("audio") || game_path(object)
            }
            _ => false,
        };
        if !synth || !oscillator(callee) {
            return;
        }
        // The positional slots are freq, dur, to. Other arguments, expressions,
        // and methods with the same spelling on unrelated objects keep their types.
        for (index, arg) in args.iter_mut().enumerate() {
            match &arg.name {
                Some(n) if n.text == "to" => {
                    self.slides.borrow_mut().remove(&n.span.start);
                }
                Some(n) if matches!(n.text.as_str(), "freq" | "dur") => {}
                None if index < 3 => {}
                _ => continue,
            }
            float_literal(&mut arg.value);
        }
    }

    // Constructor sugar never applies to a local type or shadowed binding.
    // UI color and identity arguments must remain integer words.
    fn game_args(&self, callee: &mut Expr, args: &mut [Argument]) {
        use ExprKind as E;
        let target = match &callee.kind {
            E::Name(_) => self.namespace(callee),
            E::Member { object, field }
                if self.namespace(object) == Some("physics")
                    || game_path(object)
                    || game_child(object, "physics") =>
            {
                Some(field.text.as_str())
            }
            E::Member { object, field }
                if self.namespace(object) == Some("ui") || game_child(object, "ui") =>
            {
                let coords = match field.text.as_str() {
                    "button" => 1..5,
                    "checkbox" => 1..3,
                    "panel" | "joystick" => 0..4,
                    "health_bar" => 0..6,
                    "dialog_box" => 1..6,
                    "slider" => 1..7,
                    _ => return,
                };
                for (i, a) in args.iter_mut().enumerate() {
                    if a.name.as_ref().map_or_else(
                        || coords.contains(&i),
                        |n| {
                            matches!(
                                n.text.as_str(),
                                "x" | "y"
                                    | "w"
                                    | "h"
                                    | "current"
                                    | "max"
                                    | "min"
                                    | "value"
                                    | "cps"
                                    | "radius"
                                    | "deadzone"
                            )
                        },
                    ) {
                        float_literal(&mut a.value);
                    }
                }
                return;
            }
            _ => None,
        };
        match target {
            Some("PhysicsWorld") => {
                let span = callee.span.end..callee.span.end;
                callee.kind = E::Member {
                    object: Box::new(callee.clone()),
                    field: name("new", &span),
                };
            }
            Some("Vec2" | "Vec3" | "Quat" | "Circle" | "Rect") => {
                for a in args {
                    float_literal(&mut a.value)
                }
            }
            Some("Polygon") => {
                if let Some(Argument {
                    value:
                        Expr {
                            kind: E::Vector(items),
                            ..
                        },
                    ..
                }) = args.first_mut()
                {
                    for point in items {
                        float_literal(point)
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn expr(&self, e: &mut Expr) {
        use ExprKind as E;
        match &mut e.kind {
            E::Member { object, field } => {
                if let Some(ns) = match &object.kind {
                    E::Name(n) => self.member(n, field),
                    _ => None,
                } {
                    let getter = property(ns, &field.text);
                    // Keep the namespace span separate from the value span.
                    // IR uses those ranges to distinguish a module-qualified
                    // constant from a field projected out of a struct.
                    let prefix = qualified(path("std.game", &object.span), &object.span);
                    let callee = Expr {
                        span: e.span.clone(),
                        kind: E::Member {
                            object: Box::new(prefix),
                            field: name(&format!("{ns}_{}", field.text), &field.span),
                        },
                    };
                    *e = if getter {
                        call(callee, vec![], e.span.clone())
                    } else {
                        callee
                    };
                } else {
                    self.expr(object)
                }
            }
            E::Literal(_) | E::Name(_) => {}
            E::Comptime(b) => self.block(b),
            E::OptionalField { object: a, .. }
            | E::Group(a)
            | E::Propagate(a)
            | E::Unary { operand: a, .. } => self.expr(a),
            E::Comparison {
                operands: items, ..
            }
            | E::Tuple(items)
            | E::Vector(items) => {
                for x in items {
                    self.expr(x)
                }
            }
            E::Dictionary(items) => {
                for (k, v) in items {
                    self.expr(k);
                    self.expr(v)
                }
            }
            E::Coalesce { left: a, right: b }
            | E::Binary {
                left: a, right: b, ..
            }
            | E::Index {
                object: a,
                index: b,
            }
            | E::Range {
                start: a, end: b, ..
            } => {
                self.expr(a);
                self.expr(b)
            }
            E::Interpolated(parts) => {
                for part in parts {
                    if let StringPart::Expr(x) = part {
                        self.expr(x)
                    }
                }
            }
            E::Call { callee, args, .. } => {
                self.game_args(callee, args);
                self.synth_args(callee, args);
                self.expr(callee);
                for a in args {
                    self.expr(&mut a.value)
                }
            }
            E::Slice { object, start, end } => {
                self.expr(object);
                if let Some(x) = start {
                    self.expr(x)
                }
                if let Some(x) = end {
                    self.expr(x)
                }
            }
            E::Lambda { params, body, .. } => {
                let mut inner = self.clone();
                for p in params {
                    inner.hide(&p.name)
                }
                inner.expr(body)
            }
            E::Comprehension {
                key,
                value,
                pattern,
                iterable,
                filter,
            } => {
                self.expr(iterable);
                let inner = self.bound(pattern);
                if let Some(k) = key {
                    inner.expr(k)
                }
                inner.expr(value);
                if let Some(f) = filter {
                    inner.expr(f)
                }
            }
            E::Pipe { input, stage } => {
                self.expr(input);
                if let [n, f] = stage.path.as_slice() {
                    if let Some(ns) = self.member(n, f) {
                        stage.path = path(&format!("std.game.{ns}_{}", f.text), &stage.span);
                    }
                }
                for a in &mut stage.args {
                    self.expr(&mut a.value)
                }
            }
        }
    }
}
