//! Device safety is a semantic check, so negative cases must parse successfully.
use velo_gpu::Scalar;
use velo_sema::{Analysis, analyze};

fn check(src: &str) -> Analysis {
    let module = velo_parser::parse(src).unwrap_or_else(|e| panic!("parse {e:?}\n{src}"));
    analyze(&module)
}
fn ok(src: &str) -> Analysis {
    let result = check(src);
    assert!(
        result.diagnostics.is_empty(),
        "{:?}\n{src}",
        result.diagnostics
    );
    assert_eq!(result.kernels.len(), 1);
    result
}
fn reject<'a>(src: &'a str, expected: &str) -> &'a str {
    let result = check(src);
    let diag = result
        .diagnostics
        .iter()
        .find(|d| d.message.contains(expected))
        .unwrap_or_else(|| panic!("expected {expected}, got {:?}\n{src}", result.diagnostics));
    assert!(result.kernels.is_empty());
    assert!(
        diag.help.contains(" / ") && diag.message.contains(" / "),
        "{diag:?}"
    );
    src.get(diag.span.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| panic!("{diag:?}"))
}
fn kernel(body: &str) -> String {
    let lines = body
        .lines()
        .map(|l| format!("    {l}\n"))
        .collect::<String>();
    format!("@kernel\nfn run(a: Buffer[u32]):\n{lines}")
}

#[test]
fn group_dimensions_and_storage_bindings_are_portable() {
    let a = ok(&kernel("return"));
    assert_eq!(a.kernels["run"].ir.workgroup, [64, 1, 1]);
    for dims in ["0, 1, 1", "16, 16, 2", "1, 1, 65", "4294967295, 1, 1"] {
        reject(
            &format!("@kernel(workgroup = [{dims}])\nfn r(a: Buffer[u32]):\n    return\n"),
            "workgroup dimensions",
        );
    }
    let params = (0..9)
        .map(|i| format!("a{i}: Buffer[f32]"))
        .collect::<Vec<_>>()
        .join(", ");
    reject(
        &format!("@kernel\nfn r({params}):\n    return\n"),
        "Too many GPU storage buffers",
    );
}

#[test]
fn signed_literals_follow_operand_and_range_types() {
    let a = ok("@kernel
fn scale(a: Buffer[f32]):
    var acc = 0.0
    let i = gpu.global_id().x
    for k in -2..=2:
        acc = acc + f32(k)
    let signed = 2 + -1
    a[i] = -2 * a[i] + acc + f32(signed)
");
    let locals = &a.kernels["scale"].ir.locals;
    for name in ["signed", "k"] {
        assert_eq!(
            locals.iter().find(|x| x.name == name).unwrap().ty.scalar,
            Scalar::I32
        );
    }
}

#[test]
fn tile_lowers_shared_storage_and_infers_writes() {
    let a = ok("@kernel(workgroup = [16, 16, 1])
fn tile(a: std.gpu.Buffer[f32], out: gpu.GpuBuffer[f32]):
    let lane = gpu.local_id()
    let gid = gpu.global_id()
    let tile = gpu.shared[f32](16 * 16)
    let i = lane.y * 16 + lane.x
    tile[i] = a[gid.x]
    gpu.barrier()
    var acc = 0.0
    for k in 0..16:
        acc = acc + tile[k + lane.y * 16]
    out[gid.x] = acc
");
    let k = &a.kernels["tile"];
    assert_eq!(k.ir.workgroup, [16, 16, 1]);
    assert_eq!(k.ir.shared[0].len, 256);
    assert!(!k.ir.buffers[0].writable);
    assert!(k.ir.buffers[1].writable);
    assert_eq!(k.ir.locals[0].ty.scalar, Scalar::U32);
    assert_eq!(k.ir.locals[0].ty.lanes, 3);
    assert!(k.shader.wgsl.contains("workgroupBarrier"));
    assert_eq!(k.shader.spirv[0], 0x0723_0203);
}

#[test]
fn vectors_swizzles_comparisons_and_numeric_conversions() {
    ok("@kernel
fn vectors(mut out: Buffer[i32]):
    let i = gpu.global_id(0)
    let a = vec2[f32](f32(i), 5.5)
    let b = vec3(a.yx, 1.0)
    let c = vec4(b, b[0]) + 2 * vec4(3.0)
    let d = vec4[i32](c.abgr)
    let mask = (d > 1) and (d < 100)
    if mask.x and i < out.len():
        out[i] = d.y - i32(c.z)
");
}

#[test]
fn mixed_loops_and_workgroup_uniform_control() {
    ok(&kernel(
        "let i = gpu.global_id().x
if i < a.len():
    a[i] = i
gpu.barrier()
var k = 0
while k < 3:
    k = k + 1
    if k == 1:
        continue
    if gpu.workgroup_id().x < gpu.num_workgroups().x:
        gpu.barrier()
loop:
    if gpu.local_index() > 0:
        break
    break
gpu.barrier()",
    ));
}

#[test]
fn variable_aliases_are_disallowed_and_storage_modes_checked() {
    reject(
        "@kernel\nfn r(ref a: Buffer[u32]):\n    a[0] = 0\n",
        "read-only",
    );
    reject(
        "@kernel\nfn r(a: ref Buffer[u32]):\n    a[0] = 0\n",
        "read-only",
    );
    reject(&kernel("let b = a"), "cannot be copied");
    reject(&kernel("let b = 2\nb = 3"), "Immutable");
    reject(&kernel("let b = 1\nlet b = 2"), "Duplicate");
    reject(
        &kernel("if true:\n    let b = 2\na[0] = b"),
        "Unknown GPU variable",
    );
    reject(&kernel("let x = move a"), "moves");
}

#[test]
fn heap_arc_recursion_io_and_unknown_calls_are_rejected() {
    for body in [
        "let x = [1, 2]",
        "let s = \"managed\"",
        "let x = Vec.new()",
        "a.push(42)",
        "let y = [x for x in 0..9]",
    ] {
        reject(&kernel(body), "Dynamic allocation");
    }
    for body in ["print(4)", "std.io.println(1)", "let x = read_line()"] {
        reject(&kernel(body), "System I/O");
    }
    assert_eq!(reject(&kernel("run(a)"), "recursion"), "run");
    assert_eq!(
        reject(&kernel("let x = cpu_call(1)"), "Host calls"),
        "cpu_call"
    );
    reject(&kernel("let x = global_state"), "Unknown GPU variable");
}
#[test]
fn parameter_and_local_types_restricted_to_device_widths() {
    for ty in [
        "Vec[f32]",
        "Buffer[bool]",
        "Buffer[i64]",
        "Buffer[vec3]",
        "str",
        "Other.Buffer[f32]",
    ] {
        reject(
            &format!("@kernel\nfn r(a: {ty}):\n    return\n"),
            "buffer parameter",
        );
    }
    reject(
        "@kernel\nfn r(a: Buffer[u32]) -> u32:\n    return 0\n",
        "signature",
    );
    reject(&kernel("let v: i64 = 3"), "Unsupported GPU type");
    reject(&kernel("a[0] = 3.2"), "type mismatch");
    reject(&kernel("a[0] = -1"), "integer literal");
    reject(&kernel("let v: i32 = 2147483648"), "integer literal");
    reject(&kernel("let v = 4294967296"), "integer literal");
    reject(&kernel("let v = 1e40"), "floating-point literal");
    reject(&kernel("let v = gpu.global_id().w"), "swizzle");
    reject(
        &kernel("let v = vec2(1.0, 2.0, 3.0)"),
        "intrinsic arguments",
    );
    reject(&kernel("let v = gpu.local_id()[3]"), "component index");
}

#[test]
fn only_bounded_shared_arrays_and_integer_indices() {
    for size in ["0", "a.len()", "gpu.local_index()", "1 / 0"] {
        reject(
            &kernel(&format!("let cache = gpu.shared[f32]({size})")),
            "workgroup array",
        );
    }
    reject(
        &kernel("if true:\n    let x = gpu.shared[i32](1)"),
        "workgroup array",
    );
    reject(
        &kernel("let a1 = gpu.shared[vec3](1024)\nlet a2 = gpu.shared[u32](1)"),
        "16 KiB",
    );
    reject(
        &kernel("let cache = gpu.shared[u32](8)\ncache[4 * 2] = 1"),
        "index out of bounds",
    );
    reject(&kernel("a[-1] = 0"), "index out of bounds");
    reject(&kernel("a[2 - 5] = 0"), "index out of bounds");
    reject(&kernel("a[1.5] = 0"), "index must be an integer");
}

#[test]
fn invalid_control_flow_and_intrinsic_usage() {
    for cmd in ["break", "continue"] {
        reject(&kernel(cmd), "outside a loop");
    }
    reject(&kernel("return 1"), "cannot return a value");
    reject(&kernel("for x in a:\n    a[0] = x"), "integer range");
    reject(&kernel("gpu.barrier(1)"), "takes no arguments");
    reject(&kernel("let x = gpu.barrier()"), "barrier is a statement");
    reject(&kernel("if 42:\n    return"), "type mismatch");
}

#[test]
fn barrier_uniformity_tracks_assignments_early_exits_and_loop_backedges() {
    for body in [
        "if gpu.local_index() != 0:\n    gpu.barrier()",
        "if gpu.global_id().x > 2:\n    return\ngpu.barrier()",
        "if a[0] > 0:\n    gpu.barrier()",
        "var n = 0\nif gpu.local_id().x > 0:\n    n = 3\nif n > 0:\n    gpu.barrier()",
        "for k in 0..gpu.local_index():\n    gpu.barrier()",
        "for k in 0..5:\n    gpu.barrier()\n    if gpu.local_index() == 3:\n        break",
        "loop:\n    if gpu.local_index() == 1:\n        continue\n    gpu.barrier()",
        "var x = 0\nwhile x < 4:\n    gpu.barrier()\n    x = gpu.global_id().x",
    ] {
        let src = kernel(body);
        assert_eq!(reject(&src, "non-uniform"), "gpu.barrier()");
    }
}

#[test]
fn barrier_diagnostics_map_to_the_offending_branch() {
    let src = kernel(
        "gpu.barrier()\nif gpu.local_index() != 0:\n    a[0] = 1\nelif gpu.local_index() == 0:\n    gpu.barrier()\ngpu.barrier()",
    );
    let a = check(&src);
    assert_eq!(a.diagnostics.len(), 1, "{:?}", a.diagnostics);
    assert_eq!(
        a.diagnostics[0].span.start,
        src.match_indices("gpu.barrier()").nth(1).unwrap().0
    );
}
