mod tests {
    use velo_ir::*;

    fn compile(source: &str) -> Result<Program, velo_ast::Diagnostic> {
        let ast = velo_parser::parse(source).unwrap();
        let analysis = velo_sema::analyze(&ast);
        assert!(
            analysis.diagnostics.is_empty(),
            "{:?}",
            analysis.diagnostics
        );
        lower_program(&analysis)
    }

    #[test]
    fn direct_spawn_and_worker_drain_use_native_symbols() {
        let p = compile(include_str!("../../../examples/stdlib_tests/async.vl")).unwrap();
        velo_opt::verify(&p).unwrap();
        let mut returned = false;
        for block in &p.functions["main"].blocks {
            if matches!(block.term, Term::Return(_)) {
                returned = true;
                assert!(
                    matches!(&block.insts.last().unwrap().op,Op::Runtime(name,_,_) if name=="velo_std_drain_tasks")
                );
            }
        }
        assert!(returned);
    }

    #[test]
    fn synchronized_captures_and_network_handles_are_safe() {
        for source in [
            include_str!("../../../examples/stdlib_tests/sync.vl"),
            include_str!("../../../examples/stdlib_tests/net.vl"),
        ] {
            velo_opt::verify(&compile(source).unwrap()).unwrap();
        }
    }

    #[test]
    fn rejects_mutable_and_shared_vector_captures_at_the_read() {
        for (start, expr, expected) in [
            ("var data = 7", "data", "mutable binding"),
            ("let data = [1]", "data.len()", "Cannot share Vec[Int]"),
        ] {
            let source = format!(
                "import std.async as jobs\nfn main():\n    {start}\n    jobs.spawn(lambda () => {expr})\n"
            );
            let d = compile(&source).unwrap_err();
            assert!(d.message.contains(expected), "{d:?}");
            assert_eq!(&source[d.span], "data");
        }
    }

    #[test]
    fn rejects_unsafe_payloads_even_inside_an_aggregate() {
        let source = "from std.sync import channel\nstruct Box:\n    data: Vec[Int]\nfn main():\n    let queue = channel[Box](1)\n";
        assert!(
            compile(source)
                .unwrap_err()
                .message
                .contains("Cannot share Box")
        );
        let source = "from std.sync import mutex\nfn main():\n    let lock = mutex(Some([1]))\n";
        assert!(
            compile(source)
                .unwrap_err()
                .message
                .contains("Cannot share Option")
        );
    }

    #[test]
    fn unknown_closures_and_indirect_spawn_are_rejected() {
        for body in [
            "let job = lambda () => 1\n    jobs.spawn(job)",
            "let run: fn(fn() -> Int) -> Task[Int] = jobs.spawn\n    run(lambda () => 1)",
        ] {
            let source = format!("import std.async as jobs\nfn main():\n    {body}\n");
            let d = compile(&source).unwrap_err();
            assert!(d.message.contains("Cannot verify spawn"), "{d:?}");
        }
    }
}
