//! Run the generated compiler as a separate process. Never use the host compiler
//! to repair missing output or rebuild a failed stage.
use object::{Architecture, BinaryFormat, Object, ObjectKind, ObjectSection, ObjectSymbol};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    process::Command,
};
use wasmi::{Caller, Config, Engine, Linker, Module, Store};

struct Bootstrap(PathBuf);

impl Drop for Bootstrap {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Bootstrap {
    fn build() -> Self {
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(tmp).unwrap();
        let dir = tmp
            .canonicalize()
            .unwrap()
            .join(format!("stage26 {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compiler/velo_self");
        fs::copy(source.join("velo.toml"), project.0.join("velo.toml")).unwrap();
        for folder in ["include", "src", "include/backend", "src/backend"] {
            let destination = project.0.join(folder);
            fs::create_dir(&destination).unwrap();
            for item in fs::read_dir(source.join(folder)).unwrap() {
                let file = item.unwrap();
                if matches!(
                    file.path().extension().and_then(|s| s.to_str()),
                    Some("vl" | "vlh")
                ) {
                    fs::copy(file.path(), destination.join(file.file_name())).unwrap();
                }
            }
        }
        project.write(
            "fib.vl",
            include_str!("../../../examples/stage6/fibonacci.vl"),
        );
        project.write("sum.vl", include_str!("../../../examples/stage21/sum.vl"));
        project.run(
            env!("CARGO_BIN_EXE_velo"),
            &["build", ".", "--no-pch", "-O3", "-o", STAGE1],
        );
        project
    }

    fn write(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }

    fn run(&self, name: &str, args: &[&str]) -> String {
        let out = Command::new(self.0.join(name))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{name} {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
    }

    fn rejects_invalid_source(&self, compiler: &str, output: &str) {
        let out = Command::new(self.0.join(compiler))
            .current_dir(&self.0)
            .args(["build", "broken.vl", "-o", output])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{compiler}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("broken.vl"),
            "{out:?}"
        );
        assert!(!self.0.join(output).exists());
    }
}

const STAGE1: &str = if cfg!(windows) {
    "stage1.exe"
} else {
    "stage1"
};

fn check_coff(p: &Bootstrap) {
    p.run(STAGE1, &["build", "fib.vl", "--emit-obj", "-o", "fib.obj"]);
    let bytes = p.bytes("fib.obj");
    let obj = object::File::parse(&*bytes).unwrap();
    assert_eq!(obj.format(), BinaryFormat::Coff);
    assert_eq!(obj.kind(), ObjectKind::Relocatable);
    assert_eq!(obj.architecture(), Architecture::X86_64);
    let text = obj.section_by_name(".text").unwrap();
    assert!(!text.data().unwrap().is_empty());
    assert!(text.relocations().next().is_some());
    for name in ["main", "mainCRTStartup"] {
        let symbol = obj.symbol_by_name(name).unwrap();
        assert!(symbol.is_definition() && symbol.is_global());
        assert_eq!(symbol.section_index(), Some(text.index()));
        assert!(symbol.address() < text.size());
    }
    assert!(
        obj.symbols()
            .any(|s| s.is_undefined() && s.name() == Ok("__imp_ExitProcess"))
    );
}

#[derive(Default)]
struct Streams {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

fn run_wasi(bytes: &[u8], input: &str) -> String {
    let engine = Engine::new(Config::default().consume_fuel(true));
    let module = Module::new(&engine, bytes).unwrap();
    let mut linker = Linker::<Streams>::new(&engine);
    for (name, reading) in [("fd_read", true), ("fd_write", false)] {
        linker
            .func_wrap(
                "wasi_snapshot_preview1",
                name,
                move |mut caller: Caller<'_, Streams>, fd: i32, iov: u32, count: u32, done: u32| {
                    assert_eq!(fd, if reading { 0 } else { 1 });
                    let memory = caller.get_export("memory").unwrap().into_memory().unwrap();
                    let (mem, io) = memory.data_and_store_mut(&mut caller);
                    let mut total = 0u32;
                    for i in 0..count {
                        let off = (iov + 8 * i) as usize;
                        let start =
                            u32::from_le_bytes(mem[off..off + 4].try_into().unwrap()) as usize;
                        let len =
                            u32::from_le_bytes(mem[off + 4..off + 8].try_into().unwrap()) as usize;
                        let slice = &mut mem[start..start + len];
                        if reading {
                            let got = io.input.read(slice).unwrap();
                            total += got as u32;
                            if got < len {
                                break;
                            }
                        } else {
                            io.output.extend_from_slice(slice);
                            total += len as u32;
                        }
                    }
                    mem[done as usize..done as usize + 4].copy_from_slice(&total.to_le_bytes());
                    0i32
                },
            )
            .unwrap();
    }
    let mut store = Store::new(
        &engine,
        Streams {
            input: Cursor::new(input.as_bytes().to_owned()),
            ..Default::default()
        },
    );
    store.set_fuel(5_000_000).unwrap();
    let instance = linker
        .instantiate(&mut store, &module)
        .unwrap()
        .start(&mut store)
        .unwrap();
    let add = instance
        .get_typed_func::<(i64, i64), i64>(&store, "add")
        .unwrap();
    assert_eq!(add.call(&mut store, (18, -7)).unwrap(), 11);
    instance
        .get_typed_func::<(), ()>(&store, "_start")
        .unwrap()
        .call(&mut store, ())
        .unwrap();
    String::from_utf8(store.into_data().output).unwrap()
}

fn check_wasm(p: &Bootstrap) {
    p.run(
        STAGE1,
        &[
            "build",
            "sum.vl",
            "--target",
            "wasm32-wasi",
            "-o",
            "sum.wasm",
        ],
    );
    let bytes = p.bytes("sum.wasm");
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    assert_eq!(run_wasi(&bytes, "4 10 -3 7 8\n"), "22\n");
    assert_eq!(run_wasi(&bytes, "0\n"), "0\n");
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn check_backend_semantics(p: &Bootstrap) {
    p.write(
        "semantics.vl",
        include_str!("../../../compiler/velo_self/tests/backend_semantics.vl"),
    );
    let expected = concat!(
        "28\ntrue\n194\n100\n21\n27\n",
        "300\n30\n3\n3000\n400\n40\nstop\n5\n4\n6\n",
        "19\n9\n11\n11\n9\n90\n4\n0\n90\n27\n"
    );
    assert_eq!(
        p.run(env!("CARGO_BIN_EXE_velo"), &["run", "semantics.vl"]),
        expected
    );
    for stage in [STAGE1, "stage2.exe", "stage3.exe"] {
        let output = format!("semantics-{stage}");
        p.run(stage, &["build", "semantics.vl", "-o", &output]);
        assert_eq!(p.run(&output, &[]), expected, "{stage}");
        if stage != STAGE1 {
            let wasm = format!("{output}.wasm");
            p.run(
                stage,
                &[
                    "build",
                    "semantics.vl",
                    "--target",
                    "wasm32-wasi",
                    "-o",
                    &wasm,
                ],
            );
            assert_eq!(run_wasi(&p.bytes(&wasm), ""), expected, "{stage} Wasm");
        }
    }
    for (name, src) in [
        (
            "empty",
            include_str!("../../../fuzz/regressions/self/invalid_empty_slice.vl"),
        ),
        (
            "reverse",
            include_str!("../../../fuzz/regressions/self/reversed_slice.vl"),
        ),
    ] {
        let file = format!("{name}.vl");
        let binary = format!("{name}.exe");
        p.write(&file, src);
        p.run("stage2.exe", &["build", &file, "-o", &binary]);
        let result = Command::new(p.0.join(binary)).output().unwrap();
        assert_eq!(result.status.code(), Some(101), "{name} slice bounds");
        assert!(result.stdout.is_empty());
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn check_fixed_point(p: &Bootstrap) {
    use sha2::{Digest, Sha256};
    for (compiler, next) in [(STAGE1, "stage2.exe"), ("stage2.exe", "stage3.exe")] {
        p.run(compiler, &["build", ".", "-O3", "-o", next]);
        let bytes = p.bytes(next);
        let pe = object::File::parse(&*bytes).unwrap();
        assert_eq!(pe.format(), BinaryFormat::Pe);
        assert_eq!(pe.architecture(), Architecture::X86_64);
        assert_eq!(pe.kind(), ObjectKind::Executable);
    }
    let second = p.bytes("stage2.exe");
    let third = p.bytes("stage3.exe");
    assert_eq!(Sha256::digest(&second), Sha256::digest(&third));
    assert!(second == third, "Stage 2 and Stage 3 differ");
    check_backend_semantics(p);
    for stage in ["stage2.exe", "stage3.exe"] {
        p.run(
            stage,
            &[
                "build",
                "sum.vl",
                "--target",
                "wasm32-wasi",
                "-o",
                &format!("{stage}.wasm"),
            ],
        );
    }
    let wasm = p.bytes("stage2.exe.wasm");
    assert!(wasm == p.bytes("stage3.exe.wasm"));
    assert_eq!(run_wasi(&wasm, "4 10 -3 7 8\n"), "22\n");
    p.write("repeat.vl", "fn main():\n    let xs = [42] * 53\n    let ok = xs[52] == 42\n    print(ok)\n    print(xs[51])\n");
    p.run("stage2.exe", &["build", "repeat.vl", "-o", "repeat.exe"]);
    assert_eq!(p.run("repeat.exe", &[]), "true\n42\n");
    // Right-nested weighted terms keep more than five values live at once.
    // Rotating arguments across recursive calls also checks frame isolation.
    p.write(
        "pressure.vl",
        r#"fn rotate(n: Int, a: Int, b: Int, c: Int, d: Int, e: Int, f: Int, g: Int) -> Int:
    if n == 0:
        return a + (2*b + (3*c + (4*d + (5*e + (6*f + 7*g)))))
    return n + rotate(n - 1, b, c, d, e, f, g, a + 1)

fn main():
    print(rotate(0, 1, 2, 3, 4, 5, 6, 7))
    print(rotate(2, 1, 2, 3, 4, 5, 6, 7))
"#,
    );
    p.run(
        "stage2.exe",
        &["build", "pressure.vl", "-o", "pressure.exe"],
    );
    assert_eq!(p.run("pressure.exe", &[]), "140\n121\n");
    p.rejects_invalid_source("stage2.exe", "invalid2.exe");
}

#[test]
fn stage26_self_hosted_backends() {
    let p = Bootstrap::build();
    p.write("broken.vl", "fn main():\n    let value =\n");
    std::thread::scope(|scope| {
        scope.spawn(|| check_coff(&p));
        scope.spawn(|| check_wasm(&p));
        scope.spawn(|| p.rejects_invalid_source(STAGE1, "invalid1.exe"));
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            scope.spawn(|| check_fixed_point(&p));
            scope.spawn(|| {
                p.run(STAGE1, &["build", "fib.vl", "--ssa", "-o", "fib.exe"]);
                assert_eq!(p.run("fib.exe", &[]), "0\n1\n6765\n");
            });
        }
    });
}
