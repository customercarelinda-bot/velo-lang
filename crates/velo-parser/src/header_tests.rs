use super::*;

fn parse_unit(s: &str) -> Module {
    let result = parse_header_at(s, 0);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    result.module
}

#[test]
fn include_paths_are_opaque_and_keep_global_offsets() {
    let src = "include \"local path/几何.vlh\"\ninclude <complex-a/b #1.vlh>\n";
    let p = parse_at(src, 900);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let [local, system] = p.module.includes.as_slice() else {
        panic!()
    };
    assert!(!local.system && system.system);
    assert_eq!(local.path, "local path/几何.vlh");
    assert_eq!(system.path, "complex-a/b #1.vlh");
    assert_eq!(local.span, 900..900 + src.find('\n').unwrap());
    assert_eq!(system.span.end, 899 + src.len());
}

#[test]
fn forward_signatures_are_header_only() {
    let src = "pub fn magnitude(x: Int, y: Int=0) -> Int\nasync fn update(mut v: Vec[Int])\n";
    let m = parse_unit(src);
    assert!(m.items.iter().all(|i| i.attrs.forward));
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    assert!(f.body.statements.is_empty());
    assert!(f.signature.params[1].default.is_some());
    assert!(m.items[0].public);
    assert!(parse(src).is_err());
    assert!(parse_header("fn top():\n    fn local()\n").is_err());
}

#[test]
fn type_prototypes_and_layouts_are_distinct() {
    let m = parse_unit(
        "struct V[T]\nclass Node\nenum Result[T, E]\ntrait Shape\nstruct Size:\n    x: Int\n",
    );
    assert!(m.items[..4].iter().all(|i| i.attrs.forward));
    assert!(!m.items[4].attrs.forward);
    assert!(parse("struct V[T]\n").is_err());
}

#[test]
fn generic_and_inline_bodies_and_methods_survive_header_parsing() {
    let src = "comptime fn id[T](x: T) -> T:\n    return x\n@inline\npub fn mul(x: Int) -> Int:\n    return x*x\nimpl Shape:\n    fn size(self) -> Int\n    @inline\n    fn twice(self) -> Int:\n        return 2 * self.size()\n";
    let m = parse_unit(src);
    assert!(m.items[0].attrs.comptime && m.items[1].attrs.inline);
    assert!(!m.items[0].attrs.forward && !m.items[1].attrs.forward);
    let ItemKind::Impl { methods, .. } = &m.items[2].kind else {
        panic!()
    };
    assert!(methods[0].attrs.forward);
    assert!(!methods[1].attrs.forward && methods[1].attrs.inline);
}

#[test]
fn disabled_imports_and_includes_do_not_reach_the_loader() {
    let src = "@cfg(not(os = \"windows\"))\ninclude <unix.vlh>\n@cfg(feature = \"simd\")\nimport std.simd\nfn main():\n    @cfg(arch = \"arm\")\n    std.arm.run()\n    print(std.math.PI)\n";
    let mut m = parse(src).unwrap();
    assert_eq!(m.std_modules.len(), 3);
    m.apply_cfg(&CfgOptions {
        os: "windows".into(),
        arch: "x86_64".into(),
        ..Default::default()
    });
    assert_eq!(m.std_modules.into_iter().collect::<Vec<_>>(), ["std.math"]);
    assert!(m.includes.is_empty());
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(f.body.statements.len(), 1);
}

#[test]
fn raw_header_can_be_selected_multiple_times() {
    let raw = parse_unit(
        "@cfg(any(os=\"unix\", arch=\"x86_64\"))\n@cfg(all(feature=\"simd\",not(opt=\"O0\")))\n@inline\nfn f() -> Int:\n    return 1\n",
    );
    let mut debug = raw.clone();
    debug.apply_cfg(&CfgOptions::default());
    assert!(debug.items.is_empty());
    let mut release = raw.clone();
    release.apply_cfg(&CfgOptions {
        arch: "x86_64".into(),
        opt: "O3".into(),
        features: ["simd".to_string()].into(),
        ..Default::default()
    });
    assert_eq!(release.items.len(), 1);
    assert!(release.items[0].attrs.inline);
    assert_eq!(raw.items[0].attrs.cfg.len(), 2);
}

#[test]
fn conditional_members_are_removed_before_layout_or_dispatch() {
    let mut m = parse_unit(
        "struct Flags:\n    @cfg(feature=\"simd\")\n    simd: Bool\n    other: Bool\nenum X:\n    @cfg(feature=\"simd\")\n    SIMD\n    BASE\nimpl Flags:\n    @cfg(feature=\"simd\")\n    fn fast(self)\n    fn safe(self)\n",
    );
    m.apply_cfg(&CfgOptions::default());
    let ItemKind::Struct { fields, .. } = &m.items[0].kind else {
        panic!()
    };
    let ItemKind::Enum { variants, .. } = &m.items[1].kind else {
        panic!()
    };
    let ItemKind::Impl { methods, .. } = &m.items[2].kind else {
        panic!()
    };
    assert_eq!((fields.len(), variants.len(), methods.len()), (1, 1, 1));
    assert_eq!(fields[0].name.text, "other");
    assert_eq!(variants[0].name.text, "BASE");
    assert_eq!(methods[0].function.signature.name.text, "safe");
}

#[test]
fn expression_and_block_macros_preserve_user_ast() {
    let src = "macro twice(x) = x + x\nmacro cube(x) => x*x*x\nmacro trace(x):\n    let tmp = x\n    print(tmp)\nfn f():\n    trace!(twice!(2))\n";
    let m = parse(src).unwrap();
    assert_eq!(m.macros.len(), 3);
    assert!(matches!(m.macros[0].body, MacroBody::Expr(_)));
    let MacroBody::Block(ref block) = m.macros[2].body else {
        panic!()
    };
    assert_eq!(block.statements.len(), 2);
    let ItemKind::Function(ref f) = m.items[0].kind else {
        panic!()
    };
    let StmtKind::Expr(Expr {
        kind: ExprKind::Call { callee, .. },
        ..
    }) = &f.body.statements[0].kind
    else {
        panic!()
    };
    let ExprKind::Name(n) = &callee.kind else {
        panic!()
    };
    assert_eq!(n.text, "trace!");
    assert_eq!(&src[n.span.clone()], "trace!");
}

#[test]
fn malformed_headers_recover_at_the_next_declaration() {
    for invalid in [
        "include <missing.vlh",
        "include <>",
        "include \"bad.vl\"",
        "include path",
        "macro dup(x, x) = x",
        "@cfg(not())",
        "@cfg(bad=\"bad\")",
        "@cfg(feature=true)",
        "@cfg(opt=\"O7\")",
        "@cfg(all())",
        "@inline\n@inline",
        "@extern(\"bad\")\n@test\nfn bad()",
    ] {
        let s = format!("{invalid}\nfn valid() -> Int\n");
        let r = parse_header_at(&s, 0);
        assert!(!r.diagnostics.is_empty(), "{invalid}");
        assert!(!r.diagnostics[0].help.is_empty());
        assert!(
            r.module
                .items
                .iter()
                .any(|i| matches!(&i.kind,ItemKind::Function(f) if f.signature.name.text=="valid")),
            "{s}\n{r:?}"
        );
    }
}

#[test]
fn cfg_nesting_uses_the_parser_depth_limit() {
    let s = format!(
        "@cfg({}os=\"linux\"{})\nfn f()\n",
        "not(".repeat(250),
        ")".repeat(250)
    );
    assert!(
        parse_header_at(&s, 0)
            .diagnostics
            .iter()
            .any(|d| d.message.contains("Nesting"))
    );
}

#[test]
fn header_keywords_remain_usable_as_names() {
    parse("fn main():\n    include = 1\n    macro = 2\n    comptime = include < macro\n    print(comptime)\n").unwrap();
}
