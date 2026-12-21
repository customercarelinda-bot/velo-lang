//! 每轮变更都与完整冷检查比较，包括语义表的全局字节坐标与诊断。
use std::collections::BTreeSet;
use velo_sema::{CheckStats, FunctionCache, analyze_from, analyze_incremental, analyze_package};

fn check(cache: &mut FunctionCache, src: &str, valid: bool) -> CheckStats {
    let mut modules = vec![(0, String::new())];
    if let Some(offset) = src.find("# pkg") {
        modules.push((offset, "pkg".into()));
    }
    let mut module = velo_parser::parse(src).unwrap();
    if !module.macros.is_empty() {
        assert!(velo_sema::macros::expand(&mut module).is_empty());
    }
    let (actual, stats) = analyze_incremental(&module, &modules, cache);
    let cold = analyze_package(&module, &modules);
    assert_eq!(actual.diagnostics, cold.diagnostics);
    assert_eq!(
        actual.diagnostics.is_empty(),
        valid,
        "{:?}",
        actual.diagnostics
    );
    assert_eq!(actual.constants, cold.constants);
    assert_eq!(actual.instances.len(), cold.instances.len());
    for (symbol, expected) in &cold.instances {
        let a = bincode::serialize(&actual.instances[symbol]).unwrap();
        let b = bincode::serialize(expected).unwrap();
        assert!(a == b, "different checked instance {symbol}");
    }
    assert!(
        bincode::serialize(&actual.layouts).unwrap() == bincode::serialize(&cold.layouts).unwrap()
    );
    stats
}

fn names<const N: usize>(items: [&str; N]) -> BTreeSet<String> {
    items.map(String::from).into()
}

const SOURCE: &str = "\
fn leaf(n: Int = 2) -> Int:
    return n + 1
fn caller() -> Int:
    return leaf()
fn main():
    print(caller())
";

#[test]
fn persist_relocate_and_cut_off_at_interfaces() {
    fn shareable<T: Send + Sync>() {}
    shareable::<FunctionCache>();
    let mut cache = FunctionCache::default();
    let cold = check(&mut cache, SOURCE, true);
    assert_eq!(cold.misses, names(["leaf", "caller", "main"]));
    assert_eq!(cold.dependencies["caller"], names(["leaf"]));
    let mut cache = bincode::deserialize(&bincode::serialize(&cache).unwrap()).unwrap();
    let warm = check(&mut cache, SOURCE, true);
    assert_eq!(warm.hits, cold.misses);
    let edited = SOURCE.replace("+ 1", "+ 12345");
    let body = check(&mut cache, &edited, true);
    assert_eq!(body.misses, names(["leaf"]));
    assert_eq!(body.hits, names(["caller", "main"]));
    assert_eq!(body.interfaces, cold.interfaces);
    assert_eq!(body.fingerprints["caller"], cold.fingerprints["caller"]);
    let sig = check(&mut cache, &edited.replace("= 2", "= 3"), true);
    assert_eq!(sig.misses, names(["leaf", "caller"]));
    assert_eq!(sig.hits, names(["main"]));
}

#[test]
fn diagnostics_are_fresh_when_other_functions_hit() {
    let mut cache = FunctionCache::default();
    check(&mut cache, SOURCE, true);
    let err = SOURCE
        .replace("= 2) -> Int", "= 2) -> Bool")
        .replace("n + 1", "true");
    let stats = check(&mut cache, &err, false);
    assert_eq!(stats.hits, names(["main"]));
    let shifted = check(&mut cache, &format!("# comment\n{err}"), false);
    assert_eq!(shifted.misses, names(["caller"]));
    assert_eq!(shifted.hits, names(["leaf", "main"]));
    assert_eq!(check(&mut cache, SOURCE, true).hits, names(["main"]));
}

#[test]
fn replay_specializations_even_if_the_first_caller_was_deleted() {
    let source = "\
fn identity[T](value: T) -> T:
    return value
fn a():
    print(identity(1))
fn b():
    print(identity(2))
    print(identity(true))
";
    let mut cache = FunctionCache::default();
    check(&mut cache, source, true);
    let reuse = check(&mut cache, &source.replace("identity(1)", "0"), true);
    assert_eq!(reuse.hits, names(["b", "identity[Int]", "identity[Bool]"]));
    assert_eq!(
        reuse.dependencies["b"],
        names(["identity[Int]", "identity[Bool]"])
    );
}

#[test]
fn replay_methods_closures_placement_and_layouts() {
    for source in [
        include_str!("../../../examples/stage11/functions.vl"),
        include_str!("../../../examples/stage13/matrix.vl"),
        include_str!("../../../examples/stage13/raii.vl"),
        include_str!("../../../examples/stage13/ctfe.vl"),
        include_str!("../../../examples/stage13/operators.vl"),
        include_str!("../../../examples/stdlib_tests/math.vl"),
        include_str!("../../../examples/stdlib_tests/io.vl"),
    ] {
        let mut cache = FunctionCache::default();
        let original = format!("fn before():\n    print(1)\n{source}");
        check(&mut cache, &original, true);
        let edited = original.replacen("print(1)", "print(123456)", 1);
        assert_eq!(check(&mut cache, &edited, true).misses, names(["before"]));
        assert_eq!(check(&mut cache, &original, true).misses, names(["before"]));
    }
}

#[test]
fn ctfe_body_changes_invalidate_indirect_users() {
    let source = "\
comptime fn inner(x: Int) -> Int:
    return x + 1
comptime fn outer(y: Int) -> Int:
    return inner(y) * 2
fn main():
    let n = comptime:
        return outer(5)
    print(n)
fn independent():
    print(123)
";
    let mut cache = FunctionCache::default();
    check(&mut cache, source, true);
    let updated = check(&mut cache, &source.replace("+ 1", "+ 10"), true);
    assert!(updated.misses.contains("main"));
    assert!(updated.hits.contains("independent"));
}

#[test]
fn qualified_names_and_public_interface_across_files() {
    let source = "\
mod pkg
from pkg import fetch as get
fn main():
    print(get(42))
fn helper():
    print(10)
# pkg
pub fn fetch(x: Int) -> Int:
    return x + 1
";
    let mut cache = FunctionCache::default();
    let stats = check(&mut cache, source, true);
    assert_eq!(stats.dependencies["main"], names(["pkg.fetch"]));
    let edited = source.replace("+ 1", "+ 42");
    assert_eq!(
        check(&mut cache, &edited, true).hits,
        names(["helper", "main"])
    );
    let sig = edited.replace("x: Int", "x: Int, opt: Bool = true");
    assert_eq!(
        check(&mut cache, &sig, true).misses,
        names(["main", "pkg.fetch"])
    );
}

#[test]
fn demand_reaches_function_values_recursion_and_specializations_only() {
    let source = "\
fn id[T](x: T) -> T:
    return x
fn count(n: Int) -> Int:
    if n == 0:
        return id(1)
    return count(n - 1)
fn run():
    let callback = count
    print(callback(3))
fn other():
    print(123)
fn broken():
    print(undefined)
";
    let mut cache = FunctionCache::default();
    let modules = [(0, String::new())];
    let module = velo_parser::parse(source).unwrap();
    let (run, stats) = analyze_from(&module, &modules, &mut cache, "run");
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(stats.misses, names(["run", "count", "id[Int]"]));
    assert_eq!(stats.dependencies["run"], names(["count"]));
    assert_eq!(stats.dependencies["count"], names(["count", "id[Int]"]));
    let (_, second) = analyze_from(&module, &modules, &mut cache, "other");
    assert_eq!(second.misses, names(["other"]));
    let (_, third) = analyze_from(&module, &modules, &mut cache, "run");
    assert_eq!(third.hits, stats.misses);
    let all = check(&mut cache, source, false);
    assert_eq!(all.misses, names(["broken"]));
    for id in ["id", "missing"] {
        let (invalid, _) = analyze_from(&module, &modules, &mut cache, id);
        assert!(!invalid.diagnostics.is_empty());
    }
}

#[test]
fn demand_infers_mutable_self_and_reuses_fixed_point() {
    let module =
        velo_parser::parse(include_str!("../../../examples/stage11/functions.vl")).unwrap();
    let mut cache = FunctionCache::default();
    let modules = [(0, String::new())];
    let (run, stats) = analyze_from(&module, &modules, &mut cache, "Counter.next");
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(stats.misses, names(["Counter.next", "Counter.add"]));
    let all = analyze_package(&module, &modules);
    for (key, instance) in &run.instances {
        assert_eq!(instance.params, all.instances[key].params);
    }
    let (_, second) = analyze_from(&module, &modules, &mut cache, "Counter.next");
    assert_eq!(second.hits, stats.misses);
}

#[test]
fn expanded_macro_changes_only_the_consuming_body() {
    let source = "\
macro twice(x) = x + x
fn calc(x: Int) -> Int:
    return twice!(x)
fn main():
    print(calc(2))
";
    let mut cache = FunctionCache::default();
    check(&mut cache, source, true);
    let shifted = check(&mut cache, &format!("# 前置说明\n{source}"), true);
    assert!(shifted.misses.is_empty());
    let changed = check(&mut cache, &source.replace("x + x", "x * 3"), true);
    assert_eq!(changed.misses, names(["calc"]));
    assert_eq!(changed.hits, names(["main"]));
}

#[test]
fn changed_exported_record_rechecks_cross_module_uses() {
    let src = "\
mod pkg
from pkg import Pair
fn read(pair: Pair) -> Int:
    return pair.first
# pkg
pub struct Pair:
    pub first: Int
    pub second: Bool
";
    let mut cache = FunctionCache::default();
    check(&mut cache, src, true);
    let updated = check(&mut cache, &src.replace("first: Int", "first: Bool"), false);
    assert_eq!(updated.misses, names(["read"]));
}

#[test]
fn header_defaults_are_interface_data_and_use_independent_file_offsets() {
    let mut cache = FunctionCache::default();
    let mut run = |n: usize, value: usize| {
        let header = format!("fn get(x: Int = {value}) -> Int\n");
        let mut module = velo_parser::parse_header(&header).unwrap();
        let src = format!(
            "fn before():\n    print({n})\nfn get(x: Int) -> Int:\n    return x\nfn main():\n    print(get())\n"
        );
        let parsed = velo_parser::parse_at(&src, header.len() + 1);
        assert!(parsed.diagnostics.is_empty());
        module.items.extend(parsed.module.items);
        module.span.end = parsed.module.span.end;
        assert!(velo_sema::headers::link(&mut module).is_empty());
        let (out, stats) = analyze_incremental(&module, &[(0, String::new())], &mut cache);
        assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
        assert!(
            out.instances["main"]
                .plans
                .values()
                .any(|p| p.defaults == [(0, velo_sema::ConstValue::Int(value as i64))])
        );
        stats
    };
    run(1, 2);
    assert_eq!(run(12345, 2).misses, names(["before"]));
    assert_eq!(run(12345, 42).misses, names(["get", "main"]));
}

#[test]
fn a_capturing_local_function_has_its_own_direct_edges() {
    let source = "\
fn next(n: Int) -> Int:
    return n + 1
fn main():
    let x = 4
    fn inner() -> Int:
        return next(x)
    print(inner())
";
    let mut cache = FunctionCache::default();
    let cold = check(&mut cache, source, true);
    let id = cold.dependencies["main"].first().unwrap();
    assert!(id.starts_with("main$local_"));
    assert_eq!(cold.dependencies[id], names(["next"]));
    let edited = check(&mut cache, &source.replace("n + 1", "n + 12345"), true);
    assert_eq!(cold.dependencies, edited.dependencies);
    assert_eq!(edited.misses, names(["next"]));
}
