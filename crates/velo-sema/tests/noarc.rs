//! Every negative test must reach static analysis and carry an in-source span
//! and a bilingual repair hint. Parse failures never count as a rejection.
use velo_sema::{Analysis, FunctionCache, analyze, analyze_incremental};
fn check(src: &str) -> Analysis {
    let m = velo_parser::parse(src).unwrap_or_else(|e| panic!("parse: {e:?}\n{src}"));
    analyze(&m)
}
fn ok(src: &str) -> Analysis {
    let a = check(src);
    assert!(a.diagnostics.is_empty(), "{:?}\n{src}", a.diagnostics);
    a
}
fn reject(src: &str, expected: &str) {
    let a = check(src);
    let d = a
        .diagnostics
        .iter()
        .find(|d| d.message.contains(expected))
        .unwrap_or_else(|| panic!("expected {expected}: {:?}\n{src}", a.diagnostics));
    assert!(
        src.get(d.span.clone()).is_some_and(|s| !s.is_empty()),
        "{d:?}"
    );
    assert!(d.message.contains(" / ") && d.help.contains(" / "), "{d:?}");
}
fn main_fn(body: &str) -> String {
    format!(
        "@noarc fn main():\n{}\n",
        body.lines()
            .map(|l| format!("    {l}"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}
#[test]
fn ordinary_aliasing_is_preserved() {
    ok(
        "fn main():\n    let xs = [3]\n    let alias = xs\n    alias.push(1)\n    print(xs.len())\n",
    );
    reject(
        &main_fn("let xs = [3]\nlet alias = xs\nprint(alias)"),
        "Affine value",
    );
}
#[test]
fn use_after_move_including_join_and_loop() {
    for body in [
        "let a = [1]\nlet b = move a\nprint(a[0])",
        "let a = [1]\nif true:\n    let b = move a\nprint(a[0])",
        "let a = [1]\nlet b = move a\nlet c = move a",
    ] {
        reject(&main_fn(body), "moved value");
    }
    reject(
        &main_fn("let a = [1]\nloop:\n    let next = move a"),
        "repeatedly move",
    );
    ok(&main_fn(
        "var a = [1]\nlet b = move a\na = [2]\nprint(a[0])",
    ));
}
#[test]
fn cannot_explicitly_drop_twice() {
    reject(
        "@noarc module\nclass File:\n    id: Int\nimpl File:\n    fn __drop__(mut self):\n        print(self.id)\nfn main():\n    var f = File(2)\n    f.__drop__()\n    f.__drop__()\n",
        "Cannot call __drop__ directly",
    );
}
#[test]
fn shared_then_exclusive_only_after_last_use() {
    ok(&main_fn(
        "var x = 7\nlet a = ref x\nlet b = ref x\nprint(a + b)\nlet c = ref mut x\nc = c + 1\nprint(x)",
    ));
    reject(
        &main_fn("var x = 7\nlet a = ref x\nlet b = ref mut x\nprint(a + b)"),
        "Conflicting active borrows",
    );
}
#[test]
fn exclusive_blocks_reads_writes_and_moves() {
    for extra in [
        "print(x[0])",
        "x[0] = 7",
        "let r = ref x",
        "let z = ref mut x",
        "let y = move x",
    ] {
        reject(
            &main_fn(&format!(
                "var x = [7]\nlet w = ref mut x\n{extra}\nprint(w[0])"
            )),
            "Conflicting active borrows",
        );
    }
    reject(
        &main_fn("var x = 7\nlet a = ref x\nx = 4\nprint(a)"),
        "Conflicting active borrows",
    );
}
#[test]
fn defer_keeps_a_loan_live_through_scope_exit() {
    reject(
        &main_fn("var n = 0\nlet view = ref n\ndefer:\n    print(view)\nn = 1"),
        "Conflicting active borrows",
    );
}
#[test]
fn aliasing_in_a_call_and_implicit_argument_modes() {
    reject(
        "@noarc module\nfn both(mut x: Vec[Int], y: Vec[Int]):\n    print(y[0])\nfn main():\n    var x = [2]\n    both(x, x)\n",
        "Conflicting argument borrows",
    );
    ok(
        "@noarc module\nfn both(x: Vec[Int], y: Vec[Int]):\n    print(x[0] + y[0])\nfn main():\n    let x = [2]\n    both(x, x)\n",
    );
}
#[test]
fn borrowed_return_must_originate_at_the_named_parameter() {
    ok(
        "@noarc fn head(x: ref[a] Vec[Int]) -> ref[a] Vec[Int]:\n    return ref x\nfn main():\n    let v = [42]\n    let r = head(ref v)\n    print(r[0])\n",
    );
    reject(
        "@noarc fn bad() -> ref Int:\n    var x = 4\n    return ref x\n",
        "Dangling reference",
    );
    reject(
        "@noarc fn bad(x: ref[a] Vec[Int], y: ref[b] Vec[Int]) -> ref[a] Vec[Int]:\n    return ref y\n",
        "Dangling reference",
    );
    reject(
        "@noarc fn bad(x: ref Vec[Int], y: ref Vec[Int]) -> ref Vec[Int]:\n    return ref x\n",
        "ambiguous borrowed result",
    );
}
#[test]
fn region_cannot_return_or_escape_via_a_slot_or_capture() {
    for prefix in ["@noarc ", ""] {
        reject(
            &format!(
                "{prefix}fn bad() -> Vec[Int]:\n    region pool:\n        return pool.alloc([1])\n"
            ),
            "region escape",
        );
    }
    reject(
        &main_fn("var out = [0]\nregion pool:\n    let a = pool.alloc([1])\n    out = a"),
        "escapes into storage",
    );
    reject(
        &main_fn("region pool:\n    let a = pool.alloc([1])\n    let f = lambda () => a[0]"),
        "Closure captures",
    );
}
#[test]
fn nested_region_provenance_and_reset() {
    ok(&main_fn(
        "region outer:\n    let a = outer.alloc([1])\n    region inner:\n        let b = inner.alloc([2])\n        print(a[0] + b[0])\n    print(a[0])",
    ));
    reject(
        &main_fn("region a:\n    region b:\n        let x = a.alloc([1])"),
        "innermost region",
    );
    reject(
        &main_fn(
            "region a:\n    let xs = a.alloc(Vec[Vec[Int]].new())\n    region b:\n        xs.push(b.alloc([5]))",
        ),
        "Region lifetime mismatch",
    );
    reject(
        &main_fn("region a:\n    let v = a.alloc([42])\n    let r: ref[b] Vec[Int] = v"),
        "Region label mismatch",
    );
    reject(
        &main_fn("region a:\n    let v = a.alloc([42])\n    let out = move v"),
        "Cannot move a borrowed",
    );
}
#[test]
fn resources_cannot_skip_destructors() {
    reject(
        "@noarc module\nstruct Guard:\n    id: Int\nimpl Guard:\n    fn __drop__(mut self):\n        print(self.id)\nfn main():\n    region a:\n        let x = a.alloc(Guard(1))\n",
        "cannot require __drop__",
    );
    reject(
        &main_fn("let xs = [1]\nregion a:\n    let borrowed = a.alloc(xs)"),
        "Unsupported region initializer",
    );
}
#[test]
fn fields_require_a_region_and_borrowing_cannot_launder_a_pointer() {
    reject(
        "class Node:\n    tag: Int\nstruct Pair:\n    left: ref Node\n",
        "Missing region label",
    );
    reject(
        "@noarc module\nclass Node:\n    tag: Int\nclass Pair:\n    left: ref[a] Node\nfn main():\n    region a:\n        let x = a.alloc(Node(1))\n        let box = Pair(x)\n",
        "Borrowed fields require",
    );
    let a = ok(include_str!("../../../examples/stage20/graph.vl"));
    assert!(a.layouts["Edge"].borrowed_fields.contains("source"));
    assert!(a.instances["main"].regions.len() >= 7);
    ok(include_str!("../../../examples/stage20/ast.vl"));
}
#[test]
fn crossing_modes_requires_explicit_transfer() {
    let sample = include_str!("../../../examples/stage20/interop.vl");
    let a = ok(sample);
    assert!(a.instances["consume"].owned_params.contains(&0));
    assert_eq!(a.instances["main"].transfers.len(), 1);
    reject(
        &sample.replace("move data", "data"),
        "requires explicit move",
    );
    reject(&format!("{sample}    print(data.len())\n"), "moved value");
    reject(
        "fn arc() -> Vec[Int]:\n    return [1]\n@noarc fn main():\n    let xs = arc()\n",
        "ARC result is not proven unique",
    );
    reject(
        "fn keep(xs: Vec[Int]):\n    print(xs.len())\n@noarc fn main():\n    region a:\n        keep(a.alloc([1]))\n",
        "crosses into ARC",
    );
}
#[test]
fn noarc_interface_invalidates_old_callers_and_metadata_rebases() {
    let mut cache = FunctionCache::default();
    let base = "fn read(xs: Vec[Int]) -> Int:\n    return xs[0]\nfn main():\n    region r:\n        let v = r.alloc([42])\n        let view = ref v\n        print(read(view))\n";
    let mut run = |src: &str| {
        analyze_incremental(
            &velo_parser::parse(src).unwrap(),
            &[(0, String::new())],
            &mut cache,
        )
    };
    let src = format!("@noarc {base}");
    let (cold, _) = run(&src);
    assert!(cold.diagnostics.is_empty(), "{:?}", cold.diagnostics);
    let (warm, stats) = run(&format!("# relocated\n{src}"));
    assert_eq!(stats.hits.len(), 2);
    let a = &cold.instances["main"];
    let b = &warm.instances["main"];
    assert_eq!(
        b.regions.keys().next().unwrap() - a.regions.keys().next().unwrap(),
        12
    );
    assert_eq!(
        b.borrows.keys().next().unwrap() - a.borrows.keys().next().unwrap(),
        12
    );
    let (ordinary, stats) = run(base);
    assert!(stats.misses.contains("main"));
    assert!(
        ordinary
            .diagnostics
            .iter()
            .any(|d| d.message.contains("crosses into ARC"))
    );
}

#[test]
fn loops_and_consumed_arguments_keep_previous_uses_alive() {
    reject(
        &main_fn("var x = 1\nlet r = ref x\nfor i in 0..3:\n    print(r)\n    x = i"),
        "Conflicting active borrows",
    );
    reject(
        "@noarc module\nfn take(xs: Vec[Int], move ys: Vec[Int]):\n    print(xs[0])\nfn main():\n    let x = [1]\n    take(x, move x)\n",
        "Conflicting borrows in one call",
    );
}

#[test]
fn region_fields_keep_their_loans_until_exit() {
    let src = "@noarc module\nclass Node:\n    id: Int\nclass Link:\n    node: ref mut[g] Node\nfn main():\n    region g:\n        var root = g.alloc(Node(7))\n        var link = g.alloc(Link(root))\n        link.node.id = 42\n        print(link.node.id)\n";
    ok(src);
    reject(
        &format!("{src}        print(root.id)\n"),
        "Conflicting active borrows",
    );
    reject(
        &src.replace("ref mut", "ref"),
        "Cannot write through a shared reference",
    );
    reject(
        &src.replace("ref mut", "ref")
            .replace("link.node.id = 42", "root.id = 42"),
        "Conflicting active borrows",
    );
    reject(
        &src.replace("link.node.id = 42", "link.node = g.alloc(Node(42))"),
        "Cannot rebind a borrowed field",
    );
}

#[test]
fn stored_region_elements_and_arc_inputs_cannot_be_exclusively_borrowed() {
    let program = "@noarc module\nclass Node:\n    id: Int\nfn main():\n    region graph:\n        var a = graph.alloc(Node(1))\n        let nodes = graph.alloc(Vec[Node].new())\n        region tmp:\n            nodes.push(a)\n        a.id = 2\n";
    reject(program, "Conflicting active borrows");
    reject(
        &program.replace("a.id = 2", "nodes[0].id = 2"),
        "Cannot write through a shared reference",
    );
    reject(
        "@noarc fn update(mut x: Vec[Int]):\n    x[0] = 1\nfn main():\n    var xs = [0]\n    update(xs)\n",
        "Cannot lend shared ARC storage",
    );
    reject(
        &main_fn("let xs = [1]\nlet maybe = Some(xs)"),
        "Storing an owned value requires move",
    );
}

#[test]
fn returned_exclusive_loan_protects_the_callers_owner() {
    let src = "@noarc module\nfn edit(x: ref mut[a] Vec[Int]) -> ref mut[a] Vec[Int]:\n    return ref mut x\nfn main():\n    var xs = [1]\n    let loan: ref mut Vec[Int] = edit(ref mut xs)\n    loan[0] = 42\n    print(xs[0])\n";
    ok(src);
    reject(
        &src.replace("return ref mut x", "return ref x"),
        "Shared view cannot be returned as exclusive",
    );
    reject(
        &src.replace("loan[0] = 42", "print(xs[0])\n    loan[0] = 42"),
        "Conflicting active borrows",
    );
    reject(
        "@noarc fn bad(x: ref mut Int) -> ref mut Int:\n    return ref mut x\n",
        "Mutable scalar reference",
    );
}
