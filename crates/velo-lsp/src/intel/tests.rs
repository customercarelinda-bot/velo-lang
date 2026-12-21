use super::*;

#[test]
fn project_header_links_to_implementation_and_reuses_unsaved_overlays() {
    use crate::analysis::{Cache, Inputs};
    use std::sync::Arc;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/header_demo")
        .canonicalize()
        .unwrap();
    let uri = |p: &str| Url::from_file_path(root.join(p)).unwrap();
    let entry = uri("src/main.vl");
    let header = uri("include/geometry.vlh");
    let implementation = uri("src/geometry.vl");
    let src = "include <geometry.vlh>\ninclude \"../include/geometry.vlh\"\nfn main():\n    let value = twice!(2)\n    print(value)\n";
    let mut inputs = Inputs {
        uri: entry.clone(),
        cache: Cache::default(),
        open: [
            (entry.clone(), Arc::new(src.to_owned())),
            (
                header.clone(),
                Arc::new("fn area(n: Int) -> Int\nmacro twice(x) = area(x) + area(x)\n".into()),
            ),
            (
                implementation.clone(),
                Arc::new(
                    "include <geometry.vlh>\nfn area(n: Int) -> Int:\n    return n*n\n".into(),
                ),
            ),
        ]
        .into(),
    };
    let s = inputs.build(None);
    assert_eq!(s.files.len(), 3);
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    assert!(
        s.analysis.diagnostics.is_empty(),
        "{:?}",
        s.analysis.diagnostics
    );
    assert_eq!(
        definition(&s, src.find("geometry").unwrap()).unwrap().uri,
        header
    );
    assert_eq!(
        definition(&s, src.find("twice").unwrap()).unwrap().uri,
        header
    );
    assert!(markdown(&s, src.rfind("value").unwrap()).contains("Int"));
    inputs.uri = header.clone();
    let h = inputs.build(None);
    assert_eq!(h.file().uri, header);
    assert_eq!(symbols(&h).len(), 2);
    inputs.uri = implementation.clone();
    inputs.open.insert(
        implementation,
        Arc::new("fn area(n: Bool) -> Int:\n    return 0\n".into()),
    );
    let broken = inputs.build(None);
    assert!(!broken.syntax.is_empty());
    assert!(
        broken
            .syntax
            .iter()
            .any(|e| e.span.start >= broken.file().base)
    );
}

#[test]
fn macro_errors_point_to_original_utf8_callsite_and_cfg_is_selected() {
    let source = "macro twice(x) = x + x\nfn main():\n    @cfg(feature = \"never\")\n    skipped()\n    print(\"几何\")\n    print(twice!(false))\n";
    let s = Snapshot::single(source);
    assert!(s.syntax.is_empty());
    assert!(!s.analysis.diagnostics.is_empty());
    assert!(
        s.analysis
            .diagnostics
            .iter()
            .all(|d| (source.find("twice!").unwrap()..source.len()).contains(&d.span.start)),
        "{:?}",
        s.analysis.diagnostics
    );
}

#[test]
fn named_argument_labels_resolve_separately_from_argument_values() {
    let src = "fn f(n: Int = 3):\n    print(n)\nfn main():\n    n = 2\n    f(n: n)\n";
    let s = Snapshot::single(src);
    let label = src.rfind("n: n").unwrap();
    assert_eq!(
        definition(&s, label).unwrap().range.start,
        Position::new(0, 5)
    );
    assert_eq!(
        definition(&s, label + 3).unwrap().range.start,
        Position::new(3, 4)
    );
    assert!(markdown(&s, label).contains("n: Int"));
}

#[test]
fn swap_and_implicit_bindings_resolve_to_their_first_declarations() {
    let src =
        "fn main():\n    var a, b = 1, 2\n    a, b = b, a\n    result = a + b\n    print(result)\n";
    let s = Snapshot::single(src);
    for (name, pos) in [
        ("a +", Position::new(1, 8)),
        ("b\n", Position::new(1, 11)),
        ("result", Position::new(3, 4)),
    ] {
        assert_eq!(
            definition(&s, src.rfind(name).unwrap())
                .unwrap()
                .range
                .start,
            pos
        );
    }
}

#[test]
fn local_function_parameters_and_captures_have_distinct_scopes() {
    let src = "fn main():\n    x = 4\n    fn add(y: Int) -> Int:\n        return x + y\n    print(add(2))\n";
    let s = Snapshot::single(src);
    for (name, pos) in [
        ("x +", Position::new(1, 4)),
        ("y\n", Position::new(2, 11)),
        ("add", Position::new(2, 7)),
    ] {
        assert_eq!(
            definition(&s, src.rfind(name).unwrap())
                .unwrap()
                .range
                .start,
            pos
        );
    }
    assert!(
        !Scope::new(&s, src.rfind("print").unwrap())
            .vars
            .contains_key("y")
    );
}

#[test]
fn comprehension_names_do_not_leak_into_the_iterable_or_next_statement() {
    let src = "fn main():\n    x = [1, 2]\n    ys = [x + 1 for x in x if x > 0]\n    print(x)\n";
    let s = Snapshot::single(src);
    for (needle, line, col) in [("x +", 2, 20), ("x if", 1, 4), ("x >", 2, 20), ("x)", 1, 4)] {
        let pos = definition(&s, src.rfind(needle).unwrap())
            .unwrap()
            .range
            .start;
        assert_eq!(pos, Position::new(line, col));
    }
}

#[test]
fn standard_math_definition_targets_real_file_and_exact_declaration() {
    let src = "from std.math import gcd as common\nfn main():\n    print(common(12, 8))\n    print(std.math.gcd(12, 8))\n    print(std . math . gcd(2, 8))\n";
    let s = Snapshot::single(src);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../stdlib/math.vl")
        .canonicalize()
        .unwrap();
    let contents = std::fs::read_to_string(&path).unwrap();
    let (line, signature) = contents
        .lines()
        .enumerate()
        .find(|(_, line)| line.starts_with("pub fn gcd("))
        .unwrap();
    let column = signature.find("gcd").unwrap() as u32;
    let expected = Range::new(
        Position::new(line as u32, column),
        Position::new(line as u32, column + 3),
    );
    for (at, _) in src.match_indices("gcd").chain(src.match_indices("common")) {
        let loc = definition(&s, at + 1).unwrap_or_else(|| panic!("definition missing at {at}"));
        assert_eq!(
            loc.uri.to_file_path().unwrap().canonicalize().unwrap(),
            path
        );
        assert_eq!(loc.range, expected);
    }
}

#[test]
fn unsaved_child_resolves_fields_and_public_methods_only() {
    use crate::analysis::{Cache, Inputs};
    use std::sync::Arc;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("virtual-project");
    let root = Url::from_file_path(path.join("main.vl")).unwrap();
    let lib = Url::from_file_path(path.join("records.vl")).unwrap();
    let src = "mod records\nfrom records import Pair\nfn use_it(p: Pair):\n    print(p.left)\n";
    let model = "pub struct Pair:\n    ### First item\n    pub left: Int\n    right: Int\n\nimpl Pair:\n    pub fn first(ref self) -> Int:\n        return self.left\n    fn hidden(ref self) -> Int:\n        return self.right\n";
    let inputs = Inputs {
        uri: root.clone(),
        open: [
            (root.clone(), Arc::new(src.into())),
            (lib.clone(), Arc::new(model.into())),
        ]
        .into(),
        cache: Cache::default(),
    };
    let s = inputs.build(None);
    let at = src.rfind("left").unwrap();
    let target = definition(&s, at).unwrap();
    assert_eq!(target.uri, lib);
    assert_eq!(target.range.start, Position::new(2, 8));
    assert!(markdown(&s, at).contains("First item"));
    let names = completion(&s, at)
        .into_iter()
        .map(|d| d.label)
        .collect::<Vec<_>>();
    assert!(
        names.contains(&"left".into()) && names.contains(&"first".into()),
        "{names:?}"
    );
    assert!(!names.contains(&"right".into()) && !names.contains(&"hidden".into()));
    let child = Inputs {
        uri: lib.clone(),
        ..inputs
    }
    .build(None);
    assert!(child.file().base > 0);
    let offset = child.file().base + model.rfind("self.right").unwrap() + 5;
    assert_eq!(
        definition(&child, offset).unwrap().range.start,
        Position::new(3, 4)
    );
    assert_eq!(symbols(&child).len(), 2);
}

#[test]
fn generic_receiver_infers_field_type_and_static_method() {
    let src = "struct Box[T]:\n    value: T\nfn main():\n    let b = Box(42)\n    print(b.value)\n";
    let s = Snapshot::single(src);
    assert!(markdown(&s, src.rfind("value").unwrap()).contains("value: Int"));
    let names = complete("fn main():\n    Vec[Int].|");
    assert!(names.contains_key("new"));
    assert!(!names.contains_key("push"));
}

#[test]
fn ignores_comments_and_string_text_but_resolves_interpolation() {
    let src = "fn main():\n    let x = 42\n    print(f\"💡 x {x}\") # x\n";
    let s = Snapshot::single(src);
    let at = src.find("{x}").unwrap() + 1;
    assert_eq!(definition(&s, at).unwrap().range.start, Position::new(1, 8));
    let expected = src[..at]
        .rsplit('\n')
        .next()
        .unwrap()
        .encode_utf16()
        .count();
    assert_eq!(
        hover(&s, at).unwrap().range.unwrap().start.character,
        expected as u32
    );
    assert!(definition(&s, src.rfind('x').unwrap()).is_none());
    assert!(hover(&s, src.find("x {").unwrap()).is_none());
    assert!(complete("fn main():\n    # std.|").is_empty());
}

fn complete(src: &str) -> BTreeMap<String, CompletionItem> {
    let at = src.find('|').unwrap();
    let source = src.replacen('|', "", 1);
    let s = Snapshot::completing(&source, at);
    completion(&s, at)
        .into_iter()
        .map(|c| (c.label.clone(), c))
        .collect()
}

#[test]
fn game_directive_and_options_do_not_duplicate_punctuation_or_settings() {
    let at = complete("@ga|");
    let insert = at["@game"].insert_text.as_deref().unwrap();
    let parsed = velo_parser::parse(&format!("@{insert}\n"));
    assert!(parsed.is_ok(), "{parsed:?}");
    let existing = complete("@ga|(width: 640)");
    assert_eq!(existing["@game"].insert_text.as_deref(), Some("game"));
    let options = complete("@game(title: \"测试, )\",\n    width: 720, |");
    assert!(!options.contains_key("title") && !options.contains_key("width"));
    assert_eq!(options.len(), 4);
    assert_eq!(options["fps"].insert_text.as_deref(), Some("fps: 0"));
    assert!(complete("# @ga|").is_empty());
    assert!(complete("print(\"@ga|\")").is_empty());
}

#[test]
fn game_imports_and_implicit_types_follow_all_embedded_sources() {
    let root = complete("from std.game import |");
    let global = complete("@game\nfn init():\n    |");
    for (&module, decls) in members::STANDARD.iter().filter(|(m, _)| game::module(m)) {
        let exports = complete(&format!("import {module}.|"));
        if let Some(child) = module.strip_prefix("std.game.") {
            assert!(root.contains_key(child), "{child}");
        }
        for d in decls.iter().filter(|d| d.public && d.target.is_none()) {
            assert!(exports.contains_key(&d.name), "{module}.{}", d.name);
            if matches!(
                d.kind,
                SymbolKind::STRUCT | SymbolKind::ENUM | SymbolKind::CLASS
            ) {
                let kind = d.completion().kind;
                assert_eq!(root[&d.name].kind, kind, "{}", d.name);
                assert_eq!(global[&d.name].kind, kind, "{}", d.name);
            }
        }
    }
    for name in ["input", "time", "audio", "sfx", "ui", "fx", "net", "d3"] {
        assert_eq!(
            global[name].kind,
            Some(CompletionItemKind::MODULE),
            "{name}"
        );
    }
}

#[test]
fn game_namespaces_preserve_all_colors_presets_and_aliases() {
    for (module, namespace, alias) in [
        ("std.game", "Color", "Ink"),
        ("std.game", "Key", "Keys"),
        ("std.game", "input", "controls"),
        ("std.game.audio", "sfx", "sound"),
        ("std.game.audio", "Wave", "Tone"),
    ] {
        let prefix = format!("{namespace}_");
        let names = complete(&format!(
            "from {module} import {namespace} as {alias}\nfn main():\n    {alias}.|"
        ));
        let public = members::STANDARD[module]
            .iter()
            .filter(|d| d.public && d.name.starts_with(&prefix))
            .collect::<Vec<_>>();
        assert!(!public.is_empty());
        assert_eq!(names.len(), public.len(), "{namespace}");
        for d in public {
            let member = d.name.strip_prefix(&prefix).unwrap();
            let detail = names[member].detail.as_deref().unwrap();
            assert!(detail.contains(&format!("{alias}.{member}")), "{detail}");
        }
    }
    let volume = complete("import std.game.audio as bus\nfn main():\n    bus.|");
    assert_eq!(
        volume["master_volume"].kind,
        Some(CompletionItemKind::PROPERTY)
    );
    assert!(volume.contains_key("Sound"));
    assert_eq!(
        complete("@game\nfn init():\n    time.|")["scale"].kind,
        Some(CompletionItemKind::PROPERTY)
    );
}

#[test]
fn game_shortcuts_respect_shadowing_and_point_to_real_implementations() {
    let shadow = complete("struct Buttons:\n    spark: Int\nfn press(sfx: Buttons):\n    sfx.|");
    assert!(shadow.contains_key("spark"));
    assert!(!shadow.contains_key("coin"));
    let src = "@game\nfn init():\n    sfx.coin()\n    Mesh.cube()\nfn draw(g):\n    g.clear_color(Color.Navy)\n";
    let s = Snapshot::single(src);
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    assert!(
        s.analysis.diagnostics.is_empty(),
        "{:?}",
        s.analysis.diagnostics
    );
    for (token, module) in [
        ("coin", "std.game.audio"),
        ("cube", "std.game.d3"),
        ("Navy", "std.game"),
    ] {
        let loc = definition(&s, src.find(token).unwrap()).unwrap();
        assert_eq!(loc.uri, crate::analysis::std_uri(module), "{token}");
        assert!(loc.range.start.line > 0);
    }
    assert!(markdown(&s, src.find("coin").unwrap()).contains("sfx.coin"));
    assert!(markdown(&s, 2).contains("fixed_update"));
    let colors = complete("@game\nfn draw(g):\n    g.clear_color(Color.|)");
    assert_eq!(colors["Gold"].kind, Some(CompletionItemKind::COLOR));
    assert_eq!(
        colors["White"].documentation,
        Some(Documentation::String("#FFFFFFFF".into()))
    );
    assert_eq!(
        colors["Transparent"].documentation,
        Some(Documentation::String("#00000000".into()))
    );
    for (receiver, expected) in [
        ("Camera3D", "new"),
        ("NetClient", "connect"),
        ("Mesh", "sphere"),
        ("fx", "burst"),
        ("ui", "button"),
        ("sfx", "gameover"),
        ("Color", "Red"),
        ("g", "rect"),
        ("Mesh.cube()", "draw"),
    ] {
        let choices = complete(&format!("@game\nfn draw(g):\n    {receiver}.|"));
        assert!(
            choices.contains_key(expected),
            "{receiver} {:?}",
            choices.keys()
        );
    }
}

fn markdown(s: &Snapshot, at: usize) -> String {
    let HoverContents::Markup(m) = hover(s, at).unwrap().contents else {
        panic!("expected markup")
    };
    assert_eq!(m.kind, MarkupKind::Markdown);
    m.value
}

#[test]
fn keywords_parameters_and_locals_respect_block_visibility() {
    let src = "fn run(n: Int):\n    let before = n\n    if true:\n        let inner = 1\n        print(before)\n    print(n)\n    let later = 0\n";
    let inside = complete(&src.replace("print(before)", "print(|before)"));
    for label in ["before", "n", "inner", "async", "fn", "catch"] {
        assert!(inside.contains_key(label), "{label}");
    }
    assert!(!inside.contains_key("later"));
    let out = complete(&src.replace("print(n)", "print(|n)"));
    assert!(out.contains_key("before"));
    assert!(!out.contains_key("inner"));
    assert!(!out.contains_key("later"));
    let trailing = complete("fn main():\n    let x = 32\n    |");
    assert!(trailing.contains_key("x"));
}

#[test]
fn region_symbol_completion_navigation_and_hover_follow_lexical_scope() {
    let src = "@noarc\nfn main():\n    region arena:\n        let xs = arena.alloc([1, 2, 3])\n        print(xs[1])\n    print(42)\n";
    let s = Snapshot::single(src);
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    assert!(
        s.analysis.diagnostics.is_empty(),
        "{:?}",
        s.analysis.diagnostics
    );
    assert!(markdown(&s, src.find("main").unwrap()).contains("@noarc"));
    let at = src.find("arena.alloc").unwrap();
    assert_eq!(
        definition(&s, at).unwrap().range.start,
        Position::new(2, 11)
    );
    assert!(markdown(&s, at).contains("region arena"));
    assert!(markdown(&s, src.find("xs[1]").unwrap()).contains("区域分配"));
    let options = complete("@noarc\nfn main():\n    region arena:\n        arena.|\n");
    assert_eq!(options["alloc"].kind, Some(CompletionItemKind::METHOD));
    let outside = complete(&src.replace("print(42)", "print(|42)"));
    assert!(!outside.contains_key("xs") && !outside.contains_key("arena"));
}

#[test]
fn region_field_hover_preserves_its_lifetime_label() {
    let src = "struct Node:\n    value: Int\nstruct Edge:\n    to: ref[g] Node\n@noarc\nfn main():\n    region g:\n        let n = g.alloc(Node(3))\n        let e = g.alloc(Edge(n))\n        print(e.to.value)\n";
    let s = Snapshot::single(src);
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    assert!(
        s.analysis.diagnostics.is_empty(),
        "{:?}",
        s.analysis.diagnostics
    );
    let detail = markdown(&s, src.rfind("to.value").unwrap());
    assert!(detail.contains("to: ref[g] Node"), "{detail}");
}

#[test]
fn borrowed_parameter_labels_and_move_modes_are_visible_in_hover() {
    let src = "@noarc\nfn inspect(owner: ref[r] Vec[Int], move taken: Vec[Int]):\n    print(owner[0])\n    print(taken[0])\n";
    let s = Snapshot::single(src);
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    assert!(markdown(&s, src.rfind("owner").unwrap()).contains("owner: ref[r] Vec[Int]"));
    assert!(markdown(&s, src.rfind("taken").unwrap()).contains("move taken: Vec[Int]"));
}

#[test]
fn unsaved_parent_policy_reaches_nested_modules_and_reverts_without_leaking() {
    use crate::analysis::{Cache, Inputs};
    use std::sync::Arc;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("virtual-ownership");
    let uri = |file: &str| Url::from_file_path(path.join(file)).unwrap();
    let root = uri("main.vl");
    let src = "mod graph\nfn main():\n    print(graph.count())\n";
    let nested = "pub fn answer() -> Int:\n    return 42\n";
    let mut inputs = Inputs {
        uri: uri("graph/nodes.vl"),
        open: [
            (root.clone(), Arc::new(format!("@noarc\n{src}"))),
            (
                uri("graph.vl"),
                Arc::new("mod nodes\npub fn count() -> Int:\n    return nodes.answer()\n".into()),
            ),
            (uri("graph/nodes.vl"), Arc::new(nested.into())),
        ]
        .into(),
        cache: Cache::default(),
    };
    let strict = inputs.build(None);
    assert!(strict.syntax.is_empty() && strict.analysis.diagnostics.is_empty());
    let at = strict.file().base + nested.find("answer").unwrap();
    assert!(markdown(&strict, at).contains("@noarc"));
    assert!(strict.analysis.instances["graph.count"].hints.noarc);
    assert!(!strict.analysis.instances["main"].hints.noarc);
    inputs.open.insert(root, Arc::new(src.into()));
    let normal = inputs.build(None);
    assert!(normal.analysis.instances.values().all(|i| !i.hints.noarc));
    let at = normal.file().base + nested.find("answer").unwrap();
    assert!(!markdown(&normal, at).contains("@noarc"));
}

#[test]
fn shadowed_name_uses_precise_type_and_nearest_definition() {
    let src = "fn main():\n    let n = 42\n    if true:\n        let n = \"inner\"\n        print(n)\n    print(n)\n";
    let s = Snapshot::single(src);
    let inner = src.find("print(n)").unwrap() + 6;
    let outer = src.rfind("print(n)").unwrap() + 6;
    assert!(markdown(&s, inner).contains("n: String"));
    assert!(markdown(&s, outer).contains("n: Int"));
    assert_eq!(
        definition(&s, inner).unwrap().range.start,
        Position::new(3, 12)
    );
    assert_eq!(
        definition(&s, outer).unwrap().range.start,
        Position::new(1, 8)
    );
}

const POINT: &str = "### Two dimensions\nstruct Point:\n    ### Horizontal measure\n    x: Int\n    y: Int\n\nimpl Point:\n    ### Current value\n    fn get(ref self) -> Int:\n        return self.x\n\nfn main():\n    let p = Point(1, 2)\n";

#[test]
fn fields_and_methods_for_incomplete_member_and_constructor() {
    for tail in ["p.|", "p.g|", "Point(1, 2).|"] {
        let options = complete(&format!("{POINT}    {tail}"));
        assert_eq!(options["x"].kind, Some(CompletionItemKind::FIELD));
        assert_eq!(options["get"].kind, Some(CompletionItemKind::METHOD));
        assert!(options["get"].detail.as_ref().unwrap().contains("-> Int"));
        assert!(!options.contains_key("fn"));
    }
}

#[test]
fn fields_methods_and_types_share_documentation_and_ranges() {
    let src = format!("{POINT}    print(p.get() + p.x)\n");
    let s = Snapshot::single(&src);
    for (loc, line, doc) in [
        ("get()", 8, "Current value"),
        ("x)", 3, "Horizontal measure"),
        ("Point(", 1, "Two dimensions"),
    ] {
        let at = src.rfind(loc).unwrap();
        assert_eq!(definition(&s, at).unwrap().range.start.line, line);
        assert!(markdown(&s, at).contains(doc), "{loc}");
    }
    let outline = symbols(&s);
    assert_eq!(outline.len(), 3);
    assert_eq!(outline[0].name, "Point");
    assert_eq!(outline[0].children.as_ref().unwrap().len(), 2);
    assert_eq!(
        outline[1].children.as_ref().unwrap()[0]
            .selection_range
            .start,
        Position::new(8, 7)
    );
    assert_eq!(outline[2].kind, SymbolKind::FUNCTION);
}

#[test]
fn implicit_prelude_completion_uses_real_declarations_and_respects_locals() {
    let names = complete("|");
    for name in [
        "print",
        "println",
        "input",
        "input_int",
        "input_float",
        "input_ints",
        "scan",
        "len",
        "sum",
        "min",
        "max",
        "abs",
        "sort",
        "swap",
        "range",
        "sorted",
        "reversed",
        "enumerate",
        "zip",
        "filter",
        "map",
        "pow",
        "gcd",
        "lcm",
    ] {
        assert!(names.contains_key(name), "{name}");
    }
    assert!(!names.contains_key("input_token") && !names.contains_key("range_step"));
    assert!(
        names["input_ints"]
            .detail
            .as_ref()
            .unwrap()
            .contains("Vec[Int]")
    );
    let methods = complete("scan.|");
    for name in ["i64", "f64", "str"] {
        assert!(methods.contains_key(name), "{name}");
    }
    assert!(!methods.contains_key("marker"));
    let local = complete("scan = [1]\nscan.|");
    assert!(local.contains_key("push") && !local.contains_key("i64"));
    let local = complete("sum = 7\nprintln(|sum)");
    assert_eq!(local["sum"].kind, Some(CompletionItemKind::VARIABLE));
    let src = "a, b = input_ints()\nprintln(gcd(a, b))\n";
    let s = Snapshot::single(src);
    for (name, path) in [("input_ints", "prelude.vl"), ("gcd", "math.vl")] {
        let at = src.find(name).unwrap();
        assert!(definition(&s, at).unwrap().uri.path().ends_with(path));
        assert!(markdown(&s, at).contains(name));
    }
}

#[test]
fn standard_exports_alias_import_and_private_helpers() {
    let modules = complete("import std.|");
    assert!(modules.contains_key("math") && modules.contains_key("collections"));
    assert!(modules.contains_key("algo") && modules.contains_key("mem"));
    assert!(complete("from std.mem import |").contains_key("Arena"));
    assert!(complete("from std.algo import |").contains_key("SegTree"));
    for src in [
        "import std.io as io\nfn main():\n    io.|",
        "fn main():\n    std.io.pr|",
        "from std.io import |",
    ] {
        let options = complete(src);
        for label in ["println", "print", "FastScanner", "FastWriter"] {
            assert!(options.contains_key(label), "{src}: {label}");
        }
        assert!(!options.contains_key("write_text"));
    }
    let src = "from std.math import gcd as common\nfn main():\n    print(common(12, 8))\n";
    let s = Snapshot::single(src);
    let at = src.rfind("common").unwrap();
    assert!(markdown(&s, at).contains("fn gcd"));
    assert!(definition(&s, at).unwrap().uri.path().ends_with("math.vl"));
}

#[test]
fn inferred_vector_and_nested_lambda_types() {
    let src = "fn main():\n    let xs = Vec.new()\n    xs.push(42)\n    let add = lambda (v: Int) => v + xs[0]\n    print(add(5))\n";
    let s = Snapshot::single(src);
    assert!(markdown(&s, src.rfind("xs").unwrap()).contains("Vec[Int]"));
    assert_eq!(
        definition(&s, src.find("v +").unwrap())
            .unwrap()
            .range
            .start
            .line,
        3
    );
    let out = complete(&src.replace("print(add(5))", "print(|add(5))"));
    assert!(!out.contains_key("v"));
    let fields = complete(&format!("{src}    xs.|"));
    assert!(fields["push"].detail.as_ref().unwrap().contains("Int"));
    assert!(fields.contains_key("sort_by"));
}

#[test]
fn documentation_belongs_only_to_adjacent_declaration() {
    let src = "### Looks up a value\n### Second paragraph\nfn get() -> Int:\n    return 42\n\n### Detached\n\nfn main():\n    print(get())\n";
    let s = Snapshot::single(src);
    let doc = markdown(&s, src.rfind("get()").unwrap());
    assert!(doc.contains("Looks up a value\nSecond paragraph"));
    assert!(!markdown(&s, src.find("main").unwrap()).contains("Detached"));
}

#[test]
fn db_rechecks_only_changed_bodies_and_relocates_hover() {
    use crate::analysis::Inputs;
    use std::sync::Arc;
    let uri = Url::parse("untitled:incremental.vl").unwrap();
    let src = "fn bump(x: Int) -> Int:\n    return x + 1\nfn main():\n    let answer = bump(41)\n    print(answer)\n";
    let mut inputs = Inputs {
        uri: uri.clone(),
        cache: velo_db::VeloDb::editor(),
        open: [(uri.clone(), Arc::new(src.to_owned()))].into(),
    };
    assert!(inputs.build(None).analysis.diagnostics.is_empty());
    let edit = src.replace("+ 1", "+ 12345");
    inputs.open.insert(uri.clone(), Arc::new(edit.clone()));
    let new = inputs.build(None);
    assert!(new.analysis.diagnostics.is_empty());
    assert!(markdown(&new, edit.rfind("answer").unwrap()).contains("Int"));
    let timings = inputs.cache.timings();
    let counts = &timings.queries["typecheck_fn"];
    assert_eq!((counts.hits, counts.misses), (1, 3), "{timings}");
    inputs
        .open
        .insert(uri.clone(), Arc::new(src.replace("+ 1", "+ false")));
    assert!(!inputs.build(None).analysis.diagnostics.is_empty());
    inputs.open.insert(uri, Arc::new(src.to_owned()));
    assert!(inputs.build(None).analysis.diagnostics.is_empty());
}

#[test]
fn transient_member_completion_queries_only_the_enclosing_function() {
    let source = format!("fn unrelated() -> Int:\n    return 4\n{POINT}    p.\n");
    let caret = source.rfind('.').unwrap() + 1;
    let s = Snapshot::completing(&source, caret);
    assert!(s.analysis.instances.contains_key("main"));
    assert!(!s.analysis.instances.contains_key("unrelated"));
    let options = completion(&s, caret);
    for expected in ["get", "x", "y"] {
        assert!(options.iter().any(|c| c.label == expected), "{expected}");
    }
}

#[test]
fn one_edit_in_a_large_document_keeps_the_other_function_memos() {
    use crate::analysis::Inputs;
    use std::sync::Arc;
    let uri = Url::parse("untitled:many.vl").unwrap();
    let src = (0..500)
        .map(|n| format!("fn item_{n}() -> Int:\n    return {n}\n"))
        .collect::<String>();
    let mut inputs = Inputs {
        uri: uri.clone(),
        cache: velo_db::VeloDb::editor(),
        open: [(uri.clone(), Arc::new(src.clone()))].into(),
    };
    assert!(inputs.build(None).analysis.diagnostics.is_empty());
    inputs.open.insert(
        uri,
        Arc::new(src.replace("return 111\n", "return 999999\n")),
    );
    let edited = inputs.build(None);
    assert!(edited.analysis.diagnostics.is_empty());
    let stats = inputs.cache.timings();
    let checks = &stats.queries["typecheck_fn"];
    assert_eq!((checks.hits, checks.misses), (499, 501), "{stats}");
    assert_eq!(edited.analysis.instances.len(), 500);
}
