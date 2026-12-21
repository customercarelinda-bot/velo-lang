//! The game entry is a file directive. Lower it to ordinary, statically resolved
//! calls so JIT and native compilation share callback dispatch and defer cleanup.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

mod namespaces;
#[cfg(test)]
mod tests;

const SETTINGS: [&str; 6] = ["title", "width", "height", "fps", "vsync", "resizable"];
const TYPES: [&str; 55] = [
    "Camera3D",
    "Mesh",
    "Model",
    "Vec3",
    "Mat4",
    "Quat",
    "d3",
    "net",
    "NetServer",
    "NetClient",
    "Packet",
    "lerp_state",
    "PhysicsWorld",
    "Body",
    "SpatialGrid",
    "Shape",
    "Rect",
    "Circle",
    "Polygon",
    "RayHit",
    "TileMap",
    "Grid",
    "FlowField",
    "ParticleEmitter",
    "Tween",
    "ui",
    "fx",
    "Sound",
    "Music",
    "Synth",
    "Wave",
    "Voice",
    "rand",
    "Color",
    "Texture",
    "SpriteSheet",
    "NinePatch",
    "RenderTarget",
    "Animator",
    "Camera2D",
    "Font",
    "Blend",
    "Filter",
    "Shader",
    "Align",
    "Window",
    "Canvas",
    "Event",
    "SceneManager",
    "Camera",
    "Vec2",
    "Key",
    "Mouse",
    "Pad",
    "EventKind",
];

pub(super) fn oscillator(callee: &Expr) -> bool {
    matches!(&callee.kind, ExprKind::Member{field,..}
        if matches!(field.text.as_str(), "square" | "sine" | "saw" | "triangle" | "noise" | "pink"))
}

// The parser recognizes a potential slide at the call site. The scope walk
// consumes it only if the receiver resolves to Synth, including import aliases.
pub(super) type Slides = std::cell::RefCell<BTreeMap<usize, Span>>;

// Standalone expressions (e.g. debugger watches) have no imports or bindings.
pub(super) fn expand_expr(expr: &mut Expr, slides: &Slides) {
    namespaces::Scope::collect(&mut [], &mut BTreeSet::new(), slides, false).expr(expr);
}

pub(super) struct Game {
    span: Span,
    args: Vec<Expr>,
}

fn error(span: Span, message: impl Into<String>, help: &'static str) -> Diagnostic {
    Diagnostic {
        span,
        message: message.into().into(),
        help,
    }
}

impl Parser<'_> {
    pub(super) fn at_game(&self) -> bool {
        self.kind() == K::At && self.peek(1) == K::Ident && {
            let s = &self.tokens[self.pos + 1].span;
            &self.source[s.start - self.base..s.end - self.base] == "game"
        }
    }

    pub(super) fn game_directive(&mut self, game: &mut Option<Game>) -> PResult<()> {
        let start = self.bump().span.start;
        self.bump();
        if self.header || game.is_some() {
            return Err(error(
                self.span_from(start),
                if self.header {
                    "头文件中不能声明游戏入口 / @game is invalid in a header"
                } else {
                    "重复的游戏入口 / Duplicate @game"
                },
                "每个主源文件只使用一个 @game / Use one @game in the entry source file",
            ));
        }
        let defaults = [
            Literal::String("VeloPlay".into()),
            Literal::Integer("800".into()),
            Literal::Integer("600".into()),
            Literal::Integer("0".into()),
            Literal::Bool(true),
            Literal::Bool(true),
        ];
        let mut args: Vec<_> = defaults
            .into_iter()
            .enumerate()
            .map(|(i, value)| Expr {
                kind: ExprKind::Literal(value),
                span: start + i..start + i,
            })
            .collect();
        if self.eat(K::LParen) {
            let mut seen = [false; SETTINGS.len()];
            while !self.eat(K::RParen) {
                let key = self.name()?;
                let Some(i) = SETTINGS.iter().position(|s| *s == key.text) else {
                    return Err(error(
                        key.span,
                        format!("未知的游戏选项 / Unknown @game option '{}'", key.text),
                        "可用选项 / Choose title, width, height, fps, vsync or resizable",
                    ));
                };
                if std::mem::replace(&mut seen[i], true) {
                    return Err(error(
                        key.span,
                        format!("重复的游戏选项 / Duplicate @game option '{}'", key.text),
                        "删除重复选项 / Set each option only once",
                    ));
                }
                self.expect(K::Colon)?;
                let span = self.current().span.clone();
                let value = self.literal()?;
                let valid = match (&*key.text, &value) {
                    ("title", Literal::String(s)) => !s.contains('\0'),
                    ("width" | "height", Literal::Integer(n)) => n
                        .replace('_', "")
                        .parse::<u32>()
                        .is_ok_and(|v| (1..=32767).contains(&v)),
                    ("fps", Literal::Integer(n)) => n.replace('_', "").parse::<u32>().is_ok(),
                    ("vsync" | "resizable", Literal::Bool(_)) => true,
                    _ => false,
                };
                if !valid {
                    return Err(error(
                        span,
                        format!("无效的游戏选项值 / Invalid @game value for '{}'", key.text),
                        "标题用字符串，宽高 1–32767，帧率 0 表示不限 / Use a string title, dimensions 1–32767, nonnegative decimal fps and Boolean switches",
                    ));
                }
                args[i] = Expr {
                    kind: ExprKind::Literal(value),
                    span,
                };
                if !self.eat(K::Comma) {
                    self.expect(K::RParen)?;
                    break;
                }
            }
        }
        let span = self.span_from(start);
        if !matches!(self.kind(), K::Keyword("fn" | "pub")) {
            self.expect(K::Newline)?;
        }
        self.implicit_references
            .push((span.clone(), "std.game".into()));
        *game = Some(Game { span, args });
        Ok(())
    }
}

pub(super) fn callback_type(name: &str) -> Option<&'static str> {
    match name {
        "update" | "fixed_update" => Some("f32"),
        "draw" => Some("Canvas"),
        "on_event" => Some("Event"),
        _ => None,
    }
}

fn name(text: &str, span: &Span) -> Name {
    Name {
        text: text.into(),
        span: span.clone(),
    }
}

fn path(text: &str, span: &Span) -> Path {
    text.split('.').map(|part| name(part, span)).collect()
}

pub(super) fn inferred_type(text: &str, at: usize) -> Type {
    let span = at..at;
    Type {
        kind: TypeKind::Named {
            path: path(text, &span),
            args: vec![],
        },
        span,
    }
}

fn named(ty: &Type, expected: &str) -> bool {
    let TypeKind::Named { path, args } = &ty.kind else {
        return false;
    };
    args.is_empty()
        && path
            .last()
            .is_some_and(|n| n.text == expected || (expected == "f32" && n.text == "Float"))
}

fn callbacks<'a>(p: &mut Parser<'_>, items: &'a [Item]) -> BTreeMap<&'a str, Vec<Cfg>> {
    let mut callbacks = BTreeMap::new();
    for item in items {
        let ItemKind::Function(f) = &item.kind else {
            continue;
        };
        let sig = &f.signature;
        let id = &*sig.name.text;
        let arg = callback_type(id);
        if !matches!(id, "init" | "on_reload") && arg.is_none() {
            continue;
        }
        let params_ok = match (&sig.params[..], arg) {
            ([], None) => true,
            ([a], Some(expected)) => {
                a.mode == Borrow::Value
                    && !a.owned
                    && a.default.is_none()
                    && a.ty.as_ref().is_some_and(|ty| named(ty, expected))
            }
            _ => false,
        };
        if !params_ok
            || sig.is_async
            || !sig.generics.is_empty()
            || !sig.bounds.is_empty()
            || sig.result.as_ref().is_some_and(|ty| !named(ty, "Unit"))
            || f.external.is_some()
            || item.attrs.kernel.is_some()
            || item.attrs.comptime
            || f.test
        {
            p.diagnostics.push(error(
                sig.span.clone(),
                format!("无效的游戏回调 / Invalid @game callback '{id}'"),
                "使用同步无返回值函数 / Use init(), on_reload(), update(dt: f32), fixed_update(dt: f32), draw(g: Canvas) or on_event(e: Event)",
            ));
        }
        if callbacks.insert(id, item.attrs.cfg.clone()).is_some() {
            p.diagnostics.push(error(
                sig.name.span.clone(),
                format!("游戏回调重复 / Duplicate @game callback '{id}'"),
                "每种回调只声明一次 / Declare each callback once",
            ));
        }
    }
    callbacks
}

fn qualified(parts: Path, span: &Span) -> Expr {
    let mut iter = parts.into_iter();
    let first = iter.next().unwrap();
    let mut e = Expr {
        span: first.span.clone(),
        kind: ExprKind::Name(first),
    };
    for field in iter {
        e = Expr {
            span: span.clone(),
            kind: ExprKind::Member {
                object: Box::new(e),
                field,
            },
        };
    }
    e
}

fn call(callee: Expr, args: Vec<Expr>, span: Span) -> Expr {
    let args = args
        .into_iter()
        .map(|value| Argument {
            mode: Borrow::Value,
            name: None,
            span: value.span.clone(),
            value,
        })
        .collect();
    Expr {
        kind: ExprKind::Call {
            callee: Box::new(callee),
            args,
            type_args: vec![],
        },
        span,
    }
}

fn statement(kind: StmtKind, span: &Span) -> Stmt {
    Stmt {
        kind,
        span: span.clone(),
        cfg: vec![],
        likely: None,
    }
}

fn stmt(expr: Expr) -> Stmt {
    let span = expr.span.clone();
    statement(StmtKind::Expr(expr), &span)
}

fn driver(config: Game, hooks: BTreeMap<&str, Vec<Cfg>>, script: &mut Vec<Stmt>) {
    let Game { span, args } = config;
    // Inference and IR use (start,end) as expression IDs. The five ASCII bytes
    // of @game have 15 distinct nonempty subranges for six loop calls, five
    // callbacks and four arguments. Defaults use only zero-width positions.
    let end = span.start + 5;
    let mut sites = (span.start..end).flat_map(|a| (a + 1..=end).map(move |b| a..b));
    let mut invoke = |id: &str, args: Vec<Expr>| {
        let site = sites.next().expect("the @game driver has at most 15 calls");
        call(qualified(path(id, &site), &site), args, site)
    };
    let block = |statements| Block {
        span: span.clone(),
        statements,
    };
    let open = invoke("std.game.open_window", args);
    let close = stmt(invoke("std.game.close_window", vec![]));
    let mut startup = vec![
        statement(StmtKind::Expr(open), &span),
        statement(StmtKind::Defer(block(vec![close])), &span),
    ];
    startup.append(script);
    let frame = invoke("std.game.next_frame", vec![]);
    // Reserve the directive's first byte for unconditional calls. Removing an
    // inactive @cfg callback must never remove the std.game dependency.
    let events = invoke("std.game.poll_event", vec![]);
    let fixed = invoke("std.game.fixed_step", vec![]);
    let present = invoke("std.game.present", vec![]);
    let mut tick = vec![];
    for (id, pump, value) in [
        ("init", None, None),
        ("on_event", Some(events), Some("std.game.event")),
        ("fixed_update", Some(fixed), Some("std.game.fixed_dt")),
        ("update", None, Some("std.game.dt")),
        ("draw", None, Some("std.game.canvas")),
    ] {
        let mut body = vec![];
        if let Some(cfg) = hooks.get(id) {
            let args = value.map(|v| invoke(v, vec![])).into_iter().collect();
            let mut callback = stmt(invoke(id, args));
            callback.cfg = cfg.clone();
            body.push(callback);
        }
        if let Some(condition) = pump {
            // Drain the queues even if the program did not install a listener.
            tick.push(statement(
                StmtKind::While {
                    condition,
                    body: block(body),
                },
                &span,
            ));
        } else if id == "init" {
            startup.extend(body);
        } else {
            tick.extend(body);
        }
    }
    tick.push(stmt(present));
    startup.push(statement(
        StmtKind::While {
            condition: frame,
            body: block(tick),
        },
        &span,
    ));
    *script = startup;
}

pub(super) fn expand(
    p: &mut Parser<'_>,
    config: Option<Game>,
    items: &mut Vec<Item>,
    script: &mut Vec<Stmt>,
) {
    let mut implicit = BTreeSet::from(TYPES);
    let mut names = namespaces::Scope::collect(items, &mut implicit, &p.slides, config.is_some());
    names.rewrite(items, script);
    let Some(game) = config else { return };
    let span = game.span.clone();
    let names = implicit
        .into_iter()
        .map(|ty| Imported {
            name: name(ty, &span),
            alias: None,
            span: span.clone(),
        })
        .collect::<Vec<_>>();
    if !names.is_empty() {
        items.push(Item {
            kind: ItemKind::FromImport {
                path: path("std.game", &span),
                names,
            },
            attrs: Attributes::default(),
            public: false,
            span,
        });
    }
    let hooks = callbacks(p, items);
    let reload = hooks.get("on_reload").cloned();
    driver(game, hooks, script);
    // The directive's 15 sites are occupied. The callback's own name has
    // no body expression at these positions, so use two subranges of it.
    if let Some(cfg) = reload
        && let Some(site) = items.iter().find_map(|item| match &item.kind {
            ItemKind::Function(f) if f.signature.name.text == "on_reload" => {
                Some(f.signature.name.span.clone())
            }
            _ => None,
        })
        && let Some(Stmt {
            kind: StmtKind::While { body, .. },
            ..
        }) = script.last_mut()
    {
        let test = site.start..site.start + 1;
        let condition = call(
            qualified(path("std.game.reloaded", &test), &test),
            vec![],
            test,
        );
        let invoke = call(
            qualified(path("on_reload", &site), &site),
            vec![],
            site.clone(),
        );
        let block = Block {
            span: site.clone(),
            statements: vec![stmt(invoke)],
        };
        let mut check = statement(
            StmtKind::If {
                branches: vec![(condition, block)],
                otherwise: None,
            },
            &site,
        );
        check.cfg = cfg;
        body.statements.insert(0, check);
    }
}
