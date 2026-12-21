//! Guard the ordinary worker stack, including expansion after parsing.
use velo_parser::{parse, parse_recovering};

fn sema_rejects(source: &str, expected: &str) {
    let module = parse(source).expect("regression must reach semantic analysis");
    let result = velo_sema::analyze(&module);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.message.contains(expected)
                && !d.help.is_empty()
                && source.get(d.span.clone()).is_some()),
        "expected {expected}, received {:?}",
        result.diagnostics
    );
}

#[test]
fn iterative_chains_are_cut_off_before_recursive_semantic_visitors() {
    for source in [
        include_str!("../../../fuzz/regressions/frontend/long-add.vl"),
        include_str!("../../../fuzz/regressions/frontend/long-member.vl"),
        include_str!("../../../fuzz/regressions/frontend/long-pipeline.vl"),
    ] {
        let source = format!("{source}\nfn after():\n    return\n");
        let parsed = parse_recovering(&source);
        assert!(parsed.diagnostics.iter().any(|d| {
            d.message.contains("Expression tree too deep") && source.get(d.span.clone()).is_some()
        }));
        assert_eq!(parsed.module.items.len(), 1);
    }
    let near = format!("let x = 1{}\n", " + 1".repeat(63));
    let module = parse(&near).unwrap();
    assert!(velo_sema::analyze(&module).diagnostics.is_empty());
}

#[test]
fn composed_macros_bound_both_call_paths_and_argument_substitution() {
    for source in [
        include_str!("../../../fuzz/regressions/sema/stacked-macros.vl"),
        include_str!("../../../fuzz/regressions/sema/macro-argument.vl"),
    ] {
        sema_rejects(source, "Expanded syntax tree too deep");
    }
}

#[test]
fn alias_depth_branching_and_generic_copies_are_bounded() {
    for source in [
        include_str!("../../../fuzz/regressions/sema/alias-depth.vl"),
        include_str!("../../../fuzz/regressions/sema/alias-fanout.vl"),
        include_str!("../../../fuzz/regressions/sema/generic-alias.vl"),
    ] {
        sema_rejects(source, "Type expansion limit exceeded");
    }
}

#[test]
fn recursive_and_exponentially_large_inline_layouts_stop() {
    sema_rejects(
        include_str!("../../../fuzz/regressions/sema/growing-class.vl"),
        "Unbounded type instantiation",
    );
    sema_rejects(
        include_str!("../../../fuzz/regressions/sema/inline-recursion.vl"),
        "Recursive value type",
    );
    for source in [
        include_str!("../../../fuzz/regressions/sema/inline-fanout.vl"),
        include_str!("../../../fuzz/regressions/sema/soa-fanout.vl"),
    ] {
        sema_rejects(source, "Inline layout expansion limit exceeded");
    }
}

#[test]
fn indentation_unicode_literals_and_incomplete_macros_preserve_offsets() {
    let deep = (0..200)
        .map(|i| format!("{}if true:\n", "    ".repeat(i)))
        .collect::<String>();
    for source in [
        deep,
        "let a = f\"{([(雪}\n".to_owned(),
        "macro bad(v) = f\"{v}".to_owned(),
        "let x = '\\u{D800}'\n".to_owned(),
        "macro x(v) = f!(".to_owned(),
    ] {
        let parsed = parse_recovering(&source);
        assert!(!parsed.diagnostics.is_empty());
        assert!(
            parsed
                .diagnostics
                .iter()
                .all(|d| { !d.message.is_empty() && source.get(d.span.clone()).is_some() })
        );
    }
}

#[test]
fn recursive_calls_and_non_terminating_constants_reach_the_right_limits() {
    sema_rejects(
        "fn f[T](x:T):\n    f([x])\nfn main():\n    f(0)\n",
        "Excessive generic instantiation",
    );
    sema_rejects(
        "comptime fn f(n: Int) -> Int:\n    return f(n)\nconst A: Int = f(0)\n",
        "Constant evaluation depth exceeded",
    );
    sema_rejects(
        "comptime fn f() -> Int:\n    loop:\n        continue\n    return 1\nconst A: Int = f()\n",
        "Compile-time evaluation budget exceeded",
    );
}
