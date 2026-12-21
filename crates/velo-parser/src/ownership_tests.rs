use super::*;

fn function(item: &Item) -> &Function {
    let ItemKind::Function(f) = &item.kind else {
        panic!("expected function")
    };
    f
}

#[test]
fn noarc_file_marks_methods_and_child_modules_even_when_rebased() {
    let src = "### 模块\n@noarc module\nmod child\nfn f():\n    return\nimpl Node:\n    fn get(self):\n        return\n";
    let parsed = parse_at(src, 600);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let items = &parsed.module.items;
    assert!(items[0].attrs.hints.noarc && items[1].attrs.hints.noarc);
    let ItemKind::Impl { methods, .. } = &items[2].kind else {
        panic!()
    };
    assert!(methods[0].attrs.hints.noarc);
    assert_eq!(
        function(&items[1]).span.start,
        600 + src.find("fn f").unwrap()
    );
    assert_eq!(parsed.module.docs[0].text, "模块");
}

#[test]
fn noarc_function_decorator_never_leaks_to_siblings() {
    let m=parse("@noarc mod graph\nmod other\n@inline(always)\n@noarc\n\npub fn f():\n    return\nfn g():\n    return\nimpl P:\n    @noarc fn a(self):\n        return\n    fn b(self):\n        return\n").unwrap();
    assert!(m.items[0].attrs.hints.noarc && !m.items[1].attrs.hints.noarc);
    assert_eq!(m.items[2].attrs.hints.inline, InlinePolicy::Always);
    assert!(m.items[2].attrs.hints.noarc && !m.items[3].attrs.hints.noarc);
    let ItemKind::Impl { methods, .. } = &m.items[4].kind else {
        panic!()
    };
    assert!(methods[0].attrs.hints.noarc && !methods[1].attrs.hints.noarc);
}

#[test]
fn regions_nest_support_cfg_and_leave_region_as_an_ordinary_name() {
    let src = "fn region(region: Int):\n    region a:\n        region b:\n            @cfg(feature = \"unavailable\")\n            let hidden = std.math.PI\n            let node = b.alloc(region)\n    region(1)\n";
    let mut m = parse(src).unwrap();
    m.apply_cfg(&CfgOptions::default());
    assert!(m.std_modules.is_empty());
    let stmts = &function(&m.items[0]).body.statements;
    let StmtKind::Region { name, body } = &stmts[0].kind else {
        panic!()
    };
    assert_eq!(name.text, "a");
    let StmtKind::Region { name, body } = &body.statements[0].kind else {
        panic!()
    };
    assert_eq!(&src[name.span.clone()], "b");
    assert_eq!(body.statements.len(), 1);
    assert_eq!(
        &src[body.statements[0].span.clone()],
        "let node = b.alloc(region)"
    );
    assert!(matches!(stmts[1].kind, StmtKind::Expr(_)));
}

#[test]
fn ownership_and_borrow_parameters_preserve_abi_modes_and_region_names() {
    let src = "@noarc\npub fn take(move a: Vec[Int], b: ref[r] P, c: ref mut[r] P, ref mut d: P, ref mut: P) -> ref[r] P\n";
    let m = parse_header(src).unwrap();
    let sig = &function(&m.items[0]).signature;
    assert_eq!(
        sig.params
            .iter()
            .map(|p| (p.owned, p.mode))
            .collect::<Vec<_>>(),
        [
            (true, Borrow::Value),
            (false, Borrow::Ref),
            (false, Borrow::RefMut),
            (false, Borrow::RefMut),
            (false, Borrow::Ref)
        ]
    );
    assert!(sig.params[2].implicit_mut);
    assert_eq!(sig.params[4].name.text, "mut");
    for ty in [
        sig.params[1].ty.as_ref(),
        sig.params[2].ty.as_ref(),
        sig.result.as_ref(),
    ] {
        let TypeKind::Borrow {
            region: Some(name),
            inner,
            ..
        } = &ty.unwrap().kind
        else {
            panic!()
        };
        assert_eq!(&src[name.span.clone()], "r");
        assert_eq!(&src[inner.span.clone()], "P");
    }
}

#[test]
fn marked_fields_and_locals_have_relocatable_spans() {
    let src = "struct Pair:\n    first: ref[r] Node\n    second: ref mut[s] Vec[Int]\n@noarc fn f():\n    region arena:\n        let r: ref[arena] Pair = ref p\n";
    let mut module = parse(src).unwrap();
    map_spans(&mut module, |s| *s = s.start + 99..s.end + 99);
    assert_eq!(module, parse_at(src, 99).module);
    let ItemKind::Struct { fields, .. } = &module.items[0].kind else {
        panic!()
    };
    let TypeKind::Borrow {
        mode,
        region: Some(label),
        ..
    } = &fields[1].ty.kind
    else {
        panic!()
    };
    assert_eq!(*mode, Borrow::RefMut);
    assert_eq!(label.text, "s");
}

#[test]
fn borrow_prefix_binds_member_and_index_but_not_binary_ops() {
    let src = "ref mut a.items[0] + ref y";
    let e = parse_expression(src).unwrap();
    let ExprKind::Binary { left, right, .. } = e.kind else {
        panic!()
    };
    assert_eq!(&src[left.span.clone()], "ref mut a.items[0]");
    let ExprKind::Unary {
        op: UnaryOp::RefMut,
        operand,
    } = left.kind
    else {
        panic!()
    };
    assert!(matches!(operand.kind, ExprKind::Index { .. }));
    assert!(matches!(
        right.kind,
        ExprKind::Unary {
            op: UnaryOp::Ref,
            ..
        }
    ));
    let args = parse_expression("f(ref x, ref mut y, move z)").unwrap();
    let ExprKind::Call { args, .. } = args.kind else {
        panic!()
    };
    assert_eq!(args[0].mode, Borrow::Ref);
    assert_eq!(args[1].mode, Borrow::RefMut);
    assert!(matches!(
        args[2].value.kind,
        ExprKind::Unary {
            op: UnaryOp::Move,
            ..
        }
    ));
}

#[test]
fn nested_callable_borrows_preserve_region_names_and_old_style_parameter_modes() {
    let m =
        parse("type Check = fn(ref Vec[Int], ref var Node, ref mut[r] Vec[Int]) -> ref[r] Node\n")
            .unwrap();
    let ItemKind::Alias { ty, .. } = &m.items[0].kind else {
        panic!()
    };
    let TypeKind::Function { params, result } = &ty.kind else {
        panic!()
    };
    assert_eq!(params[0].mode, Borrow::Ref);
    assert!(matches!(params[0].ty.kind, TypeKind::Named { .. }));
    assert_eq!(params[1].mode, Borrow::RefMut);
    assert!(matches!(params[1].ty.kind, TypeKind::Named { .. }));
    assert_eq!(params[2].mode, Borrow::RefMut);
    assert!(
        matches!(&params[2].ty.kind, TypeKind::Borrow {region:Some(name),..} if name.text == "r")
    );
    assert!(
        matches!(&result.kind, TypeKind::Borrow {mode:Borrow::Ref,region:Some(name),..} if name.text == "r")
    );
}

#[test]
fn broken_region_headers_recover_at_sibling_statements() {
    let m = parse_recovering(
        "@noarc fn f():\n    region a\n        print(1)\n    region b:\n        print(2)\n    print(3)\nfn after():\n    return\n",
    );
    assert_eq!(m.diagnostics.len(), 1);
    assert_eq!(m.module.items.len(), 2);
    let statements = &function(&m.module.items[0]).body.statements;
    assert_eq!(statements.len(), 2);
    assert!(matches!(&statements[0].kind,StmtKind::Region{name,..} if name.text=="b"));
    assert!(matches!(&statements[1].kind, StmtKind::Expr(_)));
}

#[test]
fn malformed_ownership_syntax_is_rejected() {
    for src in [
        "@noarc\n@noarc\nfn f():\n    return",
        "fn f():\n    region :\n        return",
        "fn f():\n    region a\n        return",
        "@noarc\nstruct P:\n    x: Int",
        "fn f():\n    @noarc\n    print(3)",
        "fn f(move x: ref Int):\n    return",
        "fn f(ref x: ref Int):\n    return",
        "fn f(x: ref[] Int):\n    return",
        "fn f():\n    return\n@noarc module\nfn g():\n    return",
    ] {
        let diagnostic = parse(src).expect_err(src);
        assert!(
            diagnostic.message.contains(" / ") && !diagnostic.help.is_empty(),
            "{src}"
        );
        assert!(src.get(diagnostic.span).is_some(), "{src}");
    }
}
