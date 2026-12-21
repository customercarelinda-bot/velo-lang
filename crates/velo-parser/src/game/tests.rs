use super::*;
use velo_ast::{ExprKind as E, StmtKind as S};

fn func<'a>(m: &'a Module, id: &str) -> &'a Function {
    m.items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Function(f) if f.signature.name.text == id => Some(f),
            _ => None,
        })
        .unwrap()
}

fn expression(stmt: &Stmt) -> &Expr {
    let S::Expr(e) = &stmt.kind else {
        panic!("{stmt:?}")
    };
    e
}

fn dotted(e: &Expr) -> String {
    match &e.kind {
        E::Name(n) => n.text.clone(),
        E::Member { object, field } => format!("{}.{}", dotted(object), field.text),
        E::Call { callee, .. } => dotted(callee),
        _ => panic!("{e:?}"),
    }
}

fn args(e: &Expr) -> &[Argument] {
    let E::Call { args, .. } = &e.kind else {
        panic!("{e:?}")
    };
    args
}

#[test]
fn game_named_options_reorder_and_preserve_source_spans() {
    let source = r#"@game(
    resizable: false, title: "轨道", width: 1_024, fps: 120, vsync: true, height: 512,
)
fn init():
    return
"#;
    let m = parse(source).unwrap();
    assert!(m.std_modules.contains("std.game"));
    let f = func(&m, "main");
    assert!(f.signature.name.span.is_empty());
    let e = expression(&f.body.statements[0]);
    assert_eq!(dotted(e), "std.game.open_window");
    let fields = args(e)
        .iter()
        .map(|a| &source[a.span.clone()])
        .collect::<Vec<_>>();
    assert_eq!(
        fields,
        [r#""轨道""#, "1_024", "512", "120", "true", "false"]
    );
    let mut relocated = m.clone();
    map_spans(&mut relocated, |s| *s = s.start + 300..s.end + 300);
    assert_eq!(relocated, parse_at(source, 300).module);
}

#[test]
fn all_hooks_have_distinct_sites_even_with_bare_directive() {
    let m=parse("fn draw(g):\n    return\nfn on_event(e):\n    return\nfn init():\n    return\nfn update(dt):\n    return\nfn fixed_update(dt: f32):\n    return\n@game\n").unwrap();
    let f = func(&m, "main");
    let mut sites = BTreeSet::new();
    let mut calls = Vec::new();
    fn visit(b: &Block, calls: &mut Vec<String>, sites: &mut BTreeSet<(usize, usize)>) {
        fn visit_expr(e: &Expr, calls: &mut Vec<String>, sites: &mut BTreeSet<(usize, usize)>) {
            assert!(
                sites.insert((e.span.start, e.span.end)),
                "duplicate expression id {e:?}"
            );
            if let E::Call { args, .. } = &e.kind {
                calls.push(dotted(e));
                for a in args {
                    visit_expr(&a.value, calls, sites)
                }
            }
        }
        for s in &b.statements {
            match &s.kind {
                S::Expr(e) => visit_expr(e, calls, sites),
                S::Defer(body) => visit(body, calls, sites),
                S::While { condition, body } => {
                    visit_expr(condition, calls, sites);
                    visit(body, calls, sites)
                }
                _ => panic!("{s:?}"),
            }
        }
    }
    visit(&f.body, &mut calls, &mut sites);
    assert_eq!(
        calls,
        [
            "std.game.open_window",
            "std.game.close_window",
            "init",
            "std.game.next_frame",
            "std.game.poll_event",
            "on_event",
            "std.game.event",
            "std.game.fixed_step",
            "fixed_update",
            "std.game.fixed_dt",
            "update",
            "std.game.dt",
            "draw",
            "std.game.canvas",
            "std.game.present"
        ]
    );
    assert_eq!(sites.len(), 21);
    for (id, ty) in [("draw", "Canvas"), ("on_event", "Event"), ("update", "f32")] {
        let arg = func(&m, id).signature.params[0].ty.as_ref().unwrap();
        assert!(arg.span.is_empty() && named(arg, ty));
    }
}

#[test]
fn omitted_callbacks_still_pump_window_and_clock() {
    let m = parse("@game()").unwrap();
    let entry = &func(&m, "main").body.statements;
    let [_, cleanup, frame] = entry.as_slice() else {
        panic!()
    };
    assert!(matches!(cleanup.kind, S::Defer(_)));
    let S::While { body, .. } = &frame.kind else {
        panic!()
    };
    for s in &body.statements[..2] {
        assert!(matches!(&s.kind,S::While{body,..} if body.statements.is_empty()));
    }
    assert_eq!(dotted(expression(&body.statements[2])), "std.game.present");
}

#[test]
fn scoped_input_and_time_lower_to_real_calls() {
    let m = parse(
        r#"from std.game import input as keys, time
fn main():
    keys.bind("jump", [Key.Space, Key.W, Pad.South])
    keys.mouse_pressed(Mouse.Left)
    keys.wasd().x
    time.scale = time.scale * 0.5
    input()
    println(f"{time.fps()}")
"#,
    )
    .unwrap();
    assert!(m.std_modules.contains("std.game"));
    let stmts = &func(&m, "main").body.statements;
    let bind = expression(&stmts[0]);
    assert_eq!(dotted(bind), "std.game.input_bind");
    let E::Vector(v) = &args(bind)[1].value.kind else {
        panic!()
    };
    assert_eq!(
        v.iter().map(dotted).collect::<Vec<_>>(),
        ["std.game.Key_Space", "std.game.Key_W", "std.game.Pad_South"]
    );
    for key in v {
        let E::Member { object, field } = &key.kind else {
            panic!()
        };
        assert_eq!(dotted(object), "std.game");
        assert!(object.span.end < field.span.start);
        assert!(object.span.end < key.span.end);
    }
    assert_eq!(
        dotted(&args(expression(&stmts[1]))[0].value),
        "std.game.Mouse_Left"
    );
    assert_eq!(dotted(expression(&stmts[2])), "std.game.input_wasd.x");
    let set = expression(&stmts[3]);
    assert_eq!(dotted(set), "std.game.time_set_scale");
    let E::Binary { left, .. } = &args(set)[0].value.kind else {
        panic!()
    };
    assert_eq!(dotted(left), "std.game.time_scale");
    assert!(args(left).is_empty());
    assert_eq!(dotted(expression(&stmts[4])), "input");
    let E::Interpolated(parts) = &args(expression(&stmts[5]))[0].value.kind else {
        panic!()
    };
    assert!(
        parts
            .iter()
            .any(|p| matches!(p,StringPart::Expr(e) if dotted(e)=="std.game.time_fps"))
    );
}

#[test]
fn ordinary_names_and_shadowed_locals_are_untouched() {
    let m = parse("time.scale = input.down(Key.A)").unwrap();
    assert!(matches!(
        func(&m, "main").body.statements[0].kind,
        S::Assign { .. }
    ));
    let m=parse("import std.game\nfn helper(input: Controls):\n    input.down()\n    if true:\n        var time = Timer()\n        time.scale = 2\n    time.scale = 1.0\n").unwrap();
    let stmts = &func(&m, "helper").body.statements;
    assert_eq!(dotted(expression(&stmts[0])), "input.down");
    let S::If { branches, .. } = &stmts[1].kind else {
        panic!()
    };
    assert!(matches!(branches[0].1.statements[1].kind, S::Assign { .. }));
    assert_eq!(dotted(expression(&stmts[2])), "std.game.time_set_scale");
}

#[test]
fn game_rejects_conflicts_and_bad_callbacks() {
    assert!(
        parse("@game()\nfn main():\n    return")
            .unwrap_err()
            .message
            .contains("@game conflicts")
    );
    for decl in [
        "fn init(dt: Float)",
        "fn update()",
        "fn draw(dt: f32)",
        "fn on_event(e: Canvas)",
        "fn update(dt: Int)",
        "async fn init()",
        "fn fixed_update(dt) -> Int",
        "fn draw[T](g: T)",
        "fn update(dt: f32 = 0.0)",
        "fn helper(dt)",
    ] {
        let source = format!("@game()\n{decl}:\n    return\n");
        let error = parse(&source).unwrap_err();
        assert!(!error.help.is_empty(), "{source}");
    }
    assert!(
        parse("@game\nfn init():\n    return\nfn init():\n    return")
            .unwrap_err()
            .message
            .contains("Duplicate")
    );
    assert!(parse_header("@game()").is_err());
    assert!(parse("fn draw(g):\n    return").is_err());
    assert!(parse("@game\nfn init():\n    fn draw(g):\n        return").is_err());
}

#[test]
fn game_rejects_malformed_settings() {
    for settings in [
        "width: 0",
        "width: 32768",
        "height: 1.5",
        "fps: -1",
        "vsync: 1",
        "resizable: 0",
        "title: 2",
        "unknown: true",
        "width: 1, width: 2",
        "width = 10",
    ] {
        let src = format!("@game({settings})");
        assert!(parse(&src).is_err(), "{src}");
    }
    assert!(
        parse("@game\n@game")
            .unwrap_err()
            .message
            .contains("Duplicate")
    );
}

#[test]
fn game_can_coexist_with_explicit_type_imports_and_conditional_hooks() {
    let mut m=parse("from std.game import Window, Event\n@game()\n@cfg(feature = \"control\")\nfn on_event(e: Event):\n    return").unwrap();
    let imports = m
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::FromImport { names, .. } => Some(names),
            _ => None,
        })
        .flatten()
        .collect::<Vec<_>>();
    assert_eq!(imports.len(), TYPES.len());
    m.apply_cfg(&CfgOptions::default());
    assert!(m.std_modules.contains("std.game"));
    let S::While { body, .. } = &func(&m, "main").body.statements.last().unwrap().kind else {
        panic!()
    };
    let S::While { body: events, .. } = &body.statements[0].kind else {
        panic!()
    };
    assert!(events.statements.is_empty());
}

#[test]
fn local_types_shadow_game_imports_and_optional_init_is_pruned() {
    let mut m = parse(
        "@game\nstruct Camera:\n    name: String\n@cfg(feature = \"off\")\nfn init():\n    return",
    )
    .unwrap();
    m.apply_cfg(&CfgOptions::default());
    assert!(m.std_modules.contains("std.game"));
    assert_eq!(func(&m, "main").body.statements.len(), 3);
    assert!(!m.items.iter().any(|i| matches!(&i.kind, ItemKind::FromImport { names, .. } if names.iter().any(|n| n.name.text == "Camera"))));
}

#[test]
fn game_exposes_audio_types_and_pitch_randomizer() {
    let m = parse("@game\nfn init():\n    Sound.load(\"hit.wav\").play(pitch: rand(0.9, 1.1))\n")
        .unwrap();
    let names = m
        .items
        .iter()
        .find_map(|it| match &it.kind {
            ItemKind::FromImport { names, .. } => Some(names),
            _ => None,
        })
        .unwrap();
    for n in ["Sound", "Music", "Synth", "Wave", "Voice", "rand"] {
        assert!(names.iter().any(|a| a.name.text == n));
    }
}

#[test]
fn audio_bus_fields_and_effect_aliases_are_scoped() {
    let m = parse(
        r#"from std.game.audio import audio as bus, Wave as Tone, sfx as fx
fn main():
    bus.master_volume = bus.music_volume
    bus.music_volume = bus.sfx_volume
    bus.sfx_volume = bus.master_volume
    bus.mute()
    fx.play_melody("C4 E4", bpm: 140, wave: Tone.Triangle)
    if true:
        let bus = Other()
        bus.music_volume = 1
        let fx = Other()
        fx.hit()
    fx.hit()
"#,
    )
    .unwrap();
    let stmts = &func(&m, "main").body.statements;
    for (i, (dst, src)) in [("master", "music"), ("music", "sfx"), ("sfx", "master")]
        .into_iter()
        .enumerate()
    {
        let set = expression(&stmts[i]);
        assert_eq!(dotted(set), format!("std.game.audio_set_{dst}_volume"));
        let get = &args(set)[0].value;
        assert_eq!(dotted(get), format!("std.game.audio_{src}_volume"));
        assert!(args(get).is_empty());
    }
    assert_eq!(dotted(expression(&stmts[3])), "std.game.audio_mute");
    let melody = expression(&stmts[4]);
    assert_eq!(dotted(melody), "std.game.sfx_play_melody");
    assert_eq!(dotted(&args(melody)[2].value), "std.game.Wave_Triangle");
    let S::If { branches, .. } = &stmts[5].kind else {
        panic!()
    };
    let nested = &branches[0].1.statements;
    assert!(matches!(nested[1].kind, S::Assign { .. }));
    assert_eq!(dotted(expression(&nested[3])), "fx.hit");
    assert_eq!(dotted(expression(&stmts[6])), "std.game.sfx_hit");
}

#[test]
fn audio_module_alias_preserves_qualified_types() {
    for (import, local) in [
        ("import std.game.audio", "audio"),
        ("import std.game.audio as mix", "mix"),
    ] {
        let src = format!(
            "{import}\n{local}.music_volume = 0.8\n{local}.peak()\n{local}.Music.stream(\"x.ogg\")\n{local}.audio_available()\n"
        );
        let m = parse(&src).unwrap();
        let s = &func(&m, "main").body.statements;
        assert_eq!(dotted(expression(&s[0])), "std.game.audio_set_music_volume");
        assert_eq!(dotted(expression(&s[1])), "std.game.audio_peak");
        assert_eq!(dotted(expression(&s[2])), format!("{local}.Music.stream"));
        assert_eq!(
            dotted(expression(&s[3])),
            format!("{local}.audio_available")
        );
    }
}

#[test]
fn pitch_slide_keeps_sites_and_named_argument_order() {
    let source = "Synth.square(freq: 440 -> 880, dur: 0.15).env(0.01, 0.14).play()";
    let e = parse_expression(source).unwrap();
    let receiver = |call: Box<Expr>| {
        let E::Call { callee, .. } = call.kind else {
            panic!()
        };
        let E::Member { object, .. } = callee.kind else {
            panic!()
        };
        object
    };
    let synth = receiver(receiver(Box::new(e)));
    let a = args(&synth);
    assert_eq!(
        a.iter()
            .map(|x| x.name.as_ref().unwrap().text.as_str())
            .collect::<Vec<_>>(),
        ["freq", "to", "dur"]
    );
    assert_eq!(&source[a[1].name.as_ref().unwrap().span.clone()], "->");
    for (arg, src) in a.iter().zip(["440", "880", "0.15"]) {
        assert!(matches!(arg.value.kind, E::Literal(Literal::Float(_))));
        assert_eq!(&source[arg.value.span.clone()], src);
    }
}

#[test]
fn all_oscillators_accept_slides_through_type_imports() {
    for wave in ["square", "sine", "saw", "triangle", "noise", "pink"] {
        let src = format!(
            "from std.game.audio import Synth as Osc\nOsc.{wave}(dur: 0.5, freq: 1_100 -> 220)\n"
        );
        let m = parse_at(&src, 411);
        assert!(m.diagnostics.is_empty(), "{:?}", m.diagnostics);
        let a = args(expression(&func(&m.module, "main").body.statements[0]));
        assert_eq!(a.len(), 3);
        assert!(matches!(&a[1].value.kind,E::Literal(Literal::Float(n)) if n=="1_100.0"));
        assert_eq!(a[2].span.start, src.find("->").unwrap() + 411);
    }
}

#[test]
fn pitch_syntax_does_not_change_other_calls_or_return_types() {
    let source =
        "import std.game\nfn f(Synth: Other) -> Int:\n    Synth.square(freq: 2)\n    return 1\n";
    let m = parse(source).unwrap();
    assert!(matches!(
        args(expression(&func(&m, "f").body.statements[0]))[0]
            .value
            .kind,
        E::Literal(Literal::Integer(_))
    ));
    assert!(parse(&source.replace("freq: 2", "freq: 2 -> 3")).is_err());
    for bad in [
        "Other.square(freq: 2 -> 3)",
        "Synth.square(dur: 2 -> 3)",
        "Synth.foo(freq: 2 -> 3)",
        "Synth.square(freq: 2 -> )",
        "Synth.square(freq: 2 -> 3 -> 4)",
    ] {
        assert!(parse_expression(bad).is_err(), "{bad}");
    }
}

#[test]
fn pitch_literal_promotion_is_specific_to_synth_constructors() {
    let m=parse("from std.game import Synth\nSynth.sine(440, 1, 880)\nSynth.square(to: 900, freq: 200)\nOther.square(freq: 200)\nstd.game.audio.Synth.triangle(freq: 110 -> 220)\n").unwrap();
    let s = &func(&m, "main").body.statements;
    for i in [0, 1, 3] {
        assert!(
            args(expression(&s[i]))
                .iter()
                .all(|a| matches!(a.value.kind, E::Literal(Literal::Float(_))))
        );
    }
    assert!(matches!(
        args(expression(&s[2]))[0].value.kind,
        E::Literal(Literal::Integer(_))
    ));
}

#[test]
fn gameplay_constructors_and_ui_respect_type_and_scope() {
    let m=parse("from std.game.physics import PhysicsWorld as World\nfrom std.game import Vec2\nimport std.game.ui as hud\nfn f():\n    World(gravity: Vec2(0, -980))\n    hud.health_bar(0, 0, 80, 10, 3, 5, 255)\nfn other(World: Int):\n    World(1)\n").unwrap();
    let s = &func(&m, "f").body.statements;
    let world = expression(&s[0]);
    assert_eq!(dotted(world), "World.new");
    let point = args(&world)[0].value.clone();
    assert!(matches!(
        args(&point)[0].value.kind,
        E::Literal(Literal::Float(_))
    ));
    let bar = args(expression(&s[1]));
    assert!(
        bar[..6]
            .iter()
            .all(|a| matches!(a.value.kind, E::Literal(Literal::Float(_))))
    );
    assert!(matches!(bar[6].value.kind, E::Literal(Literal::Integer(_))));
    assert_eq!(
        dotted(expression(&func(&m, "other").body.statements[0])),
        "World"
    );
}
