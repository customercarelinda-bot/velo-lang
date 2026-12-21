use object::{
    Architecture, BinaryFormat, Object, ObjectKind, ObjectSection, ObjectSegment, ObjectSymbol,
};
use std::{collections::BTreeMap, fs, path::PathBuf};
use velo_codegen::*;
use velo_ir::OptLevel;

const SOURCE: &str = r#"fn plus(x: Int, y: Int) -> Int:
    return x + y
fn main():
    let xs = [17, 24]
    xs.push(1)
    print("hello")
    print(plus(xs[0], xs[1]) + xs[2])
    print(-42)
    print(true)
"#;
const T: NativeTarget = NativeTarget::LinuxX86_64;

fn object_for(target: NativeTarget, library: bool) -> Vec<u8> {
    let m = velo_parser::parse(SOURCE).unwrap();
    let checked = velo_sema::analyze(&m);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let mut p = velo_ir::lower_program(&checked).unwrap();
    p.functions.get_mut("plus").unwrap().hints.exported = true;
    if library {
        p.functions.remove("main");
    }
    velo_opt::optimize(&mut p, OptLevel::O3).unwrap();
    let exports = BTreeMap::from([("plus".to_owned(), "sum42".to_owned())]);
    let mut listings = Listings::new(true, true);
    let frames = BTreeMap::from([(
        "plus".to_owned(),
        velo_rt::Frame {
            function: "plus".into(),
            file: "test.vl".into(),
            line: 1,
            column: 1,
        },
    )]);
    let bytes = emit_target_object(
        &p,
        OptLevel::O3,
        target,
        &exports,
        &frames,
        &mut listings,
        TargetCpu::Generic,
    )
    .unwrap();
    assert_eq!(listings.files().count(), 2);
    validate_target_object(target, &bytes, &exports).unwrap();
    assert!(
        validate_target_object(
            target,
            &bytes,
            &BTreeMap::from([("plus".into(), "missing".into())])
        )
        .is_err()
    );
    bytes
}
#[test]
fn named_exports_and_correct_abi_for_every_target() {
    for (target, arch, format, prefix) in [
        (
            NativeTarget::WindowsX86_64,
            Architecture::X86_64,
            BinaryFormat::Coff,
            "",
        ),
        (
            NativeTarget::LinuxX86_64,
            Architecture::X86_64,
            BinaryFormat::Elf,
            "",
        ),
        (
            NativeTarget::MacosArm64,
            Architecture::Aarch64,
            BinaryFormat::MachO,
            "_",
        ),
    ] {
        for library in [false, true] {
            let bytes = object_for(target, library);
            let file = object::File::parse(bytes.as_slice()).unwrap();
            assert_eq!(
                (file.architecture(), file.format(), file.kind()),
                (arch, format, ObjectKind::Relocatable)
            );
            let has = |name: &str| {
                file.symbols().any(|s| {
                    s.is_definition()
                        && s.is_global()
                        && s.name() == Ok(format!("{prefix}{name}").as_str())
                })
            };
            assert_eq!(has("velo_main"), !library);
            assert!(has("sum42"));
            assert!(file.sections().any(|s| s.relocations().count() > 0));
            assert!(validate_target_binary(target, &bytes).is_err());
            for other in NativeTarget::ALL {
                if other != target {
                    assert!(validate_target_object(other, &bytes, &BTreeMap::new()).is_err());
                }
            }
        }
    }
}

#[test]
fn each_archive_has_a_target_specific_runtime_index() {
    for target in NativeTarget::ALL {
        let lib = compact_runtime_archive(target).unwrap();
        validate_target_archive(target, &lib).unwrap();
        let ar = object::read::archive::ArchiveFile::parse(&*lib).unwrap();
        assert!(
            ar.symbols()
                .unwrap()
                .unwrap()
                .any(|name| name.unwrap().name().ends_with(b"velo_print_word"))
        );
        for other in NativeTarget::ALL {
            if other != target {
                assert!(validate_target_archive(other, &lib).is_err());
            }
        }
    }
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let p = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("velo-cross-{}-{name}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn self_contained_linux_elf_with_real_relocations_and_no_interpreter() {
    let scratch = Scratch::new("linux");
    let out = scratch.0.join("test");
    let obj = object_for(T, false);
    link_target(T, &obj, None, &out).unwrap();
    let bytes = fs::read(&out).unwrap();
    validate_target_binary(T, &bytes).unwrap();
    let file = object::File::parse(bytes.as_slice()).unwrap();
    assert_eq!(file.kind(), ObjectKind::Executable);
    assert_eq!(
        file.entry(),
        file.symbol_by_name("_start").unwrap().address()
    );
    assert!(file.symbol_by_name("sum42").is_some());
    assert!(file.symbols().all(|s| !s.is_undefined()));
    assert!(file.section_by_name(".interp").is_none());
    for segment in file.segments() {
        let object::SegmentFlags::Elf { p_flags } = segment.flags() else {
            unreachable!()
        };
        assert_ne!(p_flags & 3, 3);
    }
    let bad = scratch.0.join("bad.a");
    fs::write(&bad, b"malformed").unwrap();
    assert!(link_target(T, &obj, Some(&bad), &out).is_err());
    assert_eq!(fs::read(&out).unwrap(), bytes);
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    run(&out);
}

#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "windows", target_env = "msvc", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
fn run(out: &std::path::Path) {
    let result = std::process::Command::new(out).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8(result.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        "hello\n42\n-42\ntrue\n"
    );
}

#[cfg(any(
    all(target_os = "windows", target_env = "msvc", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn full_and_compact_native_sysroots_produce_executables() {
    let host = NativeTarget::ALL.into_iter().find(|t| t.is_host()).unwrap();
    let scratch = Scratch::new("host");
    let out = scratch
        .0
        .join(format!("test{}", std::env::consts::EXE_SUFFIX));
    let obj = object_for(host, false);
    link_target(host, &obj, None, &out).unwrap();
    run(&out);
    let archive = scratch.0.join(host.archive_name());
    fs::write(&archive, compact_runtime_archive(host).unwrap()).unwrap();
    link_target(host, &obj, Some(&archive), &out).unwrap();
    run(&out);
}

#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "windows", target_env = "msvc", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn compact_scanner_reads_across_chunk_boundaries() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    use velo_ir::{BasicBlock, Function, Inst, Op, Program, Ret, Term};
    let host = NativeTarget::ALL.into_iter().find(|t| t.is_host()).unwrap();
    let scratch = Scratch::new("stdin");
    let out = scratch
        .0
        .join(format!("test{}", std::env::consts::EXE_SUFFIX));
    let code = [
        Op::Runtime("velo_std_scanner_stdin".into(), vec![], Ret::I64),
        Op::Runtime("velo_std_scanner_int".into(), vec![0], Ret::I64),
        Op::Const(0),
        Op::Runtime("velo_print_word".into(), vec![1, 2], Ret::I32),
        Op::Runtime("velo_std_scanner_uint".into(), vec![0], Ret::I64),
        Op::Const(1),
        Op::Runtime("velo_print_word".into(), vec![4, 5], Ret::I32),
        Op::Release(0),
    ];
    let block = BasicBlock {
        cold: false,
        params: vec![],
        insts: (0..).zip(code).map(|(id, op)| Inst { id, op }).collect(),
        term: Term::Return(2),
    };
    let main = Function {
        blocks: vec![block],
        next_value: 8,
        ..Default::default()
    };
    let p = Program {
        functions: BTreeMap::from([("main".into(), main)]),
    };
    let bytes = emit_target_object(
        &p,
        OptLevel::O2,
        host,
        &BTreeMap::new(),
        &SourceMap::new(),
        &mut Listings::default(),
        TargetCpu::Generic,
    )
    .unwrap();
    let archive = scratch.0.join(host.archive_name());
    fs::write(&archive, compact_runtime_archive(host).unwrap()).unwrap();
    link_target(host, &bytes, Some(&archive), &out).unwrap();
    let mut proc = Command::new(&out)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = format!("{}{} +{}", " ".repeat(65535), i64::MIN, u64::MAX);
    proc.stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let result = proc.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8(result.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        format!("{}\n{}\n", i64::MIN, u64::MAX)
    );
}
