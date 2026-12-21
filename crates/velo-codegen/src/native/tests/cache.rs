use super::*;
use object::{ObjectSection, SectionKind};

#[derive(Default)]
struct MemoryCache {
    workers: Option<usize>,
    objects: BTreeMap<String, ([u8; 32], Vec<u8>)>,
    compiled: Vec<String>,
}

impl ObjectCache for MemoryCache {
    fn codegen_units(&self) -> usize {
        self.workers.unwrap_or(4)
    }
    fn load(&mut self, function: &str, key: &[u8; 32]) -> Option<Vec<u8>> {
        let (stored, bytes) = self.objects.get(function)?;
        (key == stored).then(|| bytes.clone())
    }

    fn store(&mut self, function: &str, key: &[u8; 32], object: &[u8]) {
        let file = object::File::parse(object).unwrap();
        assert!(file.section_by_name(".vmeta").is_some());
        assert!(
            file.sections()
                .any(|s| s.kind() == SectionKind::Text && s.size() > 0)
        );
        self.compiled.push(function.to_owned());
        self.objects
            .insert(function.to_owned(), (*key, object.to_vec()));
    }
}

#[test]
fn parallel_misses_preserve_object_and_listing_order() {
    let mut src = String::new();
    for i in 0..12 {
        src.push_str(&format!(
            "@inline(never)\nfn work{i}(x: Int) -> Int:\n    return x + {i}\n"
        ));
    }
    src.push_str("fn main():\n");
    for i in 0..12 {
        src.push_str(&format!("    print(work{i}(1))\n"));
    }
    let ast = velo_parser::parse(&src).unwrap();
    let p = velo_ir::lower_program(&velo_sema::analyze(&ast)).unwrap();
    let frames = SourceMap::new();
    let mut one = MemoryCache {
        workers: Some(1),
        ..Default::default()
    };
    let mut many = MemoryCache {
        workers: Some(4),
        ..Default::default()
    };
    let expected = cached(&p, &frames, &mut one);
    assert_eq!(cached(&p, &frames, &mut many), expected);
    assert_eq!(one.compiled, many.compiled);
    assert!(many.compiled.len() >= 12);
    many.objects.remove("work3");
    many.objects.remove("work7");
    assert_eq!(cached(&p, &frames, &mut many), expected);
    assert_eq!(many.compiled, ["work3", "work7"]);
}

#[test]
fn relink_cached_caller_against_a_new_recursive_body() {
    use std::{env, fs, process::Command};
    let root = env::temp_dir().join(format!("velo-cache-test-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let binary = root.join(format!("program{}", env::consts::EXE_SUFFIX));
    let mut cache = MemoryCache::default();
    let frames = source();
    for (base, expected, compiled) in [(1, "11", 2), (5, "15", 1), (5, "15", 0)] {
        let source = format!(
            r#"fn work(n: Int) -> Int:
    if n == 0:
        return {base}
    return work(n - 1) + n

fn main():
    print("sum")
    print(work(4))
"#
        );
        let ast = velo_parser::parse(&source).unwrap();
        let program = velo_ir::lower_program(&velo_sema::analyze(&ast)).unwrap();
        cache.compiled.clear();
        let object = crate::build_with_cache(
            &program,
            OptLevel::O0,
            &binary,
            &frames,
            &mut Listings::default(),
            TargetCpu::Generic,
            None,
            &mut cache,
        )
        .unwrap();
        assert_eq!(cache.compiled.len(), compiled, "{:?}", cache.compiled);
        let output = Command::new(&binary).current_dir(&root).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout)
                .unwrap()
                .replace("\r\n", "\n"),
            format!("sum\n{expected}\n")
        );
        fs::remove_file(object).unwrap();
        fs::remove_file(&binary).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

fn cached(p: &Program, frames: &SourceMap, cache: &mut MemoryCache) -> (Vec<u8>, String, String) {
    cache.compiled.clear();
    let mut listings = Listings::new(true, true);
    let obj = emit_cached_object(
        p,
        OptLevel::O2,
        frames,
        &mut listings,
        TargetCpu::Generic,
        None,
        cache,
    )
    .unwrap();
    assert!(
        object::File::parse(&*obj)
            .unwrap()
            .section_by_name(".vmeta")
            .is_none()
    );
    (obj, listings.clif.unwrap(), listings.assembly.unwrap())
}

#[test]
fn adding_a_symbol_preserves_indirect_calls_and_rebinds_existing_constants() {
    let mut p = single(vec![Op::FuncAddr("work".into()), Op::Indirect(0, vec![])]);
    p.functions.extend([(
        "work".into(),
        arc_program().functions.remove("main").unwrap(),
    )]);
    let mut cache = MemoryCache::default();
    let frames = source();
    let first = cached(&p, &frames, &mut cache);
    assert_eq!(cache.compiled, ["main", "work"]);
    assert_eq!(first, cached(&p, &frames, &mut cache));
    assert!(cache.compiled.is_empty());
    let additional = single(vec![Op::Data(b"extra".to_vec())]);
    p.functions
        .insert("before".into(), additional.functions["main"].clone());
    let added = cached(&p, &frames, &mut cache);
    assert_eq!(cache.compiled, ["before"]);
    assert_eq!(added, cached(&p, &frames, &mut MemoryCache::default()));
    assert_ne!(first.0, added.0);
}

#[test]
fn moved_caller_reuses_text_and_refreshes_source_positions() {
    let mut p = single(vec![Op::Call("work".into(), vec![])]);
    p.functions.insert(
        "work".into(),
        binary(Bin::Add, 24, 18).functions["main"].clone(),
    );
    let mut cache = MemoryCache::default();
    let mut frames = source();
    let first = cached(&p, &frames, &mut cache);
    frames.get_mut("main").unwrap().line = 192;
    let moved = cached(&p, &frames, &mut cache);
    assert!(cache.compiled.is_empty());
    assert_ne!(first.0, moved.0);
    assert!(moved.1.contains("src/test.vl:192:5"));
    assert!(moved.2.contains("src/test.vl:192:5"));
    p.functions.get_mut("work").unwrap().blocks[0].insts[0].op = Op::Const(99);
    let edited = cached(&p, &frames, &mut cache);
    assert_eq!(cache.compiled, ["work"]);
    assert_eq!(edited, cached(&p, &frames, &mut MemoryCache::default()));
    cache.objects.get_mut("main").unwrap().1.truncate(16);
    assert_eq!(edited, cached(&p, &frames, &mut cache));
    assert_eq!(cache.compiled, ["main"]);
}

#[test]
fn options_and_profile_schema_partition_machine_code() {
    let mut program = arc_program();
    let mut cache = MemoryCache::default();
    let frames = source();
    let mut generate = |p: &Program, level, cpu, training, miss| {
        cache.compiled.clear();
        let obj = emit_cached_object(
            p,
            level,
            &frames,
            &mut Listings::default(),
            cpu,
            training,
            &mut cache,
        )
        .unwrap();
        assert_eq!(!cache.compiled.is_empty(), miss);
        obj
    };
    generate(&program, OptLevel::O0, TargetCpu::Generic, None, true);
    generate(&program, OptLevel::O2, TargetCpu::Generic, None, true);
    generate(&program, OptLevel::O2, TargetCpu::Native, None, true);
    let schema = velo_opt::pgo::instrument(&mut program).unwrap();
    let first = generate(
        &program,
        OptLevel::O2,
        TargetCpu::Native,
        Some(schema),
        true,
    );
    assert_eq!(
        first,
        generate(
            &program,
            OptLevel::O2,
            TargetCpu::Native,
            Some(schema),
            false
        )
    );
    let mut other = schema;
    other.digest[0] ^= 1;
    assert_ne!(
        first,
        generate(&program, OptLevel::O2, TargetCpu::Native, Some(other), true)
    );
}
