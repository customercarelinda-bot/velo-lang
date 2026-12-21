//! Exercise host lowering, artifact publication, execution and cache invalidation.
//! Every offline check runs even if there is no compute adapter.
use object::{Object, ObjectSection, SectionKind};
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);
impl Project {
    fn new(name: &str, src: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("stage22 {name} {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let p = Self(dir.canonicalize().unwrap());
        p.write(src);
        p
    }
    fn write(&self, src: &str) {
        fs::write(self.0.join("main.vl"), src).unwrap();
    }
    fn cli(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_velo"));
        command
            .current_dir(&self.0)
            .args(["--color", "never", "--lang", "en"]);
        command
    }
    fn offline(&self, args: &[&str]) -> String {
        ok(self.cli().env("VELO_GPU_BACKEND", "none").args(args))
    }
    fn reject(&self, needle: &str) {
        let out = self.cli().args(["check", "main.vl"]).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && err.contains(needle)
                && err.contains("main.vl:")
                && err.contains('~'),
            "{err}"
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

fn ok(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?} {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

const SCALE: &str = "@kernel(workgroup = [4, 1, 1])
fn scale(mut a: Buffer[f32]):
    let i = gpu.global_id().x
    if i < a.len():
        a[i] = a[i] * 2.0
";

#[test]
fn standalone_kernels_emit_both_formats_without_an_adapter_or_entry() {
    let p = Project::new(
        "offline",
        &format!("{SCALE}\n{}", SCALE.replace("scale", "other")),
    );
    p.offline(&[
        "build",
        "main.vl",
        "--emit-wgsl",
        "--emit-spirv",
        "-o",
        "shaders/out",
    ]);
    for name in ["scale", "other"] {
        let wgsl = String::from_utf8(p.bytes(&format!("shaders/out.{name}.wgsl"))).unwrap();
        assert!(wgsl.contains("@compute") && wgsl.contains("@workgroup_size(4, 1, 1)"));
        let binary = p.bytes(&format!("shaders/out.{name}.spv"));
        assert!(binary.starts_with(&0x0723_0203_u32.to_le_bytes()) && binary.len() % 4 == 0);
    }
    assert!(!p.0.join("shaders/out.exe").exists());
    assert!(
        p.offline(&["check", "main.vl", "--ir"])
            .contains("Device IR scale")
    );
    p.write(include_str!("../../../examples/gpu_matmul.vl"));
    let check = p.offline(&["check", "main.vl", "--sema"]);
    assert!(check.contains("@kernel matmul") && check.contains("@kernel vector_add"));
}

#[test]
fn host_checks_grid_buffer_types_modes_and_aliases() {
    let p = Project::new("host", "");
    for (stmt, err) in [
        ("scale(buf)", "Cannot call a kernel"),
        ("scale.dispatch(1.5, buf)", "Invalid dispatch grid"),
        ("scale.dispatch((1,2,3,4), buf)", "Invalid dispatch grid"),
        ("scale.dispatch(1)", "Expected grid"),
        (
            "scale.dispatch(1, GpuBuffer.from_slice([3]))",
            "Type mismatch",
        ),
        (
            "let bad = GpuBuffer.from_slice([true])",
            "Invalid GPU buffer element",
        ),
        ("copy.dispatch(1, buf, buf)", "Aliased writable GPU buffer"),
    ] {
        p.write(&format!("from std.gpu import GpuBuffer\n{SCALE}\n@kernel\nfn copy(src: Buffer[f32], mut dst: Buffer[f32]):\n    dst[0] = src[0]\nfn main():\n    let buf = GpuBuffer.from_slice([2.0])\n    {stmt}\n"));
        p.reject(err);
    }
    p.write("@kernel\nfn k():\n    if gpu.global_id().x > 0:\n        gpu.barrier()\n");
    p.reject("non-uniform");
}

#[test]
fn jit_and_cached_aot_embed_matching_readonly_shaders_after_body_edits() {
    let src = format!(
        "from std.gpu import GpuBuffer, Buffer, available\n{SCALE}
fn main():
    if not available():
        print(\"offline\")
        return
    let buf: Buffer[f32] = GpuBuffer[f32].from_slice([1.0, 2.0, 3.0])
    let grid = (1, 1, 1)
    scale.dispatch(grid, buf)
    let groups = [1, 1]
    scale.dispatch(groups, buf)
    let result = buf.to_vec()
    print(result[2])
"
    );
    let p = Project::new("cache", &src);
    assert_eq!(p.offline(&["run", "main.vl"]), "offline");
    let exe = p.0.join(format!("native{}", std::env::consts::EXE_SUFFIX));
    let mut previous = Vec::new();
    for (factor, expected) in [("2.0", 12.0), ("3.0", 27.0)] {
        p.write(&src.replace("* 2.0", &format!("* {factor}")));
        let jit = ok(p.cli().args(["run", "main.vl", "-O2"]));
        p.offline(&[
            "build",
            "main.vl",
            "--emit-wgsl",
            "--emit-spirv",
            "--timings",
            "-O3",
            "-o",
            "native",
        ]);
        let result = ok(Command::new(&exe).current_dir(&p.0));
        assert_eq!(result, jit);
        if result != "offline" {
            assert_eq!(result.parse::<f64>().unwrap(), expected);
        }
        let mut bytes = p.bytes("native.wgsl");
        bytes.extend(p.bytes("native.spv"));
        assert_ne!(bytes, previous);
        let object = p.bytes(if cfg!(target_env = "msvc") {
            "native.obj"
        } else {
            "native.o"
        });
        let obj = object::File::parse(&object[..]).unwrap();
        let contains = |data: &[u8]| data.windows(bytes.len()).any(|s| s == bytes);
        assert!(obj.sections().any(|s| matches!(
            s.kind(),
            SectionKind::ReadOnlyData | SectionKind::ReadOnlyString
        ) && contains(s.data().unwrap())));
        assert!(contains(&fs::read(&exe).unwrap()));
        previous = bytes;
    }
    p.write(
        &src.replace("Buffer[f32]):", "Buffer[i32]):")
            .replace("* 2.0", "* 2"),
    );
    p.reject("Type mismatch");
}
