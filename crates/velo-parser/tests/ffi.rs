use velo_ast::{Borrow, ItemKind};
use velo_parser::{parse, parse_header};

#[test]
fn external_decl_keeps_symbol_and_source_span() {
    let src =
        "### Scalar\n@link(r\"C:\\fixture\\math.dll\")\npub extern \"C\" fn scale(x: f32) -> f32\n";
    let m = parse(src).unwrap();
    let item = &m.items[0];
    let ItemKind::Function(f) = &item.kind else {
        panic!()
    };
    assert!(item.public && f.is_extern_c());
    assert_eq!(f.external.as_deref(), Some(r"$c:C:\fixture\math.dll:scale"));
    assert_eq!(&src[f.signature.name.span.clone()], "scale");
    assert!(f.body.statements.is_empty());
    assert!(!item.attrs.forward);
}

#[test]
fn c_header_has_no_velo_definition_and_keeps_struct_modes() {
    let m = parse_header(
        "@repr(C) struct Point\nextern \"C\" fn translate(ref a: Point, mut b: Point)\n",
    )
    .unwrap();
    assert!(m.items[0].attrs.forward && m.items[0].attrs.repr_c);
    let ItemKind::Function(f) = &m.items[1].kind else {
        panic!()
    };
    assert_eq!(f.external.as_deref(), Some("$c:translate"));
    assert!(!m.items[1].attrs.forward);
    assert_eq!(f.signature.params[0].mode, Borrow::Ref);
    assert_eq!(f.signature.params[1].mode, Borrow::RefMut);
}

#[test]
fn ordinary_extern_identifier_and_std_bindings_are_unchanged() {
    let m = parse("@extern(\"velo_std_x\")\nfn std_entry()\nfn extern(extern: Int) -> Int:\n    return extern\n").unwrap();
    for item in m.items {
        let ItemKind::Function(f) = item.kind else {
            panic!()
        };
        assert!(!f.is_extern_c());
    }
}

#[test]
fn invalid_abi_decorators_and_forged_markers_are_rejected() {
    for src in [
        "extern \"Rust\" fn f()",
        "extern \"C\" async fn f()",
        "extern \"C\" fn f():\n    return",
        "@extern(\"$c:bad\")\nfn f()",
        "@extern(\"velo_std_x\")\nextern \"C\" fn f()",
        "@test\nextern \"C\" fn f()",
        "@kernel\nextern \"C\" fn f()",
        "@repr(C)\nclass A:\n    x: Int",
        "@repr(C)\nfn f():\n    return",
        "@repr(C)\n@repr(C)\nstruct A:\n    x: Int",
        "@repr(Rust)\nenum State:\n    Ok",
        "@link(\"\")\nextern \"C\" fn f()",
        "@link(\"math\")\nfn f():\n    return",
        "fn main():\n    @repr(C)\n    return",
    ] {
        let err = parse(src).expect_err(src);
        assert!(!err.help.is_empty(), "{src}");
    }
}
