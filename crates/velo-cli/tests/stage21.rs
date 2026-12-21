//! End-to-end tests use the published bytes, including after cache hits.
//! No host compiler, browser SDK or external Wasm command is required.
use object::{Architecture, BinaryFormat, Object, ObjectSymbol};
use std::{fs, path::PathBuf, process::Command};
use wasmi::{Caller, Engine, Linker, Module, Store};

struct Project(PathBuf);
impl Project {
    fn new(name: &str, src: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("stage21 {name} {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.vl"), src).unwrap();
        Self(dir.canonicalize().unwrap())
    }
    fn cmd(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_velo"));
        cmd.current_dir(&self.0)
            .env("VELO_SYSROOT", self.0.join("sysroot"))
            .env_remove("VELO_LINKER_LINUX_X86_64")
            .env_remove("VELO_LINKER_WINDOWS_X86_64")
            .env_remove("VELO_LINKER_MACOS_ARM64")
            .args(["--color", "never", "--lang", "en"]);
        cmd
    }
    fn run(&self, args: &[&str]) -> String {
        let o = self.cmd().args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {o:?}");
        String::from_utf8(o.stdout).unwrap()
    }
    fn reject(&self, args: &[&str], expected: &str) {
        let o = self.cmd().args(args).output().unwrap();
        assert!(
            !o.status.success() && String::from_utf8_lossy(&o.stderr).contains(expected),
            "{args:?}: {o:?}"
        );
    }
    fn bytes(&self, file: &str) -> Vec<u8> {
        fs::read(self.0.join(file)).unwrap()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Streams {
    input: std::io::Cursor<Vec<u8>>,
    output: Vec<u8>,
}

fn run_wasi(bytes: &[u8], input: &str) -> String {
    let engine = Engine::default();
    let module = Module::new(&engine, bytes).unwrap();
    let mut linker = Linker::<Streams>::new(&engine);
    for (name, reading) in [("fd_read", true), ("fd_write", false)] {
        linker
            .func_wrap(
                "wasi_snapshot_preview1",
                name,
                move |mut caller: Caller<'_, Streams>,
                      fd: i32,
                      iov: i32,
                      count: i32,
                      done: i32|
                      -> i32 {
                    use std::io::Read;
                    assert_eq!(fd, if reading { 0 } else { 1 });
                    let mem = caller.get_export("memory").unwrap().into_memory().unwrap();
                    let mut total = 0u32;
                    for n in 0..count {
                        let mut pair = [0; 8];
                        mem.read(&caller, (iov + n * 8) as usize, &mut pair)
                            .unwrap();
                        let pos = u32::from_le_bytes(pair[0..4].try_into().unwrap()) as usize;
                        let len = u32::from_le_bytes(pair[4..8].try_into().unwrap()) as usize;
                        assert!(len <= mem.data(&caller).len());
                        let mut buf = vec![0; len];
                        if reading {
                            let got = caller.data_mut().input.read(&mut buf).unwrap();
                            mem.write(&mut caller, pos, &buf[..got]).unwrap();
                            total += got as u32;
                            if got < len {
                                break;
                            }
                        } else {
                            mem.read(&caller, pos, &mut buf).unwrap();
                            caller.data_mut().output.extend(buf);
                            total += len as u32;
                        }
                    }
                    mem.write(&mut caller, done as usize, &total.to_le_bytes())
                        .unwrap();
                    0
                },
            )
            .unwrap();
    }
    let mut store = Store::new(
        &engine,
        Streams {
            input: std::io::Cursor::new(input.as_bytes().to_vec()),
            ..Default::default()
        },
    );
    let i = linker
        .instantiate(&mut store, &module)
        .unwrap()
        .start(&mut store)
        .unwrap();
    i.get_typed_func::<(), ()>(&store, "_start")
        .unwrap()
        .call(&mut store, ())
        .unwrap();
    String::from_utf8(store.into_data().output).unwrap()
}

const SUM: &str = include_str!("../../../examples/stage21/sum.vl");
const TARGETS: &str = include_str!("../../../examples/stage21/targets.vl");
#[test]
fn cli_wasi_executes_and_warm_cache_recreates_artifacts() {
    let p = Project::new("wasi", SUM);
    let args = [
        "build",
        "main.vl",
        "--target",
        "wasm32-wasi",
        "--lto",
        "-O3",
        "--emit-ir",
        "--emit-web-glue",
        "--timings",
    ];
    p.run(&args);
    let bytes = p.bytes("main.wasm");
    assert_eq!(run_wasi(&bytes, "4 40 3 -2 1\n"), "42\n");
    assert_eq!(run_wasi(&bytes, "0\n"), "0\n");
    for ext in ["before.ir", "after.ir", "js", "html", "wasm"] {
        fs::remove_file(p.0.join(format!("main.{ext}"))).unwrap();
    }
    let timings = p.run(&args);
    assert!(
        timings
            .lines()
            .any(|l| l.starts_with("codegen_unit") && l.ends_with("100.0%")),
        "{timings}"
    );
    assert_eq!(bytes, p.bytes("main.wasm"));
    assert!(
        String::from_utf8(p.bytes("main.after.ir"))
            .unwrap()
            .contains("fn add")
    );
    let html = String::from_utf8(p.bytes("main.html")).unwrap();
    let script = String::from_utf8(p.bytes("main.js")).unwrap();
    assert!(html.contains("./main.js") && !html.contains("https:"));
    assert!(script.contains("WebAssembly.instantiate") && !script.contains("fetch("));
}

#[test]
fn preview_two_is_a_valid_wasi_command_component() {
    use wasmparser::{Parser, Payload, Validator};
    let p = Project::new("component", SUM);
    p.run(&["target", "add", "wasm32-wasip2"]);
    p.run(&["build", "main.vl", "--target", "wasm32-wasip2", "-O3"]);
    let bytes = p.bytes("main.wasm");
    assert!(Parser::is_component(&bytes));
    Validator::new().validate_all(&bytes).unwrap();
    let mut run = false;
    for payload in Parser::new(0).parse_all(&bytes) {
        if let Payload::ComponentExportSection(s) = payload.unwrap() {
            for export in s {
                run |= export.unwrap().name.0.starts_with("wasi:cli/run@0.2.");
            }
        }
    }
    assert!(run);
}

#[test]
fn no_main_browser_library_retains_external_roots_under_lto() {
    let p = Project::new(
        "library",
        include_str!("../../../examples/stage21/library.vl"),
    );
    p.run(&[
        "build",
        "main.vl",
        "--target",
        "wasm32-browser",
        "-O3",
        "--lto",
        "--emit-web-glue",
    ]);
    let engine = Engine::default();
    let module = Module::new(&engine, &p.bytes("main.wasm")[..]).unwrap();
    assert_eq!(module.imports().count(), 0);
    let mut store = Store::new(&engine, ());
    let i = Linker::<()>::new(&engine)
        .instantiate(&mut store, &module)
        .unwrap()
        .start(&mut store)
        .unwrap();
    assert!(i.get_export(&store, "_start").is_none());
    let fib = i.get_typed_func::<i64, i64>(&store, "fib").unwrap();
    assert_eq!(fib.call(&mut store, 12).unwrap(), 144);
    let f = i
        .get_typed_func::<(f64, f64), f64>(&store, "midpoint")
        .unwrap();
    assert_eq!(f.call(&mut store, (1.5, 4.5)).unwrap(), 3.0);
    p.run(&[
        "build",
        "main.vl",
        "--target",
        "macos-arm64",
        "--lto",
        "--emit-object",
    ]);
    let data = p.bytes("main.o");
    let obj = object::File::parse(&data[..]).unwrap();
    assert!(
        obj.symbols()
            .any(|s| s.is_definition() && s.name() == Ok("_fib"))
    );
}

#[test]
fn target_cfg_switches_are_isolated_in_a_shared_cache() {
    let p = Project::new("objects", TARGETS);
    for (name, ext, format, arch, symbol) in [
        (
            "windows-x86_64",
            "obj",
            BinaryFormat::Coff,
            Architecture::X86_64,
            "windows_entry",
        ),
        (
            "linux-x86_64",
            "o",
            BinaryFormat::Elf,
            Architecture::X86_64,
            "linux_entry",
        ),
        (
            "macos-arm64",
            "o",
            BinaryFormat::MachO,
            Architecture::Aarch64,
            "_macos_entry",
        ),
    ] {
        p.run(&[
            "build",
            "main.vl",
            "--target",
            name,
            "--emit-object",
            "-O3",
            "--lto",
        ]);
        let data = p.bytes(&format!("main.{ext}"));
        let obj = object::File::parse(&data[..]).unwrap();
        assert_eq!((obj.format(), obj.architecture()), (format, arch));
        assert!(
            obj.symbols()
                .any(|s| s.is_definition() && s.is_global() && s.name() == Ok(symbol))
        );
    }
    p.run(&["build", "main.vl", "--target", "wasm32-wasi"]);
    assert_eq!(run_wasi(&p.bytes("main.wasm"), ""), "4\n");
    p.run(&["build", "main.vl", "--target", "wasm32-browser"]);
    let engine = Engine::default();
    let browser = Module::new(&engine, &p.bytes("main.wasm")[..]).unwrap();
    assert!(browser.get_export("browser_entry").is_some());
    assert!(browser.get_export("wasi_entry").is_none());
}

#[test]
fn sysroot_installation_wrong_arch_and_tampering() {
    let p = Project::new("sysroot", TARGETS);
    let list = p.run(&["target", "list"]);
    for name in [
        "windows-x86_64",
        "linux-x86_64",
        "macos-arm64",
        "wasm32-wasi",
    ] {
        assert!(list.contains(name));
    }
    p.run(&["target", "add", "linux-x86_64"]);
    let archive = "sysroot/linux-x86_64/lib/libvelo_rt.a";
    let data = p.bytes(archive);
    assert!(data.starts_with(b"!<arch>\n"));
    assert!(
        p.run(&["target", "list"])
            .lines()
            .any(|s| s.starts_with("linux-x86_64") && s.contains("installed"))
    );
    let bad = p
        .cmd()
        .args(["target", "add", "macos-arm64", "--from", archive])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    let build = [
        "build",
        "main.vl",
        "--target",
        "linux-x86_64",
        "-o",
        "program",
    ];
    p.run(&build);
    let image = p.bytes("program");
    let elf = object::File::parse(&image[..]).unwrap();
    assert_eq!(elf.kind(), object::ObjectKind::Executable);
    assert_ne!(elf.entry(), 0);
    fs::write(p.0.join(archive), b"torn").unwrap();
    p.reject(&build, "checksum");
    assert_eq!(image, p.bytes("program"));
}

#[test]
fn invalid_export_and_unsupported_combinations_are_diagnostics() {
    let p = Project::new(
        "errors",
        "@export(\"same\")\nfn a():\n    return\n@export(\"same\")\nfn b():\n    return\n",
    );
    let args = ["build", "main.vl", "--target", "wasm32-wasi"];
    p.reject(&args, "Duplicate export name");
    fs::write(
        p.0.join("main.vl"),
        "@export(\"bad\")\nfn f[T](x: T) -> T:\n    return x\n",
    )
    .unwrap();
    p.reject(&args, "Invalid export signature");
    fs::write(p.0.join("main.vl"), "fn main():\n    print(42)\n").unwrap();
    p.reject(
        &["build", "main.vl", "--target", "wasm32-wasi", "--emit-asm"],
        "--emit-ir",
    );
    p.reject(
        &[
            "build",
            "main.vl",
            "--target",
            "wasm32-browser",
            "-C",
            "target-cpu=native",
        ],
        "target-cpu=generic",
    );
    p.reject(
        &[
            "build",
            "main.vl",
            "--target",
            "windows-x86_64",
            "--emit-web-glue",
        ],
        "requires a Wasm target",
    );
}

#[test]
fn export_name_and_scalar_abi_are_part_of_the_target_cache_key() {
    let source = "@export(\"before\")\nfn id(x: Int) -> Int:\n    return x\n";
    let p = Project::new("interface", source);
    let args = [
        "build",
        "main.vl",
        "--target",
        "wasm32-browser",
        "--lto",
        "--timings",
    ];
    let engine = Engine::default();
    let build = || {
        p.run(&args);
        Module::new(&engine, &p.bytes("main.wasm")[..]).unwrap()
    };
    let first = build();
    assert!(first.get_export("before").is_some());
    fs::write(p.0.join("main.vl"), source.replace("before", "after")).unwrap();
    let second = build();
    assert!(second.get_export("before").is_none());
    assert!(second.get_export("after").is_some());

    // The identity function has the same body and Velo slot types in both cases.
    fs::write(
        p.0.join("main.vl"),
        source.replace("before", "after").replace("Int", "Float"),
    )
    .unwrap();
    let third = build();
    let mut store = Store::new(&engine, ());
    let app = Linker::<()>::new(&engine)
        .instantiate(&mut store, &third)
        .unwrap()
        .start(&mut store)
        .unwrap();
    let id = app.get_typed_func::<f64, f64>(&store, "after").unwrap();
    assert_eq!(id.call(&mut store, 0.625).unwrap(), 0.625);
    fs::write(p.0.join("main.vl"), source.replace("before", "memory")).unwrap();
    p.reject(&args, "Reserved export name");
}
