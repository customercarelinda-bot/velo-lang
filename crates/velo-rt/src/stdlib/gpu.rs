//! Native GPU ABI shared by the JIT and the static runtime. A handle owns a
//! storage buffer until its Velo owner is destroyed. No graphics API objects
//! are created by programs that never call std.gpu.
use super::*;
use std::sync::{Mutex, OnceLock};

mod buffer;
mod device;
use buffer::{Buffer, Scalar};
use device::Gpu;

#[cfg(test)]
mod tests;

fn gpu() -> Result<&'static Gpu, RtError> {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    GPU.get_or_init(|| crate::protect(Gpu::open).map_err(|e| e.message))
        .as_ref()
        .map_err(|msg| invalid(format!("std.gpu: {msg}")))
}

struct DeviceHandle(&'static Gpu);

fn device(handle: i64) -> Result<&'static Gpu, RtError> {
    Ok(get::<DeviceHandle>(handle)?.0)
}

fn buffer<'a>(handle: i64, kind: i64) -> Result<&'a Buffer, RtError> {
    let b = get::<Buffer>(handle)?;
    if b.kind != Scalar::decode(kind)? {
        return Err(invalid("GpuBuffer element type mismatch"));
    }
    Ok(b)
}

std_exports! {
    fn velo_std_gpu_available() { Ok(i64::from(gpu().is_ok())) }
    fn velo_std_gpu_default() { owned(DeviceHandle(gpu()?)) }
    fn velo_std_gpu_name(handle) { string(device(handle)?.name.clone()) }
    fn velo_std_gpu_sync(handle) {
        device(handle)?.sync()?;
        Ok(0)
    }
    fn velo_std_gpu_from_slice(handle, kind) {
        let kind = Scalar::decode(kind)?;
        let source = get::<Words>(handle)?;
        if source.refs {
            return Err(invalid("GpuBuffer.from_slice requires scalar elements"));
        }
        owned(Buffer::upload(gpu()?, kind, &source.data)?)
    }
    fn velo_std_gpu_len(handle, kind) { Ok(buffer(handle, kind)?.len as i64) }
    fn velo_std_gpu_to_vec(handle, kind) { owned(buffer(handle, kind)?.download(gpu()?)?) }

    // Tuples and list literals are unpacked by the compiler. A host Vec
    // needs a runtime length check and the same trailing unit dimensions.
    fn velo_gpu_grid_dim(handle, axis) {
        let grid = get::<Words>(handle)?;
        if grid.refs || !(1..=3).contains(&grid.data.len()) || !(0..3).contains(&axis) {
            return Err(invalid("dispatch grid requires one to three integer dimensions"));
        }
        Ok(grid.data.get(axis as usize).copied().unwrap_or(1))
    }

    // The compiler borrows the immutable WGSL prefix of a static shader blob
    // and a contiguous array of live buffer handles for this call only.
    fn velo_gpu_dispatch(ptr, len, x, y, z, handles, count) {
        let gpu = gpu()?;
        let grid = gpu.grid([x, y, z])?;
        let len = usize::try_from(len).map_err(|_| invalid("invalid GPU shader length"))?;
        let bytes = unsafe { crate::bytes(ptr as *const u8, len) }?;
        let shader = std::str::from_utf8(bytes).map_err(|_| invalid("invalid GPU shader UTF-8"))?;
        let count = usize::try_from(count).map_err(|_| invalid("invalid GPU binding count"))?;
        if count > gpu.device.limits().max_storage_buffers_per_shader_stage as usize {
            return Err(invalid("kernel exceeds device storage binding limit"));
        }
        let bytes = unsafe { crate::bytes(handles as *const u8, count * 8) }?;
        let buffers = bytes.chunks_exact(8)
            .map(|word| get::<Buffer>(i64::from_ne_bytes(word.try_into().unwrap())))
            .collect::<Result<Vec<_>, _>>()?;
        gpu.dispatch(shader, grid, &buffers)?;
        Ok(0)
    }
}
