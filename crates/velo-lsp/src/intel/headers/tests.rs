use super::{declaration, implementation};
use crate::analysis::{Cache, Inputs, Snapshot};
use crate::intel::{completion, definition};
use std::path::Path;
use std::sync::Arc;
use tower_lsp::lsp_types::{CompletionItemKind, CompletionTextEdit, Position, Range, Url};

fn uri(path: &str) -> Url {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/header_demo")
        .canonicalize()
        .unwrap();
    Url::from_file_path(root.join(path)).unwrap()
}

fn load(file: &str, open: &[(&str, &str)]) -> Snapshot {
    Inputs {
        uri: uri(file),
        cache: Cache::default(),
        open: open
            .iter()
            .map(|(p, content)| (uri(p), Arc::new((*content).into())))
            .collect(),
    }
    .build(None)
}

fn at(s: &Snapshot, name: &str) -> usize {
    s.file().base + s.file().source.find(name).unwrap()
}

#[test]
fn header_demo_navigates_types_and_functions_in_both_directions() {
    let h = load("include/geometry.vlh", &[]);
    let c = load("src/geometry.vl", &[]);
    for name in ["Point", "norm_squared"] {
        let def = implementation(&h, at(&h, name) + 1).unwrap();
        let decl = declaration(&c, at(&c, name) + 1).unwrap();
        assert_eq!(def.uri, c.file().uri);
        assert_eq!(decl.uri, h.file().uri);
        let dc = at(&c, name);
        let dh = at(&h, name);
        assert_eq!(def.range, c.file().range(dc..dc + name.len()));
        assert_eq!(decl.range, h.file().range(dh..dh + name.len()));
    }
}

#[test]
fn new_unsaved_nested_pair_and_call_site_share_the_same_index() {
    let main = "include <sub/pair.vlh>\nfn main():\n    print(area(2))\n";
    let header = "fn area(n: Int) -> Int\n";
    let body = "### 🚀 面积\nfn area(n: Int) -> Int:\n    return n * n\n";
    let open = [
        ("src/main.vl", main),
        ("include/sub/pair.vlh", header),
        ("src/sub/pair.vl", body),
    ];
    let s = load("src/main.vl", &open);
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    let pos = at(&s, "area");
    assert_eq!(declaration(&s, pos).unwrap().uri, uri(open[1].0));
    let def = implementation(&s, pos).unwrap();
    assert_eq!(def.uri, uri(open[2].0));
    assert_eq!(def.range.start, Position::new(1, 3));
    assert_eq!(implementation(&s, at(&s, "pair")).unwrap().uri, def.uri);
    assert_eq!(definition(&s, at(&s, "pair")).unwrap().uri, uri(open[1].0));

    // 入口不再引用该头文件，单独打开任意一边仍然能查到另一侧。
    let h = load(open[1].0, &open[1..]);
    let c = load(open[2].0, &open[1..]);
    assert_eq!(implementation(&h, at(&h, "area")).unwrap(), def);
    assert_eq!(declaration(&c, at(&c, "area")).unwrap().uri, h.file().uri);
}

#[test]
fn method_owner_and_shadowed_locals_disambiguate_names() {
    let header = "struct A\nstruct B\nimpl A:\n    fn read(self) -> Int\nimpl B:\n    fn read(self) -> Int\nfn size() -> Int\n";
    let body = "struct A:\n    n: Int\nstruct B:\n    n: Int\nimpl B:\n    fn read(self) -> Int:\n        return self.n\nimpl A:\n    fn read(self) -> Int:\n        return self.n\nfn size() -> Int:\n    return 2\n";
    let open = [
        (
            "src/main.vl",
            "include <pair.vlh>\nfn main():\n    let size = 7\n    print(size)\n    let b = B(4)\n    print(b.read())\n",
        ),
        ("include/pair.vlh", header),
        ("src/pair.vl", body),
    ];
    let h = load(open[1].0, &open);
    assert!(h.syntax.is_empty(), "{:?}", h.syntax);
    assert_eq!(
        implementation(&h, at(&h, "read")).unwrap().range.start.line,
        8
    );
    let c = load(open[2].0, &open);
    assert_eq!(declaration(&c, at(&c, "read")).unwrap().range.start.line, 5);
    let m = load(open[0].0, &open);
    assert!(implementation(&m, at(&m, "size)")).is_none());
    assert_eq!(
        declaration(&m, at(&m, "size)")).unwrap().range.start.line,
        2
    );
    assert_eq!(
        implementation(&m, at(&m, "read")).unwrap().range.start.line,
        5
    );
}

#[test]
fn candidate_paths_refresh_when_headers_implementations_or_manifest_appear() {
    let primary = ("src/main.vl", "include \"pair.vlh\"\n");
    let header = ("include/pair.vlh", "fn answer() -> Int\n");
    let s = load(primary.0, &[primary]);
    assert!(s.depends_on(&uri("src/pair.vlh")));
    assert!(s.depends_on(&uri(header.0)));
    assert!(s.depends_on(&uri("velo.toml")));
    assert!(!s.depends_on(&uri("other/velo.toml")));
    assert!(s.offers_header(&uri("include/new/unknown.vlh")));
    assert!(s.offers_header(&uri("src/local.vlh")));
    assert!(!s.offers_header(&uri("other/unknown.vlh")));
    let h = load(header.0, &[primary, header]);
    assert!(h.depends_on(&uri("src/pair.vl")));
    assert!(implementation(&h, at(&h, "answer")).is_none());
    let mismatched = load(
        header.0,
        &[
            primary,
            header,
            ("src/pair.vl", "fn answer() -> Bool:\n    return true\n"),
        ],
    );
    assert!(implementation(&mismatched, at(&mismatched, "answer")).is_none());
}

#[test]
fn custom_manifest_search_directory_supports_nested_unwritten_files() {
    let root = std::env::temp_dir().join(format!(
        "velo-lsp-includes-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let manifest = root.join("velo.toml");
    std::fs::write(
        &manifest,
        "[package]\nname = 'drafts'\nversion = '0.1.0'\n[build]\ninclude_dirs = ['api']\n",
    )
    .unwrap();
    let entry = Url::from_file_path(root.join("src/main.vl")).unwrap();
    let header = Url::from_file_path(root.join("api/math/point.vlh")).unwrap();
    let body = Url::from_file_path(root.join("src/math/point.vl")).unwrap();
    let s = Inputs {
        uri: entry.clone(),
        cache: Cache::default(),
        open: [
            (
                entry,
                Arc::new("include <math/point.vlh>\nfn main():\n    print(len2())\n".into()),
            ),
            (header.clone(), Arc::new("fn len2() -> Int\n".into())),
            (
                body.clone(),
                Arc::new("fn len2() -> Int:\n    return 9\n".into()),
            ),
        ]
        .into(),
    }
    .build(None);
    let canonical = root.canonicalize().unwrap();
    let draft = Url::from_file_path(canonical.join("api/math/point.vlh")).unwrap();
    assert!(s.depends_on(&draft));
    assert_eq!(
        crate::analysis::path_uri(&root.join("api/unused/../math/point.vlh")),
        Some(draft)
    );
    assert!(s.offers_header(&header));
    assert!(s.depends_on(&Url::from_file_path(canonical.join("velo.toml")).unwrap()));
    std::fs::remove_file(manifest).unwrap();
    std::fs::remove_dir(root).unwrap();
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    assert_eq!(completion(&s, at(&s, "point") + 1)[0].label, "point.vlh");
    assert_eq!(declaration(&s, at(&s, "len2")).unwrap().uri, header);
    assert_eq!(implementation(&s, at(&s, "len2")).unwrap().uri, body);
}

#[cfg(windows)]
#[test]
fn unwritten_header_normalizes_its_existing_parent_but_keeps_the_client_uri() {
    // Force different spellings even when Windows has disabled 8.3 file names.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/header_demo");
    let existing = root.join("INCLUDE");
    let pending = "nested/missing.vlh";
    let path = existing.join(pending);
    let client = uri("INCLUDE/nested/missing.vlh");
    let canonical = Url::from_file_path(existing.canonicalize().unwrap().join(pending)).unwrap();
    assert_eq!(crate::analysis::path_uri(&path), Some(canonical));
    let s = load(
        "src/main.vl",
        &[
            ("src/main.vl", "include <nested/missing.vlh>\n"),
            ("INCLUDE/nested/missing.vlh", "const ID: Int = 7\n"),
        ],
    );
    let pos = at(&s, "missing");
    assert_eq!(completion(&s, pos + 1)[0].label, "missing.vlh");
    assert_eq!(definition(&s, pos).unwrap().uri, client);
}

#[test]
fn quoted_header_shadows_search_path_even_before_first_save() {
    let src = "include \"geometry.vlh\"\n";
    let s = load(
        "src/main.vl",
        &[
            ("src/main.vl", src),
            ("src/geometry.vlh", "const ID: Int = 5\n"),
        ],
    );
    assert_eq!(
        definition(&s, at(&s, "geometry")).unwrap().uri,
        uri("src/geometry.vlh")
    );
}

#[test]
fn include_completion_search_order_folders_utf16_edits_and_delimiters() {
    let src = concat!(
        "include \"lo\"\n",
        "include <lo>\n",
        "include <ge\n",
        "include <sub/🦀/maXXX>\n",
        "include <su\n",
        "include \"../include/geo\"\n",
    );
    let s = load(
        "src/main.vl",
        &[
            ("src/main.vl", src),
            ("src/local.vlh", ""),
            ("include/sub/🦀/math.vlh", ""),
        ],
    );
    let items = |p: &str| completion(&s, at(&s, p) + p.len());
    assert_eq!(items("\"lo")[0].label, "local.vlh");
    assert!(items("<lo").is_empty());
    let system = items("<ge");
    assert_eq!(system.len(), 1);
    assert_eq!(system[0].label, "geometry.vlh");
    let Some(CompletionTextEdit::Edit(edit)) = &system[0].text_edit else {
        panic!()
    };
    assert_eq!(edit.new_text, "geometry.vlh>");
    let nested = items("🦀/ma");
    assert_eq!(nested[0].kind, Some(CompletionItemKind::FILE));
    let Some(CompletionTextEdit::Edit(edit)) = &nested[0].text_edit else {
        panic!()
    };
    assert_eq!(
        edit.range,
        Range::new(Position::new(3, 16), Position::new(3, 21))
    );
    assert_eq!(edit.new_text, "math.vlh");
    let dir = items("<su");
    assert_eq!(dir[0].kind, Some(CompletionItemKind::FOLDER));
    assert_eq!(dir[0].label, "sub/");
    assert_eq!(items("../include/geo")[0].label, "geometry.vlh");
}

#[test]
fn include_completion_does_not_trigger_in_comments_or_multiline_strings() {
    let src = "# include <ge\nlet msg = \"\"\"\ninclude <ge\n\"\"\"\n";
    let s = load("src/main.vl", &[("src/main.vl", src)]);
    for (pos, _) in src.match_indices("<ge") {
        assert!(completion(&s, s.file().base + pos + 3).is_empty());
    }
}

#[test]
fn header_macro_preserves_ctfe_coordinates_and_lowerable_inline_preview() {
    use crate::intel::{hover, inlay_hints};
    use tower_lsp::lsp_types::{HoverContents, InlayHintLabel};
    let header = concat!(
        "macro double(x) = x + x\n",
        "comptime fn square(n: Int) -> Int:\n    return n * n\n",
        "@inline(always)\nfn bump(n: Int) -> Int\n",
    );
    let main = concat!(
        "include <pair.vlh>\n",
        "fn main():\n",
        "    let v = double!(2)\n",
        "    let x = square(3)\n",
        "    print(bump(v + x))\n",
    );
    let open = [
        ("src/main.vl", main),
        ("include/pair.vlh", header),
        (
            "src/pair.vl",
            "fn bump(n: Int) -> Int:\n    return double!(n)\n",
        ),
    ];
    let s = load(open[0].0, &open);
    assert!(s.syntax.is_empty(), "{:?}", s.syntax);
    assert!(
        s.analysis.diagnostics.is_empty(),
        "{:?}",
        s.analysis.diagnostics
    );
    let hints = inlay_hints(&s, s.file().range(0..main.len()));
    for (position, label) in [
        (Position::new(2, 9), ": Int"),
        (Position::new(3, 21), " = 9"),
    ] {
        assert!(
            hints.iter().any(|h| h.position == position
                && matches!(&h.label, InlayHintLabel::String(text) if text == label)),
            "{hints:?}"
        );
    }
    let call = at(&s, "bump");
    assert_eq!(
        implementation(&s, call).unwrap().range.start,
        Position::new(0, 3)
    );
    let HoverContents::Markup(content) = hover(&s, call).unwrap().contents else {
        panic!()
    };
    assert!(content.value.contains("已内联 1/1"), "{}", content.value);
    // 头文件里的宏同时展开在两个不同的函数内，预览后还要保留各展开点的调用表。
    velo_ir::lower_program(&s.analysis).unwrap();
    assert_eq!(
        definition(&s, at(&s, "v +")).unwrap().range.start,
        Position::new(2, 8)
    );
}
