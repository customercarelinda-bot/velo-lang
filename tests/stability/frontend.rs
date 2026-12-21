use std::{fs, process::Command, time::Duration};
use velo_lexer::{TokenKind, lex};
use velo_parser::parse;

#[test]
fn utf8_offsets_and_recovery_survive_truncations() {
    let mut rng = fastrand::Rng::with_seed(43);
    let samples = ["世界", "e\u{301}", "مرحبا", "नमस्ते", "🙂", "καλή"];
    for _ in 0..96 {
        let text = (0..rng.usize(1..32))
            .map(|_| samples[rng.usize(..samples.len())])
            .collect::<String>();
        parse(&format!("print(\"{text}\")\n")).unwrap();
        for src in [
            format!("print(\"{text}"),
            format!("macro wrap(x) = f!(\"{text}\""),
            format!("print(f\"{text}{{1 + (2"),
        ] {
            let errors = lex(&src).into_result().unwrap_err();
            assert!(errors.iter().all(|d| !d.message.is_empty()
                && !d.help.is_empty()
                && src.get(d.span.clone()).is_some()));
            let e = parse(&src).unwrap_err();
            assert!(!e.message.is_empty() && src.get(e.span).is_some());
        }
    }
}

#[test]
fn legal_empty_and_long_names_and_excessive_nesting() {
    assert!(parse("").unwrap().items.is_empty());
    assert_eq!(lex("").into_result().unwrap()[0].kind, TokenKind::Eof);
    let name = "x".repeat(128 * 1024);
    let src = format!("let {name} = 1\n");
    let tokens = lex(&src).into_result().unwrap();
    assert_eq!(&src[tokens[1].span.clone()], name);
    parse(&src).unwrap();
    assert!(parse(&format!("let {name} =")).is_err());
    for n in [64, 128, 256] {
        let mut src = (0..n)
            .map(|i| format!("{}if true:\n", "    ".repeat(i)))
            .collect::<String>();
        src.push_str(&format!("{}print(1)\n", "    ".repeat(n)));
        assert!(parse(&src).unwrap_err().message.contains("Nesting limit"));
    }
    for parser in [velo_parser::parse_at, velo_parser::parse_header_at] {
        let r = parser("### 注释\nstd.game.open()\n", usize::MAX - 1);
        assert!(r.diagnostics[0].message.contains("offset overflow"));
    }
}

#[test]
fn recursive_types_borrow_conflicts_and_comptime_budget() {
    let mut rng = fastrand::Rng::with_seed(0x4302);
    for _ in 0..8 {
        let n = rng.u16(..);
        for (src, expected) in [
            (
                format!("fn grow[T](x: T):\n    grow([x])\nfn main():\n    grow({n})\n"),
                "Excessive generic instantiation",
            ),
            (
                format!(
                    "@noarc fn main():\n    var x = {n}\n    let a = ref x\n    let b = ref mut x\n    print(a + b)\n"
                ),
                "Conflicting active borrows",
            ),
            (
                format!(
                    "comptime fn spin() -> Int:\n    var n = {n}\n    while n >= 0:\n        n = n + 1\n    return n\nconst A: Int = spin()\n"
                ),
                "evaluation budget exceeded",
            ),
        ] {
            let error = velo_sema::check(parse(&src).unwrap()).unwrap_err();
            assert!(
                error.message.contains(expected)
                    && !error.help.is_empty()
                    && src.get(error.span.clone()).is_some(),
                "{error:?}"
            );
        }
    }
    let src = "@noarc fn main():\n    var x = 42\n    let view = ref x\n    print(view)\n    let w = ref mut x\n    w = 1\n";
    let a = velo_sema::analyze(&parse(src).unwrap());
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    let ir = velo_ir::lower_program(&a).unwrap();
    let main = &ir.functions["main"];
    assert!(main.hints.noarc);
    for name in ["velo_arc_retain", "velo_arc_release"] {
        assert_eq!(main.to_string().matches(name).count(), 0);
    }
    assert!(
        main.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .all(|i| !matches!(i.op, velo_ir::Op::Retain(_) | velo_ir::Op::Release(_)))
    );
}

#[test]
fn cold_and_cached_header_cycles_are_bounded() -> velo_fuzz::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut rng = fastrand::Rng::with_seed(0x43_564c);
    for n in [1, 2, 8, 16] {
        let last = rng.usize(..n);
        fs::write(dir.path().join("main.vl"), "include \"h0.vlh\"\n")?;
        for i in 0..n {
            let next = if i + 1 == n { last } else { i + 1 };
            fs::write(
                dir.path().join(format!("h{i}.vlh")),
                format!("include \"h{next}.vlh\"\n"),
            )?;
        }
        for _ in 0..2 {
            let out = velo_fuzz::run(
                Command::new(env!("CARGO_BIN_EXE_velo")).args(["--lang", "en", "check", "main.vl"]),
                dir.path(),
                Duration::from_secs(15),
            )?;
            assert_eq!(out.code, Some(1), "{out:?}");
            assert!(
                out.stderr.contains("Include cycle")
                    && out.stderr.contains(&format!("h{last}.vlh"))
                    && out.stderr.contains(" -> "),
                "{out:?}"
            );
        }
    }
    Ok(())
}
