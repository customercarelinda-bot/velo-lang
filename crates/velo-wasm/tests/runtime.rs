//! Exercise the actual compiler and the import-free browser ABI in wasmi.
use std::collections::BTreeMap;
use velo_wasm::{Mode, lower};
use wasmi::{Engine, Linker, Module, Store};

fn run(src: &str, input: &str) -> String {
    run_checked(src, input, false)
}
fn run_checked(src: &str, input: &str, expect_trap: bool) -> String {
    let syntax = velo_parser::parse(src).unwrap();
    let checked = velo_sema::analyze(&syntax);
    assert!(
        checked.diagnostics.is_empty(),
        "{:?}\n{}",
        checked.diagnostics,
        src
    );
    let ir = velo_ir::lower_program(&checked).unwrap();
    let bytes = lower(&ir, Mode::Browser, &BTreeMap::new()).unwrap();
    let engine = Engine::default();
    let module = Module::new(&engine, &bytes[..]).unwrap();
    assert_eq!(module.imports().count(), 0);
    let mut store = Store::new(&engine, ());
    let instance = Linker::<()>::new(&engine)
        .instantiate(&mut store, &module)
        .unwrap()
        .start(&mut store)
        .unwrap();
    let mem = instance.get_memory(&store, "memory").unwrap();
    let size = input.len() as i32;
    let at = instance
        .get_typed_func::<i32, i32>(&store, "velo_alloc")
        .unwrap()
        .call(&mut store, size)
        .unwrap();
    mem.write(&mut store, at as usize, input.as_bytes())
        .unwrap();
    instance
        .get_typed_func::<(i32, i32), ()>(&store, "velo_input")
        .unwrap()
        .call(&mut store, (at, size))
        .unwrap();
    let result = instance
        .get_typed_func::<(), ()>(&store, "_start")
        .unwrap()
        .call(&mut store, ());
    assert_eq!(result.is_err(), expect_trap, "{result:?}");
    let pos = instance
        .get_typed_func::<(), i32>(&store, "velo_output_ptr")
        .unwrap()
        .call(&mut store, ())
        .unwrap() as usize;
    let n = instance
        .get_typed_func::<(), i32>(&store, "velo_output_len")
        .unwrap()
        .call(&mut store, ())
        .unwrap() as usize;
    String::from_utf8(mem.data(&store)[pos..pos + n].to_vec()).unwrap()
}

#[test]
fn scanner_and_writer_operate_on_utf8_input() {
    let src = r#"from std.io import FastScanner, FastWriter, println

fn main():
    let sc = FastScanner.new()
    let first = sc.next_string()
    let a, b, c = sc.next_i64(3)
    let last = sc.next_uint()
    let out = FastWriter.memory()
    out.write(first)
    out.write(" ")
    out.write_i64(a + b + c)
    println(out.contents())
    print(last)
"#;
    assert_eq!(
        run(src, "多目标🌐 -8 12 38 18446744073709551615"),
        "多目标🌐 42\n18446744073709551615\n"
    );
}
#[test]
fn formatted_interpolation_and_real_arithmetic() {
    let src = r#"fn main():
    let n = 3
    let s = "世界"
    print(f"{s} {n} {true}")
    print(-2.5)
    print(0.001)
    print(4.0 / 2.0)
    print(false)
"#;
    assert_eq!(run(src, ""), "世界 3 true\n-2.5\n0.001\n2\nfalse\n");
}
#[test]
fn region_graph_and_typed_ast() {
    assert_eq!(
        run(include_str!("../../../examples/stage20/graph.vl"), ""),
        "42\n"
    );
    assert_eq!(
        run(include_str!("../../../examples/stage20/ast.vl"), ""),
        "42\n"
    );
}
#[test]
fn growing_vector_handles_keep_contents_after_memory_grow() {
    let src = r#"from std.collections import Vec

fn main():
    let xs = Vec[Int].new()
    for i in 0..20000:
        xs.push(i)
    print(xs[19999] + xs[0])
    let ys = [18, 3, -10, 20, 0]
    ys.sort()
    print(ys[0])
    ys.reverse()
    print(ys[0])
"#;
    assert_eq!(run(src, ""), "19999\n-10\n20\n");
}
#[test]
fn drop_runs_once_on_last_release() {
    let src = r#"class Item:
    id: Int
impl Item:
    fn __drop__(mut self):
        print(self.id)

fn main():
    let a = Item(12)
    let b = a
    print(b.id + 1)
"#;
    assert_eq!(run(src, ""), "13\n12\n");
}

#[test]
fn stdlib_io_and_collections() {
    for (src, expected) in [
        (
            include_str!("../../../examples/stdlib_tests/collections.vl"),
            "std.collections ok\n",
        ),
        (
            include_str!("../../../examples/stdlib_tests/io.vl"),
            "std.io ok\n",
        ),
    ] {
        assert_eq!(run(src, ""), expected);
    }
}

#[derive(Default)]
struct Streams {
    input: &'static [u8],
    output: Vec<u8>,
}

#[test]
fn wasi_short_transfers_split_tokens_and_utf8_sequences() {
    // Force several refill and partial-write iterations even for tiny inputs.
    let src = r#"from std.io import FastScanner, println

fn main():
    let scanner = FastScanner.new()
    let number = scanner.next_i64()
    let label = scanner.next_string()
    println(f"{label}: {number}")
    println(scanner.next_float())
"#;
    assert_eq!(
        wasi_short_io(src, "-9223372036854775808 中文🌐 -5.125e2"),
        "中文🌐: -9223372036854775808\n-512.5\n"
    );
}

#[test]
fn prelude_input_shares_line_and_token_cursor_on_browser_and_wasi() {
    let source = include_str!("../../../examples/stage27/io.vl");
    let input = "李 明\r\nHello world\n41 1.25 \r\n 10\t-2 34\n36 2.75 kg 1 2 3\r\ndone\n";
    let expected = "Name? 李 明\nHello world\n42\n2.5\n42\n42 kg\n2.75\ndone\n";
    assert_eq!(run(source, input), expected);
    assert_eq!(wasi_short_io(source, input), expected);
}

fn wasi_short_io(src: &str, input: &'static str) -> String {
    let syntax = velo_parser::parse(src).unwrap();
    let analysis = velo_sema::analyze(&syntax);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let ir = velo_ir::lower_program(&analysis).unwrap();
    let bytes = lower(&ir, Mode::Wasi, &BTreeMap::new()).unwrap();
    let engine = Engine::default();
    let module = Module::new(&engine, &bytes[..]).unwrap();
    assert_eq!(module.imports().count(), 2);
    let mut linker = Linker::<Streams>::new(&engine);
    for (descriptor, name) in [(0, "fd_read"), (1, "fd_write")] {
        linker
            .func_wrap(
                "wasi_snapshot_preview1",
                name,
                move |mut caller: wasmi::Caller<'_, Streams>,
                      fd: i32,
                      pointer: i32,
                      count: i32,
                      written: i32| {
                    assert_eq!((fd, count), (descriptor, 1));
                    let memory = caller.get_export("memory").unwrap().into_memory().unwrap();
                    let mut v = [0u8; 8];
                    memory.read(&caller, pointer as usize, &mut v).unwrap();
                    let ptr = u32::from_le_bytes(v[0..4].try_into().unwrap()) as usize;
                    let count = u32::from_le_bytes(v[4..8].try_into().unwrap()) as usize;
                    let transferred = if fd == 0 {
                        let n = count.min(2).min(caller.data().input.len());
                        let (head, tail) = caller.data().input.split_at(n);
                        memory.write(&mut caller, ptr, head).unwrap();
                        caller.data_mut().input = tail;
                        n
                    } else {
                        let n = count.min(3);
                        let mut temp = [0u8; 3];
                        memory.read(&caller, ptr, &mut temp[..n]).unwrap();
                        caller.data_mut().output.extend_from_slice(&temp[..n]);
                        n
                    };
                    memory
                        .write(
                            &mut caller,
                            written as usize,
                            &(transferred as u32).to_le_bytes(),
                        )
                        .unwrap();
                    0i32
                },
            )
            .unwrap();
    }
    let mut store = Store::new(
        &engine,
        Streams {
            input: input.as_bytes(),
            ..Default::default()
        },
    );
    let instance = linker
        .instantiate(&mut store, &module)
        .unwrap()
        .start(&mut store)
        .unwrap();
    instance
        .get_typed_func::<(), ()>(&store, "_start")
        .unwrap()
        .call(&mut store, ())
        .unwrap();
    String::from_utf8(store.into_data().output).unwrap()
}

#[test]
fn mixed_mode_checks_shared_descendants_before_handoff() {
    assert_eq!(
        run(include_str!("../../../examples/stage20/interop.vl"), ""),
        "17\n42\n"
    );
    let src = r#"@noarc fn consume(move container: Vec[Vec[Int]]):
    print(container[0][0])

fn main():
    let child = [41]
    let container = [child]
    consume(move container)
    print(child[0])
"#;
    assert!(run_checked(src, "", true).contains("requires unique ownership"));
}

#[test]
fn heap_and_region_storage_are_reused() {
    let src = r#"from std.wasm import memory_pages, alloc

fn walk():
    let heap = [42] * 8192
    region a:
        let nodes = a.alloc([0] * 10000)
        region b:
            let work = b.alloc([9, 4])
            print(heap[0] + nodes[0] + work[0])

fn main():
    let start = memory_pages()
    let offset = alloc(65537)
    print(offset > 0 and memory_pages() > start)
    walk()
    let warm = memory_pages()
    for i in 0..4:
        walk()
    print(memory_pages() == warm)
"#;
    assert_eq!(run(src, ""), "true\n51\n51\n51\n51\n51\ntrue\n");
}
