use super::*;

fn parsed(src: &str) -> Expr {
    let e = parse_expression(src).unwrap_or_else(|errors| panic!("{src}: {errors:?}"));
    assert_eq!(e.span, 0..src.len());
    e
}

fn rejected(src: &str) {
    let errors = parse_expression(src).expect_err(src);
    assert!(!errors.is_empty());
    for error in errors {
        assert!(src.get(error.span).is_some(), "{src}");
        assert!(!error.help.is_empty());
    }
}

fn binary(expr: Expr, expected: BinaryOp) -> (Expr, Expr) {
    let ExprKind::Binary { op, left, right } = expr.kind else {
        panic!("expected a binary node, got {expr:?}");
    };
    assert_eq!(op, expected);
    (*left, *right)
}

#[test]
fn matmul_is_left_associative_at_multiplicative_precedence() {
    let (lhs, _) = binary(parsed("a * b @ c @ d + e"), BinaryOp::Add);
    fn unpack(expr: Expr, token: usize) -> Expr {
        let ExprKind::Call { callee, args, .. } = expr.kind else {
            panic!()
        };
        let ExprKind::Member { object, field } = callee.kind else {
            panic!()
        };
        assert_eq!(args.len(), 1);
        assert_eq!(field.text, "__matmul__");
        assert_eq!(field.span, token..token + 1);
        *object
    }
    binary(unpack(unpack(lhs, 10), 6), BinaryOp::Mul);
    rejected("a @");
}

#[test]
fn arithmetic_precedence_and_left_associativity() {
    use BinaryOp::*;
    let (lhs, rhs) = binary(parsed("a - b + c * d / e % f"), Add);
    binary(lhs, Sub);
    let (lhs, _) = binary(rhs, Rem);
    let (lhs, _) = binary(lhs, Div);
    binary(lhs, Mul);
}

#[test]
fn not_binds_less_tightly_than_comparison() {
    let (lhs, _) = binary(parsed("not n + 1 == m and yes or no"), BinaryOp::Or);
    let (lhs, _) = binary(lhs, BinaryOp::And);
    let ExprKind::Unary {
        op: UnaryOp::Not,
        operand,
    } = lhs.kind
    else {
        panic!()
    };
    let (lhs, _) = binary(*operand, BinaryOp::Eq);
    binary(lhs, BinaryOp::Add);
}

#[test]
fn membership_has_comparison_precedence_including_not_in() {
    let (lhs, rhs) = binary(parsed("0 <= n not in xs and key in keys"), BinaryOp::And);
    let ExprKind::Comparison {
        operators,
        operands,
    } = lhs.kind
    else {
        panic!()
    };
    assert_eq!(
        operators,
        [CompareOp::Binary(BinaryOp::Le), CompareOp::NotIn]
    );
    assert_eq!(operands[1].span, 5..6);
    assert!(
        matches!(rhs.kind, ExprKind::Comparison { operators, .. } if operators == [CompareOp::In])
    );
    for s in ["x not xs", "x in", "a < b <", "x in not y"] {
        rejected(s);
    }
}

#[test]
fn safe_chain_coalesces_right_associatively_before_pipe() {
    let ExprKind::Pipe { input, .. } = parsed("enemy?.target?.hp ?? last ?? 0 |> print").kind
    else {
        panic!()
    };
    let ExprKind::Coalesce { left, right } = input.kind else {
        panic!()
    };
    assert!(matches!(right.kind, ExprKind::Coalesce { .. }));
    let ExprKind::OptionalField { object, field } = left.kind else {
        panic!()
    };
    assert_eq!(field.text, "hp");
    assert!(matches!(object.kind, ExprKind::OptionalField { .. }));
    let ExprKind::Call { callee, .. } = parsed("doc?.as_string()").kind else {
        panic!()
    };
    assert!(
        matches!(callee.kind, ExprKind::Member {object,..} if matches!(object.kind, ExprKind::Propagate(_)))
    );
    for s in ["x?.", "x ??", "x ?? ?? y"] {
        rejected(s);
    }
}

#[test]
fn comparisons_chain_but_explicit_groups_are_preserved() {
    for op in ["is", "==", "!=", "<", "<=", ">", ">="] {
        let ExprKind::Comparison {
            operands,
            operators,
        } = parsed(&format!("a < b {op} c")).kind
        else {
            panic!()
        };
        assert_eq!(operands.len(), 3);
        assert_eq!(operators.len(), 2);
        parsed(&format!("a < b and b {op} c"));
    }
    let (lhs, _) = binary(parsed("(a < b) == false"), BinaryOp::Eq);
    assert!(matches!(lhs.kind, ExprKind::Group(_)));
}

#[test]
fn unary_recursion_stops_before_arithmetic() {
    let (left, _) = binary(parsed("-+n * m"), BinaryOp::Mul);
    let ExprKind::Unary {
        op: UnaryOp::Minus,
        operand,
    } = left.kind
    else {
        panic!()
    };
    assert!(matches!(
        operand.kind,
        ExprKind::Unary {
            op: UnaryOp::Plus,
            ..
        }
    ));
    rejected("n + not flag");
}

#[test]
fn waiting_on_task_precedes_propagation_when_grouped() {
    let ExprKind::Propagate(group) = parsed("(await spawn f())?").kind else {
        panic!()
    };
    let ExprKind::Group(inner) = group.kind else {
        panic!()
    };
    let ExprKind::Unary {
        op: UnaryOp::Await,
        operand,
    } = inner.kind
    else {
        panic!()
    };
    assert!(matches!(
        operand.kind,
        ExprKind::Unary {
            op: UnaryOp::Spawn,
            ..
        }
    ));
    let ExprKind::Unary { operand, .. } = parsed("await f()?").kind else {
        panic!()
    };
    assert!(matches!(operand.kind, ExprKind::Propagate(_)));
}

#[test]
fn move_is_limited_to_a_binding_or_lambda() {
    rejected("move x.field");
    rejected("move fn");
    parsed("(move x).field");
    assert!(matches!(
        parsed("move x").kind,
        ExprKind::Unary {
            op: UnaryOp::Move,
            ..
        }
    ));
}

#[test]
fn lambda_parameter_annotations_and_capture_mode() {
    let source = "move lambda (items: Vec[Int], n) => items[n] |> show";
    let ExprKind::Lambda {
        moved,
        params,
        body,
    } = parsed(source).kind
    else {
        panic!()
    };
    assert!(moved);
    assert_eq!(&source[params[0].span.clone()], "items: Vec[Int]");
    assert!(params[0].ty.is_some() && params[1].ty.is_none());
    assert!(matches!(body.kind, ExprKind::Pipe { .. }));
    assert!(matches!(
        parsed("lambda () => ()").kind,
        ExprKind::Lambda { moved: false, .. }
    ));
    rejected("lambda (x) -> x");
}

#[test]
fn qualified_generic_call_accepts_nested_and_function_types() {
    let source = "self.map[Map[K, Vec[V]], fn(ref Int) -> Bool](items)";
    let ExprKind::Call {
        callee,
        type_args,
        args,
    } = parsed(source).kind
    else {
        panic!()
    };
    assert!(matches!(callee.kind, ExprKind::Member { .. }));
    assert_eq!(args.len(), 1);
    assert_eq!(type_args.len(), 2);
    assert_eq!(&source[type_args[0].span.clone()], "Map[K, Vec[V]]");
    assert!(matches!(type_args[1].kind, TypeKind::Function { .. }));
}

#[test]
fn type_arguments_and_indirect_invocation_preserve_different_syntax() {
    let ExprKind::Call { type_args, .. } = parsed("f[t](x)").kind else {
        panic!()
    };
    assert_eq!(type_args.len(), 1);
    let ExprKind::Call {
        callee, type_args, ..
    } = parsed("(a[i])(x)").kind
    else {
        panic!()
    };
    assert!(type_args.is_empty());
    let ExprKind::Group(inner) = callee.kind else {
        panic!()
    };
    assert!(matches!(inner.kind, ExprKind::Index { .. }));
    let ExprKind::Call {
        callee, type_args, ..
    } = parsed("a[i + 1](x)").kind
    else {
        panic!()
    };
    assert!(type_args.is_empty());
    assert!(matches!(callee.kind, ExprKind::Index { .. }));
}

#[test]
fn nested_indices_and_const_calls_do_not_reparse_subtrees() {
    let index = format!("{}0{}", "a[0 + ".repeat(22), "]".repeat(22));
    assert!(matches!(parsed(&index).kind, ExprKind::Index { .. }));
    let call = format!("{}1{}", "f[".repeat(18), "]()".repeat(18));
    assert!(matches!(parsed(&call).kind, ExprKind::Call { .. }));
}

#[test]
fn slice_bounds_are_independent() {
    for (s, l, r) in [
        ("a[:]", false, false),
        ("a[:n]", false, true),
        ("a[n:]", true, false),
        ("a[l+1:r-1]", true, true),
    ] {
        let ExprKind::Slice { start, end, .. } = parsed(s).kind else {
            panic!()
        };
        assert_eq!((start.is_some(), end.is_some()), (l, r));
    }
    rejected("a[1:2:3]");
    rejected("a[]");
}

#[test]
fn call_arguments_preserve_borrow_modes_and_ranges() {
    let source = "super.tools.f(x, ref y, ref var z[0])";
    let ExprKind::Call { args, .. } = parsed(source).kind else {
        panic!()
    };
    assert_eq!(
        args.iter().map(|a| a.mode).collect::<Vec<_>>(),
        [Borrow::Value, Borrow::Ref, Borrow::RefMut]
    );
    assert_eq!(&source[args[2].span.clone()], "ref var z[0]");
    assert_eq!(&source[args[2].value.span.clone()], "z[0]");
    rejected("super()");
}

#[test]
fn pipeline_has_lowest_infix_precedence_and_local_propagation() {
    let src = "x or y |> normalize |> std.format.show[Int](ref z)?";
    let ExprKind::Pipe { input, stage } = parsed(src).kind else {
        panic!()
    };
    assert_eq!(&src[stage.span], "std.format.show[Int](ref z)?");
    assert_eq!(stage.path.len(), 3);
    assert_eq!(stage.type_args.len(), 1);
    assert_eq!(stage.args[0].mode, Borrow::Ref);
    assert!(stage.propagate);
    let ExprKind::Pipe { input, stage } = input.kind else {
        panic!()
    };
    assert!(stage.args.is_empty() && !stage.propagate);
    binary(*input, BinaryOp::Or);
}

#[test]
fn pipeline_stage_requires_a_path() {
    for source in ["x |> +1", "x |> (foo)", "x |> f + 1", "x |> f()??", "x |>"] {
        rejected(source);
    }
}

#[test]
fn vectors_preserve_numbers_and_characters() {
    let ExprKind::Vector(items) = parsed("[0xff, 1_000e-2, '雪', true, false, none, ()]").kind
    else {
        panic!()
    };
    let expected = [
        Literal::Integer("0xff".into()),
        Literal::Float("1_000e-2".into()),
        Literal::Char('雪'),
        Literal::Bool(true),
        Literal::Bool(false),
        Literal::None,
        Literal::Unit,
    ];
    assert_eq!(items.len(), expected.len());
    for (item, literal) in items.into_iter().zip(expected) {
        assert_eq!(item.kind, ExprKind::Literal(literal));
    }
    assert!(matches!(parsed("[]").kind, ExprKind::Vector(v) if v.is_empty()));
}

#[test]
fn normal_raw_and_multiline_strings_have_correct_values() {
    for (source, expected) in [
        (r#""a\nb""#, "a\nb"),
        (r#"r"a\nb""#, r"a\nb"),
        ("\"\"\"a\n  b\"\"\"", "a\n  b"),
    ] {
        assert_eq!(
            parsed(source).kind,
            ExprKind::Literal(Literal::String(expected.into()))
        );
    }
}

#[test]
fn interpolation_spans_are_original_utf8_bytes() {
    let source = r#"f"雪{{{a[1] + b}}}💡""#;
    let ExprKind::Interpolated(parts) = parsed(source).kind else {
        panic!()
    };
    let [
        StringPart::Text(prefix, ps),
        StringPart::Expr(inner),
        StringPart::Text(suffix, ss),
    ] = parts.as_slice()
    else {
        panic!()
    };
    assert_eq!(prefix, "雪{");
    assert_eq!(&source[ps.clone()], "雪{{");
    assert_eq!(&source[inner.span.clone()], "a[1] + b");
    assert!(matches!(
        inner.kind,
        ExprKind::Binary {
            op: BinaryOp::Add,
            ..
        }
    ));
    assert_eq!(suffix, "}💡");
    assert_eq!(&source[ss.clone()], "}}💡");
}

#[test]
fn formatted_strings_can_nest_without_resetting_positions() {
    let source = r#"f"{f"value = {x}"}""#;
    let ExprKind::Interpolated(parts) = parsed(source).kind else {
        panic!()
    };
    let StringPart::Expr(nested) = &parts[0] else {
        panic!()
    };
    let ExprKind::Interpolated(inner) = &nested.kind else {
        panic!()
    };
    let StringPart::Expr(x) = &inner[1] else {
        panic!()
    };
    assert_eq!(&source[x.span.clone()], "x");
    rejected(r#"f"{}""#);
    rejected(r#"f"{1 + }""#);
}

#[test]
fn lists_require_a_value_between_separators() {
    for src in [
        "f(x,,z)",
        "f(,)",
        "f(ref var)",
        "[1 2]",
        "[1,]",
        "lambda (x,) => x",
    ] {
        rejected(src);
    }
}

#[test]
fn nested_failed_generic_probes_do_not_replay_the_entire_tail() {
    let broken = include_str!("../../../../fuzz/regressions/frontend/ambiguous-brackets.vl");
    let mut parser = Parser::new(broken);
    assert!(parser.item(&mut vec![]).is_err());
    assert_eq!(parser.failed_type_args.len(), 24);
    // A failed type parse can also lead to valid slice-then-call syntax.
    let valid = format!("{}1{}", "f[".repeat(20), ":]()".repeat(20));
    parsed(&valid);
}

#[test]
fn long_operator_chains_return_diagnostics() {
    for tail in [".foo", " + x", " |> f"] {
        rejected(&format!("x{}", tail.repeat(1024)));
    }
}

#[test]
fn nested_calls_and_unary_chains_report_a_depth_error() {
    for (open, close) in [("f(", ")"), ("a[", "]"), ("not ", ""), ("(", ")")] {
        let input = format!("{}x{}", open.repeat(300), close.repeat(300));
        let errors = parse_expression(&input).unwrap_err();
        assert!(errors.iter().any(|d| d.message.contains("嵌套")));
    }
}

#[test]
fn mixed_nesting_and_postfix_chains_share_a_tree_height_limit() {
    // 独立限制每层的运算符数量仍会让嵌套的长链累积，导致析构溢栈。
    let suffix = format!("){}", ".x".repeat(255));
    rejected(&format!("{}x{}", "(".repeat(32), suffix.repeat(32)));
}

#[test]
fn flat_argument_lists_do_not_accumulate_height() {
    let input = format!("f({})", vec!["x + y"; 600].join(", "));
    let ExprKind::Call { args, .. } = parsed(&input).kind else {
        panic!()
    };
    assert_eq!(args.len(), 600);
}
