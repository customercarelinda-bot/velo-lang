//! v2 语法节点与错误恢复。检查真实形状和位置，类型合法性由语义层验证。
use super::*;
use ExprKind as E;
use StmtKind as S;

fn function(src: &str) -> Function {
    let mut module = parse(src).unwrap();
    let ItemKind::Function(f) = module.items.remove(0).kind else {
        panic!("expected function")
    };
    f
}

fn statement(src: &str) -> StmtKind {
    function(&format!("fn f():\n    {src}\n"))
        .body
        .statements
        .remove(0)
        .kind
}

fn expr(src: &str) -> ExprKind {
    parse_expression(src).unwrap().kind
}

#[test]
fn comptime_suites_preserve_the_next_statement_and_its_position() {
    let src = concat!(
        "comptime:\n    let x = 1\n",
        "const Y: Int = comptime:\n    return 2\n",
        "fn f():\n    let n = comptime:\n        return Y\n    print(n)\n"
    );
    let module = parse(src).unwrap();
    assert!(matches!(module.items[0].kind, ItemKind::Comptime(_)));
    let ItemKind::Global { value, .. } = &module.items[1].kind else {
        panic!("expected constant")
    };
    assert!(matches!(value.kind, E::Comptime(_)));
    let ItemKind::Function(f) = &module.items[2].kind else {
        panic!("expected function")
    };
    assert_eq!(f.body.statements.len(), 2);
    assert_eq!(f.body.statements[1].span.start, src.find("print").unwrap());
    assert!(matches!(expr("comptime:\n    return 7"), E::Comptime(_)));
}

#[test]
fn comptime_remains_a_contextual_name_and_requires_a_suite_after_colon() {
    assert!(matches!(statement("comptime = 3"), S::Assign { .. }));
    assert!(parse("comptime:\nfn f():\n    return\n").is_err());
    assert!(parse("const N:Int = comptime: return 2\n").is_err());
}

fn name(e: &Expr) -> &str {
    let E::Name(n) = &e.kind else {
        panic!("expected name")
    };
    &n.text
}

#[test]
fn bare_first_assignment_keeps_target_for_lookup() {
    let S::Assign { target, value } = statement("x = y + 1") else {
        panic!()
    };
    assert_eq!(name(&target), "x");
    assert!(matches!(
        value.kind,
        E::Binary {
            op: BinaryOp::Add,
            ..
        }
    ));
}

#[test]
fn parallel_swap_retains_rhs_order() {
    let S::Multi {
        mutable: None,
        targets,
        value,
    } = statement("u, v = v, u")
    else {
        panic!()
    };
    let E::Tuple(values) = value.kind else {
        panic!()
    };
    assert_eq!(targets.iter().map(name).collect::<Vec<_>>(), ["u", "v"]);
    assert_eq!(values.iter().map(name).collect::<Vec<_>>(), ["v", "u"]);
}

#[test]
fn destructuring_preserves_mutability_and_arity() {
    for (prefix, expected) in [("var ", Some(true)), ("let ", Some(false)), ("", None)] {
        let S::Multi {
            mutable,
            targets,
            value,
        } = statement(&format!("{prefix}a, b, c = 1, 2, 3"))
        else {
            panic!()
        };
        assert_eq!(mutable, expected);
        assert_eq!(targets.len(), 3);
        assert!(matches!(value.kind, E::Tuple(xs) if xs.len() == 3));
    }
}

#[test]
fn unpacked_call_is_a_single_expression() {
    let S::Multi { targets, value, .. } = statement("q, r = divmod(a, b)") else {
        panic!()
    };
    assert_eq!(targets.len(), 2);
    assert!(
        matches!(value.kind, E::Call { callee, args, .. } if name(&callee) == "divmod" && args.len() == 2)
    );
}

#[test]
fn discarded_targets_are_not_tuple_literals() {
    for src in [
        "let (_, x) = pair",
        "(_, x) = pair",
        "_, x = pair",
        "(x, _) = pair",
    ] {
        let S::Multi { targets, .. } = statement(src) else {
            panic!()
        };
        assert_eq!(targets.iter().filter(|t| name(t) == "_").count(), 1);
    }
    assert!(parse_expression("(_, x)").is_err());
}

#[test]
fn indexed_and_member_targets_are_preserved() {
    let S::Multi { targets, .. } = statement("(a[i], obj.x) = obj.x, a[i]") else {
        panic!()
    };
    assert!(matches!(targets[0].kind, E::Index { .. }));
    assert!(matches!(targets[1].kind, E::Member { .. }));
}

#[test]
fn bad_swap_target_identifies_only_the_call() {
    let src = "fn main():\n    x, read() = 1, 2\n";
    let error = parse(src).unwrap_err();
    assert_eq!(&src[error.span], "read()");
    assert!(error.help.contains("Assign"));
}

#[test]
fn multi_return_annotations_accept_both_spellings() {
    for result in ["Int, Int", "(Int, Int)"] {
        let src = format!("fn divmod(a: Int, b: Int) -> {result}:\n    return a / b, a % b\n");
        let f = function(&src);
        let ty = f.signature.result.unwrap();
        assert_eq!(&src[ty.span], result);
        let TypeKind::Named { path, args } = ty.kind else {
            panic!()
        };
        assert_eq!(path[0].text, "$Tuple2");
        assert_eq!(args.len(), 2);
        assert!(
            matches!(&f.body.statements[0].kind, S::Return(Some(Expr { kind: E::Tuple(xs), .. })) if xs.len() == 2)
        );
    }
}

#[test]
fn tuple_types_can_nest_inside_generics() {
    let S::Binding { ty: Some(ty), .. } = statement("let points: Vec[(Int, Int, Int)] = []") else {
        panic!()
    };
    let TypeKind::Named { args, .. } = ty.kind else {
        panic!()
    };
    assert!(
        matches!(&args[0].kind, TypeKind::Named { path, args } if path[0].text == "$Tuple3" && args.len() == 3)
    );
}

#[test]
fn tuple_group_and_unit_are_distinct() {
    assert!(matches!(expr("()"), E::Literal(Literal::Unit)));
    assert!(matches!(expr("(x)"), E::Group(_)));
    assert!(matches!(expr("(x, y)"), E::Tuple(xs) if xs.len() == 2));
    assert!(matches!(expr("x, y"), E::Tuple(xs) if xs.len() == 2));
}

#[test]
fn mut_does_not_change_legacy_borrow_modes() {
    let f = function("fn f(mut a: Vec[Int], ref var b: P, ref c: P, d: P):\n    return\n");
    let modes = f
        .signature
        .params
        .iter()
        .map(|p| (p.mode, p.implicit_mut))
        .collect::<Vec<_>>();
    assert_eq!(
        modes,
        [
            (Borrow::RefMut, true),
            (Borrow::RefMut, false),
            (Borrow::Ref, false),
            (Borrow::Value, false)
        ]
    );
}

#[test]
fn mut_stays_a_legal_name() {
    let f = function("fn mut(mut: Int) -> Int:\n    return mut\n");
    assert_eq!(f.signature.params[0].name.text, "mut");
    assert!(!f.signature.params[0].implicit_mut);
    let E::Call { args, .. } = expr("mut(mut: mut)") else {
        panic!()
    };
    assert_eq!(args[0].name.as_ref().unwrap().text, "mut");
    assert_eq!(name(&args[0].value), "mut");
}

#[test]
fn self_inference_is_distinct_from_explicit_mutability() {
    let module = parse("impl Point:\n    fn get(self):\n        return self.x\n    fn set(var self):\n        self.x = 1\n    fn reset(mut self):\n        self.x = 0\n").unwrap();
    let ItemKind::Impl { methods, .. } = &module.items[0].kind else {
        panic!()
    };
    let receiver = |i: usize| &methods[i].function.signature.params[0];
    assert_eq!(receiver(0).mode, Borrow::Value);
    assert_eq!(receiver(1).mode, Borrow::RefMut);
    assert!(!receiver(1).implicit_mut);
    assert!(receiver(2).implicit_mut);
}

#[test]
fn named_argument_can_have_explicit_borrow() {
    let E::Call { args, .. } = expr("path_op(u, v, is_query: true, result: mut dst)") else {
        panic!()
    };
    assert!(args[0].name.is_none());
    assert_eq!(args[2].name.as_ref().unwrap().text, "is_query");
    assert!(matches!(
        args[2].value.kind,
        E::Literal(Literal::Bool(true))
    ));
    assert_eq!(args[3].mode, Borrow::RefMut);
}

#[test]
fn default_expressions_keep_source_spans() {
    let src = "fn f(a: Int, n: Int = -1, flag: Bool = true):\n    return\n";
    let f = function(src);
    let params = f.signature.params;
    assert!(params[0].default.is_none());
    assert_eq!(&src[params[1].span.clone()], "n: Int = -1");
    assert_eq!(&src[params[1].default.as_ref().unwrap().span.clone()], "-1");
    assert_eq!(
        &src[params[2].default.as_ref().unwrap().span.clone()],
        "true"
    );
}

#[test]
fn named_argument_spans_shift_with_file_base() {
    let src = "fn f():\n    call(\"中文\", n: sub(1, 2))\n";
    let base = 123;
    let parsed = parse_at(src, base);
    assert!(parsed.diagnostics.is_empty());
    let ItemKind::Function(f) = &parsed.module.items[0].kind else {
        panic!()
    };
    let S::Expr(Expr {
        kind: E::Call { args, .. },
        ..
    }) = &f.body.statements[0].kind
    else {
        panic!()
    };
    let pos = base + src.find("n: ").unwrap();
    assert_eq!(args[1].span, pos..pos + "n: sub(1, 2)".len());
    assert_eq!(args[1].name.as_ref().unwrap().span, pos..pos + 1);
}

#[test]
fn slice_mapping_and_argument_colons_do_not_conflict() {
    let E::Call { args, .. } = expr("collect(data: {x: a[1:n]}, extra: (a, b))") else {
        panic!()
    };
    let E::Dictionary(pairs) = &args[0].value.kind else {
        panic!()
    };
    assert!(matches!(pairs[0].1.kind, E::Slice { .. }));
    assert!(matches!(args[1].value.kind, E::Tuple(_)));
}

#[test]
fn singleton_repeat_keeps_binary_multiplication() {
    let E::Binary {
        op: BinaryOp::Mul,
        left,
        right,
    } = expr("[0] * n")
    else {
        panic!()
    };
    assert!(matches!(left.kind, E::Vector(v) if v.len() == 1));
    assert_eq!(name(&right), "n");
}

#[test]
fn range_precedence_is_below_arithmetic() {
    let E::Range {
        start,
        end,
        inclusive,
    } = expr("i + 1..=2 * n")
    else {
        panic!()
    };
    assert!(inclusive);
    assert!(matches!(
        start.kind,
        E::Binary {
            op: BinaryOp::Add,
            ..
        }
    ));
    assert!(matches!(
        end.kind,
        E::Binary {
            op: BinaryOp::Mul,
            ..
        }
    ));
}

#[test]
fn chained_ranges_diagnose_the_second_operator() {
    let error = parse_expression("0..1..=n").unwrap_err();
    assert_eq!(error[0].span, 4..7);
    assert!(error[0].message.contains("Chained ranges"));
}

#[test]
fn filtered_comprehension_keeps_source_and_predicate() {
    let E::Comprehension {
        key: None,
        pattern,
        iterable,
        filter: Some(filter),
        value,
    } = expr("[f(x) for x in 0..n if cond(x)]")
    else {
        panic!()
    };
    assert!(matches!(pattern.kind, PatternKind::Binding(n) if n.text == "x"));
    assert!(matches!(
        iterable.kind,
        E::Range {
            inclusive: false,
            ..
        }
    ));
    assert!(matches!(filter.kind, E::Call { .. }));
    assert!(matches!(value.kind, E::Call { .. }));
}

#[test]
fn nested_empty_initializer_has_wildcard_and_inclusive_end() {
    let E::Comprehension {
        pattern,
        iterable,
        value,
        filter: None,
        ..
    } = expr("[[] for _ in 0..=n]")
    else {
        panic!()
    };
    assert!(matches!(pattern.kind, PatternKind::Wildcard));
    assert!(matches!(
        iterable.kind,
        E::Range {
            inclusive: true,
            ..
        }
    ));
    assert!(matches!(value.kind, E::Vector(v) if v.is_empty()));
}

#[test]
fn nested_comprehensions_preserve_each_pattern() {
    let E::Comprehension { pattern, value, .. } = expr("[[i + j for j in 0..i] for i in 0..n]")
    else {
        panic!()
    };
    assert!(matches!(pattern.kind, PatternKind::Binding(n) if n.text == "i"));
    assert!(
        matches!(value.kind, E::Comprehension { pattern: Pattern { kind: PatternKind::Binding(n), .. }, .. } if n.text == "j")
    );
}

#[test]
fn map_comprehensions_destructure_pairs() {
    for pat in ["(k, v)", "k, v"] {
        let E::Comprehension {
            key: Some(key),
            value,
            pattern,
            ..
        } = expr(&format!("{{k: v for {pat} in items}}"))
        else {
            panic!()
        };
        assert_eq!(name(&key), "k");
        assert_eq!(name(&value), "v");
        assert!(
            matches!(pattern.kind, PatternKind::Constructor { path, fields } if path[0].text == "$Tuple2" && fields.len() == 2)
        );
    }
}

#[test]
fn empty_and_nonempty_dictionary_literals_preserve_order() {
    assert!(matches!(expr("{}"), E::Dictionary(v) if v.is_empty()));
    let E::Dictionary(entries) = expr("{a: b, c: d}") else {
        panic!()
    };
    assert_eq!([name(&entries[0].0), name(&entries[1].0)], ["a", "c"]);
}

#[test]
fn loop_patterns_share_tuple_syntax() {
    let S::For { pattern, .. } = statement("for k, v in items:\n        print(k, v)") else {
        panic!()
    };
    assert!(matches!(pattern.kind, PatternKind::Constructor { fields, .. } if fields.len() == 2));
}

#[test]
fn nested_function_spans_end_at_dedent() {
    let src =
        "fn outer(x: Int):\n    fn inner(y: Int = 2):\n        return x + y\n    return inner()\n";
    let f = function(src);
    let S::LocalFunction(inner) = &f.body.statements[0].kind else {
        panic!()
    };
    assert_eq!(inner.signature.name.text, "inner");
    assert!(inner.span.end <= src.find("    return inner()").unwrap());
    assert!(matches!(f.body.statements[1].kind, S::Return(_)));
}

#[test]
fn malformed_defaults_and_label_syntax_report_the_missing_expression() {
    for (src, token) in [
        ("fn f(n: Int = ):\n    return\n", ")"),
        ("fn f():\n    f(key: , 2)\n", ","),
        ("fn f():\n    let data = {k: }\n", "}"),
    ] {
        let error = parse(src).unwrap_err();
        assert_eq!(&src[error.span], token);
        assert!(error.message.contains("Expected expression"));
        assert!(error.help.contains(" / "));
    }
}

#[test]
fn named_calls_in_pipelines_keep_labels_distinct_from_tuple_arguments() {
    let E::Pipe { stage, .. } = expr("xs |> collect(pair: (a, b), enabled: true)") else {
        panic!()
    };
    assert_eq!(stage.args.len(), 2);
    assert_eq!(stage.args[0].name.as_ref().unwrap().text, "pair");
    assert!(matches!(stage.args[0].value.kind, E::Tuple(_)));
    assert_eq!(stage.args[1].name.as_ref().unwrap().text, "enabled");
}

#[test]
fn nested_comprehensions_have_the_same_depth_limit_as_calls() {
    let src = format!("{}0{}", "[".repeat(100), " for x in xs]".repeat(100));
    let errors = parse_expression(&src).unwrap_err();
    assert!(errors[0].message.contains("Nesting limit"));
}

#[test]
fn malformed_new_syntax_recovers_to_the_next_statement() {
    let p = parse_recovering(
        "fn f():\n    a, = 1, 2\n    x = [j for j items]\n    call(key: )\n    return 3\n",
    );
    assert_eq!(p.diagnostics.len(), 3);
    let ItemKind::Function(f) = &p.module.items[0].kind else {
        panic!()
    };
    assert!(matches!(
        f.body.statements.last().unwrap().kind,
        S::Return(_)
    ));
}
