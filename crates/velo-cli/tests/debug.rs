//! Verify the CLI modes and the position-sensitive cache using the actual
//! native object bytes, independently of whether a system debugger is present.
use object::{Object, ObjectSection};
use std::{fs, path::PathBuf, process::Command};

#[test]
fn native_modes_refresh_symbols_after_source_moves_and_strip_on_request() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("debug modes {}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let src = include_str!("../../../examples/stage23/debug.vl");
    fs::write(dir.join("demo.vl"), src).unwrap();
    let object = if cfg!(target_env = "msvc") {
        "demo.obj"
    } else {
        "demo.o"
    };
    let build = |args: &[&str], debug: bool| {
        let o = Command::new(env!("CARGO_BIN_EXE_velo"))
            .current_dir(&dir)
            .args(["build", "demo.vl", "--emit-object", "-o", object])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
        let bytes = fs::read(dir.join(object)).unwrap();
        let f = object::File::parse(&bytes[..]).unwrap();
        let section = |name| {
            f.section_by_name(name)
                .map(|s| s.data().unwrap().to_owned())
        };
        let lines = section(".debug_line").or_else(|| section("__debug_line"));
        assert_eq!(lines.is_some(), debug, "{args:?}");
        if cfg!(target_env = "msvc") {
            assert_eq!(section(".debug$S").is_some(), debug);
        }
        lines
    };
    let lines = build(&["-O0"], true);
    assert_eq!(lines, build(&["-O0"], true));
    build(&["-O0", "--no-debug"], false);
    build(&["-O3"], false);
    build(&["-O3", "-g"], true);
    fs::write(dir.join("demo.vl"), format!("\n\n{src}")).unwrap();
    assert_ne!(lines, build(&["-O0"], true));
    fs::remove_dir_all(dir).unwrap();
}
