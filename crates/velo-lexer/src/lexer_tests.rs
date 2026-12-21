use super::{CONTEXTUAL_KEYWORDS, KEYWORDS, Token, TokenKind, TokenKind::*, lex};

fn tokens(source: &str) -> Vec<Token> {
    let result = lex(source);
    assert!(
        result.diagnostics.is_empty(),
        "{source:?}: {:?}",
        result.diagnostics
    );
    for token in &result.tokens {
        assert!(source.get(token.span.clone()).is_some(), "{token:?}");
    }
    result.tokens
}

fn kinds(source: &str) -> Vec<TokenKind> {
    tokens(source).into_iter().map(|t| t.kind).collect()
}

#[test]
fn region_is_contextual_and_borrow_labels_use_ordinary_delimiters() {
    let source =
        "@noarc\nfn f():\n    region arena:\n        let x: ref mut[arena] Node = ref mut region\n";
    assert!(super::is_contextual_keyword("region"));
    assert_eq!(
        kinds(source),
        [
            At,
            Ident,
            Newline,
            Keyword("fn"),
            Ident,
            LParen,
            RParen,
            Colon,
            Newline,
            Indent,
            Ident,
            Ident,
            Colon,
            Newline,
            Indent,
            Keyword("let"),
            Ident,
            Colon,
            Keyword("ref"),
            Ident,
            LBracket,
            Ident,
            RBracket,
            Ident,
            Eq,
            Keyword("ref"),
            Ident,
            Ident,
            Newline,
            Dedent,
            Dedent,
            Eof
        ]
    );
}

fn bad(source: &str) {
    let result = lex(source);
    assert!(!result.diagnostics.is_empty(), "{source:?}");
    for d in result.diagnostics {
        assert!(source.get(d.span.clone()).is_some());
        assert!(d.message.contains(" / ") && d.help.contains(" / "));
    }
    assert_eq!(result.tokens.last().unwrap().kind, Eof);
}

#[test]
fn scans_all_46_reserved_keywords_with_source_ranges() {
    let source = KEYWORDS.join(" ");
    let stream = tokens(&source);
    assert_eq!(stream.len(), 46 + 2);
    for (t, &word) in stream.iter().zip(KEYWORDS) {
        assert_eq!(t.kind, Keyword(word));
        assert_eq!(&source[t.span.clone()], word);
    }
}

#[test]
fn contextual_keywords_stay_identifiers() {
    let words = CONTEXTUAL_KEYWORDS.join(" ");
    assert_eq!(
        kinds(&words),
        [vec![Ident; CONTEXTUAL_KEYWORDS.len()], vec![Newline, Eof]].concat()
    );
}

#[test]
fn ranges_use_longest_match_around_numbers_and_fields() {
    assert_eq!(
        kinds("0..n.len() 1..=0xF 2.5..3.5"),
        [
            Integer, DotDot, Ident, Dot, Ident, LParen, RParen, Integer, DotDotEq, Integer, Float,
            DotDot, Float, Newline, Eof,
        ]
    );
}

#[test]
fn range_spans_follow_utf8_bytes() {
    let source = "\"值\" 1_234..=n .. k";
    let stream = tokens(source);
    assert_eq!(
        stream[2].span,
        source.find("..=").unwrap()..source.find("n ").unwrap()
    );
    assert_eq!(&source[stream[4].span.clone()], "..");
}

#[test]
fn multiline_comprehensions_hide_layout() {
    let stream = kinds("result = {\n  k: [x\n    for x in 1..=n]\n  for k in keys\n}");
    assert!(stream.contains(&DotDotEq));
    assert_eq!(stream.iter().filter(|&&k| k == Newline).count(), 1);
    assert!(!stream.iter().any(|t| matches!(t, Indent | Dedent)));
}

#[test]
fn identifier_boundaries_and_case() {
    assert_eq!(
        kinds("self Self SELF return_value let2 notary _"),
        [
            Keyword("self"),
            Keyword("Self"),
            Ident,
            Ident,
            Ident,
            Ident,
            Ident,
            Newline,
            Eof
        ]
    );
}

#[test]
fn nested_blocks_return_to_outer_level() {
    let source = "if a:\n    if b:\n        x\n    y\nz";
    assert_eq!(
        kinds(source),
        [
            Keyword("if"),
            Ident,
            Colon,
            Newline,
            Indent,
            Keyword("if"),
            Ident,
            Colon,
            Newline,
            Indent,
            Ident,
            Newline,
            Dedent,
            Ident,
            Newline,
            Dedent,
            Ident,
            Newline,
            Eof,
        ]
    );
}

#[test]
fn eof_closes_all_blocks_after_final_newline() {
    let source = "a\n    b\n        c";
    let stream = tokens(source);
    let tail = &stream[stream.len() - 4..];
    assert_eq!(
        tail.iter().map(|t| t.kind).collect::<Vec<_>>(),
        [Newline, Dedent, Dedent, Eof]
    );
    assert!(tail.iter().all(|t| t.span == (source.len()..source.len())));
}

#[test]
fn indent_spans_and_zero_width_dedent() {
    let stream = tokens("a\r\n    b\r\nc");
    assert_eq!(stream[1].span, 1..3);
    assert_eq!(stream[2].kind, Indent);
    assert_eq!(stream[2].span, 3..7);
    assert_eq!(stream[5].kind, Dedent);
    assert_eq!(stream[5].span, 10..10);
}

#[test]
fn empty_whitespace_and_ordinary_comments_do_not_open_lines() {
    for source in ["", "  ", "# a\n    # b", "\n   # \n  \r\n"] {
        assert_eq!(kinds(source), [Eof]);
    }
}

#[test]
fn comments_do_not_disturb_indent_stack() {
    let src = "a\n    b\n\n# ignored\n  # ignored\n    c  # end\n";
    assert_eq!(
        kinds(src),
        [
            Ident, Newline, Indent, Ident, Newline, Ident, Newline, Dedent, Eof
        ]
    );
}

#[test]
fn document_comments_are_verbatim_and_do_not_affect_layout() {
    let src = "### 文档\r\nfn x():\n  ### 注释\n    y";
    assert_eq!(
        kinds(src),
        [
            DocComment,
            Keyword("fn"),
            Ident,
            LParen,
            RParen,
            Colon,
            Newline,
            DocComment,
            Indent,
            Ident,
            Newline,
            Dedent,
            Eof
        ]
    );
    assert_eq!(&src[tokens(src)[0].span.clone()], "### 文档");
}

#[test]
fn indentation_tabs_are_rejected() {
    let r = lex("a\n\tb");
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.diagnostics[0].span, 2..3);
}

#[test]
fn indentation_must_increase_exactly_one_level() {
    for source in ["a\n  b", "a\n        b", "a\n    b\n         c"] {
        bad(source);
    }
}

#[test]
fn dedent_must_land_on_existing_level() {
    let source = "a\n    b\n        c\n      d";
    let r = lex(source);
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(&source[r.diagnostics[0].span.clone()], "      ");
}

#[test]
fn continuation_inside_all_three_groups_has_no_layout() {
    let source = "(\n  [\n\t{\n       1, # x\n  2\n}\n]\n)\n";
    assert_eq!(
        kinds(source),
        [
            LParen, LBracket, LBrace, Integer, Comma, Integer, RBrace, RBracket, RParen, Newline,
            Eof
        ]
    );
}

#[test]
fn delimiters_inside_strings_are_not_groups() {
    assert_eq!(
        kinds("\"({[\" # ]\na"),
        [String, Newline, Ident, Newline, Eof]
    );
}

#[test]
fn mismatches_recover_on_following_lines() {
    let r = lex("(]\n)\nnext");
    assert_eq!(r.diagnostics.len(), 2);
    assert_eq!(r.diagnostics[0].span, 1..2);
    assert_eq!(r.tokens[5].kind, Ident);
}

#[test]
fn unclosed_groups_point_to_openers_in_source_order() {
    let r = lex("([x");
    assert_eq!(r.diagnostics.len(), 2);
    assert_eq!(r.diagnostics[0].span, 0..1);
    assert_eq!(r.diagnostics[1].span, 1..2);
}

#[test]
fn unclosed_groups_do_not_swallow_following_statements() {
    let src = "fn f():\n    g(\n    h[\n    @\nx";
    let result = lex(src);
    let spans: Vec<_> = result
        .diagnostics
        .iter()
        .map(|d| &src[d.span.clone()])
        .collect();
    assert_eq!(spans, ["(", "[", "@"]);
    let stream: Vec<_> = result.tokens.iter().map(|t| t.kind).collect();
    assert_eq!(
        stream,
        [
            Keyword("fn"),
            Ident,
            LParen,
            RParen,
            Colon,
            Newline,
            Indent,
            Ident,
            LParen,
            Newline,
            Ident,
            LBracket,
            Newline,
            Invalid,
            Newline,
            Dedent,
            Ident,
            Newline,
            Eof
        ]
    );
}

#[test]
fn layout_recovery_respects_balanced_inner_groups() {
    let result = lex("a(\nb[\n  1,\n  2\n]\nc");
    assert_eq!(result.diagnostics.len(), 1);
    let stream: Vec<_> = result.tokens.iter().map(|t| t.kind).collect();
    assert_eq!(
        stream,
        [
            Ident, LParen, Newline, Ident, LBracket, Integer, Comma, Integer, RBracket, Newline,
            Ident, Newline, Eof
        ]
    );
}

#[test]
fn missing_interpolation_brace_recovers_inside_outer_call() {
    let result = lex("f(\n    f\"{x\n)\ng");
    assert_eq!(result.diagnostics.len(), 1);
    let stream: Vec<_> = result.tokens.iter().map(|t| t.kind).collect();
    assert_eq!(
        stream,
        [
            Ident,
            LParen,
            FStart,
            InterpStart,
            Ident,
            RParen,
            Newline,
            Ident,
            Newline,
            Eof
        ]
    );
}

#[test]
fn integers_support_separators_in_each_radix() {
    let src = "0 1_000_000 0xCa_Fe 0b01_10 0o7_5";
    assert_eq!(
        kinds(src),
        [Integer, Integer, Integer, Integer, Integer, Newline, Eof]
    );
    assert_eq!(&src[tokens(src)[1].span.clone()], "1_000_000");
}

#[test]
fn signed_exponents_are_part_of_the_float() {
    let src = "-2e-3 3E+10 3.1_4e1_0 0.0";
    assert_eq!(
        kinds(src),
        [Minus, Float, Float, Float, Float, Newline, Eof]
    );
    assert_eq!(&src[tokens(src)[1].span.clone()], "2e-3");
}

#[test]
fn member_access_is_not_a_fraction() {
    assert_eq!(
        kinds("1.name 1."),
        [Integer, Dot, Ident, Integer, Dot, Newline, Eof]
    );
}

#[test]
fn invalid_numeric_groups_are_not_split_into_valid_fragments() {
    for src in [
        "1__0", "2_", "0o89", "0x", "0x_1", "0x1G", "0b2", "1e+", "1E_2", "3.4_", "2a",
    ] {
        let r = lex(src);
        assert_eq!(r.diagnostics.len(), 1, "{src}");
        assert_eq!(r.diagnostics[0].span, 0..src.len(), "{src}");
        assert_eq!(r.tokens[0].kind, Invalid);
    }
}

#[test]
fn strings_decode_all_escapes() {
    let src = r#""\u{1F680}\t\\\"\n\r\0\'""#;
    let t = &tokens(src)[0];
    assert_eq!(t.kind, String);
    assert_eq!(t.value.as_deref(), Some("🚀\t\\\"\n\r\0'"));
    assert_eq!(t.span, 0..src.len());
}

#[test]
fn malformed_unicode_and_unknown_escapes_are_rejected() {
    for src in [
        r#""\u{}""#,
        r#""\u{110000}""#,
        r#""\u{d800}""#,
        r#""\u{0123456}""#,
        r#""\t\q""#,
    ] {
        bad(src);
    }
}

#[test]
fn char_literals_decode_exactly_one_scalar() {
    let t = tokens(r"'汉' '\u{1f680}' '\n'");
    assert_eq!(t[0].kind, Char);
    assert_eq!(t[0].value.as_deref(), Some("汉"));
    assert_eq!(t[1].value.as_deref(), Some("🚀"));
    assert_eq!(t[2].value.as_deref(), Some("\n"));
    bad("''");
    bad("'ab'");
}

#[test]
fn raw_string_preserves_backslashes_and_hashes() {
    let t = tokens(r##"r"C:\tmp\name\#""##);
    assert_eq!(t[0].kind, RawString);
    assert_eq!(t[0].value.as_deref(), Some(r"C:\tmp\name\#"));
}

#[test]
fn triple_quotes_swallow_newlines_and_keep_inner_indentation() {
    let src = "a\n    \"\"\"first\r\n# 第二行\n  last\\t\"\"\"\n    b";
    assert_eq!(
        kinds(src),
        [
            Ident,
            Newline,
            Indent,
            MultilineString,
            Newline,
            Ident,
            Newline,
            Dedent,
            Eof
        ]
    );
    assert_eq!(
        tokens(src)[3].value.as_deref(),
        Some("first\r\n# 第二行\n  last\t")
    );
}

#[test]
fn unclosed_literals_do_not_hang() {
    for src in ["\"a", "\"\"\"a\nb", "'x", "r\"x", "f\"a", "\"a\\"] {
        bad(src);
    }
}

#[test]
fn unterminated_single_line_string_allows_resuming_next_line() {
    let r = lex("\"broken\nlet x = 3");
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.tokens[2].kind, Keyword("let"));
}

#[test]
fn interpolation_expands_to_expression_tokens_and_text() {
    let src = r#"f"你好 {{V}} {name[2] + 3}!\n""#;
    assert_eq!(
        kinds(src),
        [
            FStart,
            FText,
            InterpStart,
            Ident,
            LBracket,
            Integer,
            RBracket,
            Plus,
            Integer,
            InterpEnd,
            FText,
            FEnd,
            Newline,
            Eof
        ]
    );
    let stream = tokens(src);
    assert_eq!(stream[1].value.as_deref(), Some("你好 {V} "));
    assert_eq!(&src[stream[1].span.clone()], "你好 {{V}} ");
    assert_eq!(&src[stream[3].span.clone()], "name");
    assert_eq!(stream[10].value.as_deref(), Some("!\n"));
}

#[test]
fn nested_interpolation_uses_its_own_delimiters() {
    let src = r#"f"{f"{call("}")}"}""#;
    assert_eq!(
        kinds(src),
        [
            FStart,
            InterpStart,
            FStart,
            InterpStart,
            Ident,
            LParen,
            String,
            RParen,
            InterpEnd,
            FEnd,
            InterpEnd,
            FEnd,
            Newline,
            Eof
        ]
    );
}

#[test]
fn interpolation_brace_escapes_and_empty_text() {
    assert_eq!(kinds(r#"f"""#), [FStart, FEnd, Newline, Eof]);
    assert_eq!(
        kinds(r#"f"{{{x}}}""#),
        [
            FStart,
            FText,
            InterpStart,
            Ident,
            InterpEnd,
            FText,
            FEnd,
            Newline,
            Eof
        ]
    );
}

#[test]
fn interpolation_rejects_empty_unmatched_or_multiline_fields() {
    for src in [
        "f\"{}\"",
        "f\"{  }\"",
        "f\"}\"",
        "f\"{x\"",
        "f\"{x\ny}\"",
        "f\"{x",
    ] {
        bad(src);
    }
}

#[test]
fn nested_formats_are_scanned_iteratively() {
    let src = format!("{}x{}", "f\"{".repeat(2_000), "}\"".repeat(2_000));
    assert_eq!(tokens(&src).len(), 8_003);
}

#[test]
fn punctuation_obeys_longest_match() {
    let src = ". , : -> => |> ? + - * / % = == != < <= > >=";
    assert_eq!(
        kinds(src),
        [
            Dot, Comma, Colon, Arrow, FatArrow, Pipe, Question, Plus, Minus, Star, Slash, Percent,
            Eq, EqEq, Ne, Lt, Le, Gt, Ge, Newline, Eof
        ]
    );
}

#[test]
fn matrix_product_token_allows_whitespace_and_grouping() {
    assert_eq!(
        kinds("x @ y@(a @ b)"),
        [
            Ident, At, Ident, At, LParen, Ident, At, Ident, RParen, Newline, Eof
        ]
    );
}

#[test]
fn invalid_characters_have_complete_utf8_spans_and_recover() {
    let result = lex("a😀b\n@!");
    assert_eq!(result.diagnostics.len(), 3);
    assert_eq!(result.diagnostics[0].span, 1..5);
    assert_eq!(result.tokens[2].span, 5..6);
    assert_eq!(result.tokens[2].kind, Ident);
}
