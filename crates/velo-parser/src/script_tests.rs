use super::*;
use velo_ast::{ExprKind as E, StmtKind as S};

fn main_fn(module: &Module) -> &Function {
    let mut mains = module.items.iter().filter_map(|item| match &item.kind {
        ItemKind::Function(f) if f.signature.name.text == "main" => Some(f),
        _ => None,
    });
    let entry = mains.next().expect("missing entry point");
    assert!(mains.next().is_none());
    entry
}

#[test]
fn implicit_main_keeps_byte_offsets_and_unpacked_bindings() {
    let src = "# 求和\na, b = input_ints()\nprintln(a + b)\n";
    let p = parse_at(src, 170);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let entry = main_fn(&p.module);
    let start = 170 + src.find("a, b").unwrap();
    assert_eq!(entry.signature.name.span, start..start);
    assert_eq!(entry.span, start..170 + src.trim_end().len());
    assert!(entry.signature.params.is_empty());
    assert_eq!(entry.body.statements.len(), 2);
    assert!(matches!(
        &entry.body.statements[0].kind,
        S::Multi { targets, mutable: None, .. } if targets.len() == 2
    ));
    assert_eq!(
        entry.body.statements[1].span.start,
        170 + src.find("println").unwrap()
    );
    let mut local = parse(src).unwrap();
    map_spans(&mut local, |s| *s = s.start + 170..s.end + 170);
    assert_eq!(p.module, local);
}

#[test]
fn module_declarations_and_executable_statements_have_different_scopes() {
    let module = parse("import std.io\nconst N: Int = 3\nvar total = 0\nfn scale(n: Int) -> Int:\n    return n * 2\nfor i in 0..N:\n    total = total + scale(i)\nprintln(total)").unwrap();
    assert_eq!(module.items.len(), 4);
    assert!(matches!(module.items[0].kind, ItemKind::Import { .. }));
    assert!(matches!(module.items[1].kind, ItemKind::Global { .. }));
    assert!(
        matches!(&module.items[2].kind, ItemKind::Function(f) if f.signature.name.text == "scale")
    );
    let body = &main_fn(&module).body;
    assert!(matches!(
        body.statements[0].kind,
        S::Binding { mutable: true, .. }
    ));
    assert!(matches!(body.statements[1].kind, S::For { .. }));
    assert!(matches!(body.statements[2].kind, S::Expr(_)));
}

#[test]
fn declaration_only_sources_and_headers_do_not_gain_entry_points() {
    assert!(parse("# comment").unwrap().items.is_empty());
    let module = parse("fn util():\n    return").unwrap();
    assert_eq!(module.items.len(), 1);
    assert!(
        matches!(&module.items[0].kind, ItemKind::Function(f) if f.signature.name.text == "util")
    );
    assert!(parse_header("x = 1\nprint(x)").is_err());
    let explicit = parse("fn main():\n    return").unwrap();
    assert_eq!(&main_fn(&explicit).signature.name.span, &(3..7));
}

#[test]
fn conflicting_entry_points_diagnose_the_script_statement() {
    for src in [
        "fn main():\n    return\nprint(1)",
        "print(1)\nfn main():\n    return",
    ] {
        let err = parse(src).unwrap_err();
        assert!(err.message.contains("explicit main"));
        assert_eq!(&src[err.span], "print(1)");
    }
}

#[test]
fn cfg_selects_an_explicit_or_implicit_main_before_name_resolution() {
    let source = r#"@cfg(feature = "script")
@likely
if true:
    print(sorted([1]))
@cfg(not(feature = "script"))
fn main():
    print(gcd(4, 6))
@cfg(feature = "script")
print(input_int())
"#;
    let raw = parse(source).unwrap();
    let mut explicit = raw.clone();
    explicit.apply_cfg(&CfgOptions::default());
    assert!(!main_fn(&explicit).signature.name.span.is_empty());
    assert_eq!(
        explicit.std_modules.into_iter().collect::<Vec<_>>(),
        ["std.math"]
    );
    let mut script = raw;
    script.apply_cfg(&CfgOptions {
        features: ["script".to_owned()].into(),
        ..Default::default()
    });
    let entry = main_fn(&script);
    assert!(entry.signature.name.span.is_empty());
    assert_eq!(entry.body.statements.len(), 2);
    assert_eq!(entry.body.statements[0].likely, Some(true));
    assert_eq!(
        script.std_modules.into_iter().collect::<Vec<_>>(),
        ["std.prelude"]
    );
}

#[test]
fn cfg_preserves_active_entry_locations_and_does_not_hide_duplicates() {
    let source = "@cfg(feature = \"skip\")\nprint(0)\nprint(42)\n@cfg(feature = \"main\")\nfn main():\n    print(1)";
    let mut active = parse(source).unwrap();
    let mut both = active.clone();
    active.apply_cfg(&CfgOptions::default());
    let entry = main_fn(&active);
    assert_eq!(&source[entry.span.clone()], "print(42)");
    assert_eq!(entry.signature.name.span.start, entry.span.start);
    both.apply_cfg(&CfgOptions {
        features: ["main".to_owned()].into(),
        ..Default::default()
    });
    // Both names must reach sema, where duplicate module symbols are rejected.
    assert_eq!(both.items.len(), 2);

    let mut empty = parse("fn main():\n    @cfg(feature = \"skip\")\n    print(0)").unwrap();
    empty.apply_cfg(&CfgOptions::default());
    assert!(main_fn(&empty).body.statements.is_empty());
}

#[test]
fn script_preserves_contextual_names_noarc_and_branch_hints() {
    let module = parse("@noarc module\ninclude = 1\nmacro = 2\ncomptime = include + macro\n@likely\nif comptime == 3:\n    print(42)").unwrap();
    assert!(module.items[0].attrs.hints.noarc);
    let body = &main_fn(&module).body;
    assert_eq!(body.statements.len(), 4);
    assert_eq!(body.statements[3].likely, Some(true));
}

#[test]
fn pipeline_keeps_stage_arguments_and_predicate_closure() {
    let src = "nums |> filter(x => x > 0) |> sorted |> println";
    let expr = parse_expression(src).unwrap();
    let E::Pipe { input, stage } = expr.kind else {
        panic!()
    };
    assert_eq!(stage.path[0].text, "println");
    let E::Pipe { input, stage } = input.kind else {
        panic!()
    };
    assert_eq!(stage.path[0].text, "sorted");
    let E::Pipe { input, stage } = input.kind else {
        panic!()
    };
    assert_eq!(&src[input.span], "nums");
    assert_eq!(&src[stage.span.clone()], "filter(x => x > 0)");
    let E::Lambda {
        params,
        moved,
        body,
    } = &stage.args[0].value.kind
    else {
        panic!()
    };
    assert_eq!(params[0].name.text, "x");
    assert!(!moved && params[0].ty.is_none());
    assert!(matches!(
        body.kind,
        E::Binary {
            op: BinaryOp::Gt,
            ..
        }
    ));
}

#[test]
fn arrow_lambda_uses_the_same_body_precedence_as_lambda() {
    for src in [
        "x => x * 2 |> f",
        "lambda (x) => x * 2 |> f",
        "(x) => x * 2 |> f",
    ] {
        let E::Lambda { body, .. } = parse_expression(src).unwrap().kind else {
            panic!()
        };
        assert!(matches!(body.kind, E::Pipe { .. }));
    }
    let expr = parse_expression("move (x: Int, y) => x + y").unwrap();
    let E::Lambda { moved, params, .. } = expr.kind else {
        panic!()
    };
    assert!(moved && params[0].ty.is_some() && params[1].ty.is_none());
    assert!(matches!(
        parse_expression("(a,b)").unwrap().kind,
        E::Tuple(_)
    ));
    assert!(parse_expression("x + y => 2").is_err());
    assert!(parse_expression("x =>").is_err());
    assert!(parse_expression(&format!("{}1", "x => ".repeat(250))).is_err());
}

#[test]
fn equals_labels_are_limited_to_call_arguments() {
    for src in [r#"input(prompt = "> ")"#, r#"input(prompt: "> ")"#] {
        let E::Call { args, .. } = parse_expression(src).unwrap().kind else {
            panic!()
        };
        assert_eq!(args[0].name.as_ref().unwrap().text, "prompt");
    }
    let E::Call { args, .. } = parse_expression("compare(x == y)").unwrap().kind else {
        panic!()
    };
    assert!(args[0].name.is_none());
    assert!(parse_expression("a = b").is_err());
    assert!(parse_expression("input(prompt = )").is_err());
}

#[test]
fn cfg_prunes_prelude_dependencies_including_pipes_and_interpolation() {
    let src = "@cfg(feature = \"inactive\")\nxs |> sorted\nprint(f\"{gcd(4, 6)}\")";
    let mut module = parse(src).unwrap();
    assert_eq!(
        module
            .std_references
            .iter()
            .map(|(s, _)| &src[s.clone()])
            .collect::<Vec<_>>(),
        ["sorted", "gcd"]
    );
    module.apply_cfg(&CfgOptions::default());
    assert_eq!(module.std_modules.iter().collect::<Vec<_>>(), ["std.math"]);
    assert_eq!(main_fn(&module).body.statements.len(), 1);
}

#[test]
fn malformed_script_recovers_at_sibling_statements() {
    let result = parse_recovering("a =\nprintln(42)\nb = x =>\nprint(1)\n");
    assert_eq!(result.diagnostics.len(), 2);
    assert_eq!(main_fn(&result.module).body.statements.len(), 2);
}
