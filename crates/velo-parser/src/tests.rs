use super::*;

#[test]
fn standard_attributes_and_offsets_are_preserved() {
    let s = "@extern(\"velo_std_example\")\npub fn sample(s: String) -> Int\n@test\nfn run():\n    print(\"中文\")\n";
    let p = parse_at(s, 357);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let ItemKind::Function(ext) = &p.module.items[0].kind else {
        panic!()
    };
    assert_eq!(ext.external.as_deref(), Some("velo_std_example"));
    assert_eq!(
        ext.signature.name.span.start,
        357 + s.find("sample").unwrap()
    );
    let ItemKind::Function(test) = &p.module.items[1].kind else {
        panic!()
    };
    assert!(test.test);
    assert!(parse("@test\nstruct A:\n    value: Int\n").is_err());
    assert!(parse("@extern(\"name\")\nfn x():\n    print(1)\n").is_err());
}

fn module(source: &str) -> Module {
    let result = parse_recovering(source);
    assert!(
        result.diagnostics.is_empty(),
        "{source}\n{:?}",
        result.diagnostics
    );
    result.module
}

fn function(source: &str) -> Function {
    let mut items = module(source).items;
    assert_eq!(items.len(), 1);
    let ItemKind::Function(f) = items.remove(0).kind else {
        panic!("expected function")
    };
    f
}

fn errors(source: &str) -> ParseResult {
    let result = parse_recovering(source);
    assert!(
        !result.diagnostics.is_empty(),
        "unexpected success: {source}"
    );
    for d in &result.diagnostics {
        assert!(source.get(d.span.clone()).is_some());
        assert!(!d.help.is_empty());
    }
    result
}

#[test]
fn specification_examples_are_syntactically_valid() {
    let spec = include_str!("../../../docs/SPEC.md").replace("\r\n", "\n");
    let mut count = 0;
    for example in spec.split("```velo\n").skip(1) {
        let source = example.split("```").next().unwrap();
        assert!(!module(source).items.is_empty());
        count += 1;
    }
    assert!(count >= 4);
}

#[test]
fn empty_and_comment_only_modules_are_valid() {
    for source in ["", "# nothing\n", "### documentation\n"] {
        let parsed = module(source);
        assert!(parsed.items.is_empty());
        assert_eq!(parsed.span, 0..source.len());
    }
}

#[test]
fn documentation_retains_original_offsets_without_affecting_blocks() {
    let src = "### 测试💡\r\nfn main():\r\n    ### 内文\r\n    print(\"x\") # 普通";
    let m = module(src);
    assert_eq!(m.docs.len(), 2);
    assert_eq!(m.docs[1].text, "内文");
    assert_eq!(&src[m.docs[0].span.clone()], "### 测试💡");
    assert_eq!(
        &src[m.items[0].span.clone()],
        "fn main():\r\n    ### 内文\r\n    print(\"x\")"
    );
}

#[test]
fn module_and_import_paths_preserve_visibility_and_aliases() {
    let m = module("pub mod util\nimport std.io as io\nfrom super.tools import x, y as z");
    assert!(m.items[0].public && matches!(m.items[0].kind, ItemKind::Module(_)));
    let ItemKind::Import {
        path,
        alias: Some(name),
    } = &m.items[1].kind
    else {
        panic!()
    };
    assert_eq!(path.len(), 2);
    assert_eq!(name.text, "io");
    let ItemKind::FromImport { path, names } = &m.items[2].kind else {
        panic!()
    };
    assert_eq!(path[0].text, "super");
    assert_eq!(names[1].alias.as_ref().unwrap().text, "z");
    assert!(names[0].alias.is_none());
}

#[test]
fn constants_statics_and_aliases_have_typed_nodes() {
    let m = module(
        "pub const N: Int = 0xF_F\nstatic PI: Float = 3.14\ntype Table[K,V] = Map[K,Vec[V]]",
    );
    assert!(matches!(
        m.items[0].kind,
        ItemKind::Global {
            storage: Storage::Const,
            ..
        }
    ));
    assert!(matches!(
        m.items[1].kind,
        ItemKind::Global {
            storage: Storage::Static,
            ..
        }
    ));
    let ItemKind::Alias { generics, ty, .. } = &m.items[2].kind else {
        panic!()
    };
    assert_eq!(generics.len(), 2);
    let TypeKind::Named { args, .. } = &ty.kind else {
        panic!()
    };
    assert!(matches!(&args[1].kind, TypeKind::Named {args,..} if args.len() == 1));
}

#[test]
fn generic_async_function_with_multiple_bounds() {
    let f = function(
        "pub async fn f[T, U](item: T, next: U) -> Result[T, Error] where T: Send + Display, U: Into[T]:\n    return await next(item)",
    );
    let sig = f.signature;
    assert!(sig.is_async);
    assert_eq!(sig.generics.len(), 2);
    assert_eq!(sig.bounds.len(), 2);
    assert_eq!(sig.bounds[0].traits.len(), 2);
    assert!(sig.result.is_some());
    assert!(matches!(
        f.body.statements[0].kind,
        StmtKind::Return(Some(_))
    ));
}

#[test]
fn function_type_preserves_argument_modes() {
    let f = function("fn map(ref var xs: Vec[Int], f: fn(ref Int, Int) -> Int):\n    return");
    assert_eq!(f.signature.params[0].mode, Borrow::RefMut);
    let ty = f.signature.params[1].ty.as_ref().unwrap();
    let TypeKind::Function { params, .. } = &ty.kind else {
        panic!()
    };
    assert_eq!(params[0].mode, Borrow::Ref);
    assert_eq!(params[1].mode, Borrow::Value);
}

#[test]
fn named_data_types_and_variant_payloads() {
    let m = module(
        "struct Box[T]:\n    pub value: T\nclass Node:\n    next: Option[Node]\nenum Choice[A,B]:\n    Empty\n    Both(A, B)",
    );
    let ItemKind::Struct { fields, .. } = &m.items[0].kind else {
        panic!()
    };
    assert!(fields[0].public);
    assert!(matches!(m.items[1].kind, ItemKind::Class { .. }));
    let ItemKind::Enum { variants, .. } = &m.items[2].kind else {
        panic!()
    };
    assert!(variants[0].payload.is_empty());
    assert_eq!(variants[1].payload.len(), 2);
}

#[test]
fn trait_requirements_and_implementations() {
    let m = module(
        "trait CopyOf[T]:\n    fn copy(ref self) -> Self\nimpl[T] CopyOf[T] for Box[T] where T: Display:\n    fn copy(ref self) -> Self:\n        return self\nimpl Box[Int]:\n    pub fn set(ref var self, value: Int):\n        self.value = value",
    );
    let ItemKind::Trait { requirements, .. } = &m.items[0].kind else {
        panic!()
    };
    assert!(requirements[0].params[0].ty.is_none());
    let ItemKind::Impl {
        trait_ty,
        methods,
        bounds,
        ..
    } = &m.items[1].kind
    else {
        panic!()
    };
    assert!(trait_ty.is_some());
    assert_eq!(methods.len(), 1);
    assert_eq!(bounds.len(), 1);
    let ItemKind::Impl {
        trait_ty, methods, ..
    } = &m.items[2].kind
    else {
        panic!()
    };
    assert!(trait_ty.is_none() && methods[0].public);
    assert_eq!(methods[0].function.signature.params[0].mode, Borrow::RefMut);
}

#[test]
fn contextual_keywords_can_name_bindings() {
    let f = function(
        "fn async(case: Bool):\n    let where = case\n    var catch = where\n    let as = catch",
    );
    assert_eq!(f.signature.name.text, "async");
    assert!(!f.signature.is_async);
    assert_eq!(f.body.statements.len(), 3);
}

#[test]
fn typed_and_inferred_bindings_and_indexed_assignment() {
    let f =
        function("fn f():\n    var a: Vec[Int] = [1,2]\n    let b = a[:1]\n    a[0] = b[0] + 3");
    let s = f.body.statements;
    assert!(matches!(
        s[0].kind,
        StmtKind::Binding {
            mutable: true,
            ty: Some(_),
            ..
        }
    ));
    assert!(matches!(
        s[1].kind,
        StmtKind::Binding {
            mutable: false,
            ty: None,
            ..
        }
    ));
    let StmtKind::Assign { target, .. } = &s[2].kind else {
        panic!()
    };
    assert!(matches!(target.kind, ExprKind::Index { .. }));
}

#[test]
fn nested_loops_and_conditional_branches() {
    let f = function(
        "fn f(xs: Vec[Int]):\n    for x in xs:\n        if x < 0:\n            continue\n        elif x == 0:\n            break\n        else:\n            yield x\n    while true:\n        loop:\n            break",
    );
    let StmtKind::For { body, .. } = &f.body.statements[0].kind else {
        panic!()
    };
    let StmtKind::If {
        branches,
        otherwise,
    } = &body.statements[0].kind
    else {
        panic!()
    };
    assert!(matches!(
        branches[0].1.statements[0].kind,
        StmtKind::Continue
    ));
    assert!(matches!(branches[1].1.statements[0].kind, StmtKind::Break));
    assert!(matches!(
        otherwise.as_ref().unwrap().statements[0].kind,
        StmtKind::Yield(_)
    ));
    let StmtKind::While { body, .. } = &f.body.statements[1].kind else {
        panic!()
    };
    assert!(matches!(body.statements[0].kind, StmtKind::Loop(_)));
}

#[test]
fn match_destructuring_guards_and_qualified_patterns() {
    let f = function(
        "fn f():\n    match x:\n        case Ok(Some(y)) if y > 0:\n            return y\n        case Color.Red:\n            return 1\n        case none:\n            return 0\n        case _:\n            return -1",
    );
    let StmtKind::Match { arms, .. } = &f.body.statements[0].kind else {
        panic!()
    };
    assert_eq!(arms.len(), 4);
    assert!(arms[0].guard.is_some());
    let PatternKind::Constructor { fields, .. } = &arms[0].pattern.kind else {
        panic!()
    };
    assert!(matches!(fields[0].kind, PatternKind::Constructor { .. }));
    assert!(
        matches!(&arms[1].pattern.kind,PatternKind::Constructor{fields,..} if fields.is_empty())
    );
    assert!(matches!(
        arms[2].pattern.kind,
        PatternKind::Literal(Literal::None)
    ));
    assert!(matches!(arms[3].pattern.kind, PatternKind::Wildcard));
}

#[test]
fn defer_and_unsafe_inside_try_with_two_handlers() {
    let f = function(
        "fn f():\n    try:\n        defer:\n            close()\n        unsafe:\n            read()?\n    catch Err(code):\n        raise code\n    catch _:\n        return",
    );
    let StmtKind::Try { body, handlers } = &f.body.statements[0].kind else {
        panic!()
    };
    assert!(matches!(body.statements[0].kind, StmtKind::Defer(_)));
    assert!(matches!(body.statements[1].kind, StmtKind::Unsafe(_)));
    assert_eq!(handlers.len(), 2);
    assert!(matches!(
        handlers[0].body.statements[0].kind,
        StmtKind::Raise(_)
    ));
}

#[test]
fn rejects_bad_headers_receivers_and_generics() {
    for src in [
        "fn f(self):\n    return",
        "fn f(x):\n    return",
        "fn f[]():\n    return",
        "fn f() -> :\n    return",
        "trait T:\n    fn f(x: Int, ref self)",
        "class Node:\n    x",
        "type A = Vec[]",
        "pub impl A:\n    fn f(self):\n        return",
        "from std.math sqrt",
        "const missing = 42",
        "fn broken():\n    # nothing",
    ] {
        errors(src);
    }
}

#[test]
fn illegal_assignments_are_rejected() {
    for line in ["a+b = 1", "f() = x", "a[:] = x", "a = b = c", "1 = x"] {
        errors(&format!("fn f():\n    {line}"));
    }
}

#[test]
fn recovers_multiple_statements_without_losing_valid_siblings() {
    let src = "fn f():\n    let a =\n    var b = 2\n    let = 3\n    return b\nfn g():\n    return";
    let result = errors(src);
    assert_eq!(result.diagnostics.len(), 2);
    assert_eq!(result.module.items.len(), 2);
    let ItemKind::Function(f) = &result.module.items[0].kind else {
        panic!()
    };
    assert_eq!(f.body.statements.len(), 2);
    assert!(matches!(f.body.statements[1].kind, StmtKind::Return(_)));
}

#[test]
fn recovers_after_an_invalid_block_header() {
    let result = errors("fn bad()\n    print(1)\n    print(2)\nfn ok():\n    return");
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.module.items.len(), 1);
}

#[test]
fn missing_indentation_keeps_next_item() {
    let result = errors("fn bad():\nfn ok():\n    return");
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.module.items.len(), 1);
}

#[test]
fn missing_catch_recovers_at_next_statement() {
    let result = errors("fn f():\n    try:\n        call()\n    return");
    let ItemKind::Function(f) = &result.module.items[0].kind else {
        panic!()
    };
    assert_eq!(result.diagnostics.len(), 1);
    assert!(matches!(f.body.statements[0].kind, StmtKind::Return(None)));
}

#[test]
fn catch_after_completed_try_can_be_an_ordinary_name() {
    let f = function(
        "fn f():\n    try:\n        read()?\n    catch err:\n        print(err)\n    catch(42)",
    );
    assert_eq!(f.body.statements.len(), 2);
    assert!(matches!(f.body.statements[1].kind, StmtKind::Expr(_)));
}

#[test]
fn unclosed_delimiter_recovers_without_a_duplicate_at_newline() {
    let src = "fn f():\n    let a = (1\n    let b =\n    return 3";
    let result = errors(src);
    assert_eq!(result.diagnostics.len(), 2, "{:?}", result.diagnostics);
    assert_eq!(&src[result.diagnostics[0].span.clone()], "(");
    let ItemKind::Function(f) = &result.module.items[0].kind else {
        panic!()
    };
    assert!(matches!(
        f.body.statements[0].kind,
        StmtKind::Return(Some(_))
    ));
}

#[test]
fn skips_too_deep_blocks_and_resumes_at_module_level() {
    let mut src = String::from("fn deep():\n");
    for level in 1..=80 {
        src.push_str(&"    ".repeat(level));
        src.push_str("loop:\n");
    }
    src.push_str(&"    ".repeat(81));
    src.push_str("return\nfn next():\n    return");
    let result = errors(&src);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.module.items.len(), 2);
}

#[test]
fn malformed_match_arm_does_not_consume_the_next_arm() {
    let result = errors(
        "fn f():\n    match x:\n        missing:\n            return 1\n        case _:\n            return 2",
    );
    let ItemKind::Function(f) = &result.module.items[0].kind else {
        panic!()
    };
    let StmtKind::Match { arms, .. } = &f.body.statements[0].kind else {
        panic!()
    };
    assert_eq!(arms.len(), 1);
    assert_eq!(result.diagnostics.len(), 1);
}

#[test]
fn multiple_lexical_and_syntax_errors_are_sorted_and_deduplicated() {
    let src = "fn f():\r\n    let a =\r\n    let b = 0xGG\r\n    let c =\r\n    return";
    let output = errors(src);
    let positions: Vec<_> = output.diagnostics.iter().map(|d| d.span.start).collect();
    assert_eq!(
        positions,
        [
            src.find("=\r").unwrap() + 1,
            src.find("0x").unwrap(),
            src.rfind("=\r").unwrap() + 1
        ]
    );
    assert_eq!(
        Language::English.select(&output.diagnostics[1].message),
        "Invalid numeric literal"
    );
}

#[test]
fn diagnostics_inside_an_interpolation_keep_utf8_positions() {
    let src = "fn f():\n    print(f\"温度 💡 {a + }\")";
    let result = errors(src);
    let d = &result.diagnostics[0];
    assert_eq!(&src[d.span.clone()], "}");
    let report = d.render_with("例.vl", src, Language::English, true);
    assert!(report.contains("例.vl:2:") && report.contains("Help:") && report.contains('~'));
}

#[test]
fn excessively_nested_types_and_patterns_produce_diagnostics() {
    let ty = format!("type T = {}Int{}", "Vec[".repeat(300), "]".repeat(300));
    errors(&ty);
    let pattern = format!(
        "fn f():\n    match x:\n        case {}x{}:\n            return",
        "Some(".repeat(300),
        ")".repeat(300)
    );
    errors(&pattern);
}
