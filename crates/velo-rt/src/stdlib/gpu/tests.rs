use super::*;

fn adapter() -> Option<&'static Gpu> {
    match gpu() {
        Ok(gpu) => {
            eprintln!("Velo test adapter: {}", gpu.name);
            Some(gpu)
        }
        Err(e) => {
            eprintln!("GPU execution unavailable: {}", e.message);
            None
        }
    }
}

#[test]
fn dispatch_abi_and_integer_readback() {
    assert_eq!(standard_arity("velo_gpu_dispatch"), Some(7));
    assert_eq!(standard_arity("velo_std_gpu_from_slice"), Some(2));
    assert_eq!(standard_arity("velo_std_gpu_len"), Some(2));
    assert_eq!(standard_arity("velo_std_gpu_to_vec"), Some(2));
    let Some(gpu) = adapter() else {
        assert_eq!(unsafe { velo_std_gpu_available() }, 0);
        return;
    };
    let source = "
        @group(0) @binding(0) var<storage, read_write> data: array<i32>;
        @compute @workgroup_size(2)
        fn main(@builtin(global_invocation_id) id: vec3<u32>) {
            data[id.x] += i32(id.x);
        }";
    let input = words(vec![-100, 1, 2, 3], false).unwrap();
    unsafe {
        assert_eq!(velo_std_gpu_available(), 1);
        let device = velo_std_gpu_default();
        let name = velo_std_gpu_name(device);
        assert_eq!(text(name).unwrap(), gpu.name);
        release(name);
        let values = velo_std_gpu_from_slice(input, 0);
        release(input);
        assert_eq!(velo_std_gpu_len(values, 0), 4);
        let bindings = [values];
        for iteration in 1..=2 {
            velo_gpu_dispatch(
                source.as_ptr() as i64,
                source.len() as i64,
                2,
                1,
                1,
                bindings.as_ptr() as i64,
                bindings.len() as i64,
            );
            let output = velo_std_gpu_to_vec(values, 0);
            let n = 1 + iteration;
            assert_eq!(items(output).unwrap(), [-100, n, n * 2, n * 3]);
            release(output);
        }
        velo_std_gpu_sync(device);
        release(values);
        release(device);
    }
}

#[test]
fn f32_vector_add_and_binding_validation() {
    let Some(gpu) = adapter() else {
        return;
    };
    let source = "
        @group(0) @binding(0) var<storage, read> input_a: array<f32>;
        @group(0) @binding(1) var<storage, read> input_b: array<f32>;
        @group(0) @binding(2) var<storage, read_write> output: array<f32>;
        @compute @workgroup_size(2)
        fn main(@builtin(global_invocation_id) id: vec3<u32>) {
            output[id.x] = input_a[id.x] + input_b[id.x];
        }";
    let grid = gpu.grid([2, 1, 1]).unwrap();
    assert!(gpu.grid([-1, 1, 1]).is_err());
    assert!(gpu.grid([1, i64::MAX, 1]).is_err());
    let bits = |x: f64| x.to_bits() as i64;
    let a = Buffer::upload(gpu, Scalar::Float, &[0.125, -3., 4., 0.5].map(bits)).unwrap();
    let b = Buffer::upload(gpu, Scalar::Float, &[0.25, 6., -2., 1.].map(bits)).unwrap();
    let c = Buffer::upload(gpu, Scalar::Float, &[0; 4]).unwrap();
    let other = Buffer::upload(gpu, Scalar::Unsigned, &[i64::from(u32::MAX); 4]).unwrap();
    let empty = Buffer::upload(gpu, Scalar::Float, &[]).unwrap();
    assert!(empty.download(gpu).unwrap().data.is_empty());
    assert_eq!(other.download(gpu).unwrap().data[0], i64::from(u32::MAX));
    gpu.dispatch(source, grid, &[&a, &b, &c]).unwrap();
    assert_eq!(
        &c.download(gpu).unwrap().data[..],
        &[0.375, 3., 2., 1.5].map(bits)
    );
    gpu.dispatch(source, grid, &[&a, &a, &c]).unwrap();
    assert_eq!(
        &c.download(gpu).unwrap().data[..],
        &[0.25, -6., 8., 1.].map(bits)
    );
    assert!(gpu.dispatch(source, grid, &[&a, &b, &b]).is_err());
    assert!(gpu.dispatch(source, grid, &[&a, &b, &other]).is_err());
    assert!(gpu.dispatch(source, grid, &[&a, &b, &empty]).is_err());
    assert!(gpu.dispatch(source, grid, &[&a, &b]).is_err());
    assert!(gpu.dispatch("not a kernel", grid, &[]).is_err());
}

#[test]
fn unused_binding_stays_in_place_and_workgroup_memory_is_visible() {
    let Some(gpu) = adapter() else { return };
    let source = "
        @group(0) @binding(0) var<storage, read> unused_values: array<i32>;
        @group(0) @binding(1) var<storage, read_write> output: array<u32>;
        var<workgroup> scratch: array<u32, 4>;
        @compute @workgroup_size(2, 2, 1)
        fn main(@builtin(local_invocation_index) lane: u32) {
            scratch[lane] = output[lane];
            workgroupBarrier();
            output[lane] = scratch[3u - lane];
        }";
    let unused = Buffer::upload(gpu, Scalar::Signed, &[-1]).unwrap();
    let values = Buffer::upload(gpu, Scalar::Unsigned, &[1, 2, 3, 4]).unwrap();
    gpu.dispatch(source, [1, 1, 1], &[&unused, &values])
        .unwrap();
    assert_eq!(&values.download(gpu).unwrap().data[..], &[4, 3, 2, 1]);
    assert_eq!(&unused.download(gpu).unwrap().data[..], &[-1]);
}
