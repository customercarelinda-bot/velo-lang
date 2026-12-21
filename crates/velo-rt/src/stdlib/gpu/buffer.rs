//! Host scalar slots are 64 bits, device storage elements 32 bits. Explicit
//! conversion keeps the Velo vector representation independent of the GPU ABI.
use super::*;
use wgpu::{BufferDescriptor, BufferUsages as Uses, MapMode};

// Matches the generic display tags carried by Velo IR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scalar {
    Signed,
    Unsigned,
    Float,
}

impl Scalar {
    pub(super) fn decode(tag: i64) -> Result<Self, RtError> {
        match tag {
            0 => Ok(Self::Signed),
            1 => Ok(Self::Unsigned),
            2 => Ok(Self::Float),
            _ => Err(invalid("GpuBuffer requires i32, u32 or f32 elements")),
        }
    }

    fn encode(self, n: i64) -> Result<[u8; 4], RtError> {
        Ok(match self {
            Self::Signed => i32::try_from(n)
                .map_err(|_| invalid("GpuBuffer input outside i32 range"))?
                .to_le_bytes(),
            Self::Unsigned => u32::try_from(n)
                .map_err(|_| invalid("GpuBuffer input outside u32 range"))?
                .to_le_bytes(),
            Self::Float => {
                let value = f64::from_bits(n as u64);
                let small = value as f32;
                if value.is_finite() && small.is_infinite() {
                    return Err(invalid("GpuBuffer input outside f32 range"));
                }
                small.to_le_bytes()
            }
        })
    }

    fn expand(self, word: [u8; 4]) -> i64 {
        match self {
            Self::Signed => i64::from(i32::from_le_bytes(word)),
            Self::Unsigned => i64::from(u32::from_le_bytes(word)),
            Self::Float => f64::from(f32::from_le_bytes(word)).to_bits() as i64,
        }
    }
}

pub(super) struct Buffer {
    pub(super) storage: wgpu::Buffer,
    pub(super) kind: Scalar,
    pub(super) len: usize,
    // A reusable staging allocation. A single map may be outstanding per
    // buffer, even if Velo tasks invoke to_vec() concurrently.
    staging: OnceLock<Mutex<wgpu::Buffer>>,
}

impl Buffer {
    pub(super) fn upload(gpu: &Gpu, kind: Scalar, values: &[i64]) -> Result<Self, RtError> {
        let len = values.len();
        let limits = gpu.device.limits();
        let max = limits
            .max_buffer_size
            .min(u64::from(limits.max_storage_buffer_binding_size));
        if len as u64 > max / 4 {
            return Err(invalid(format!(
                "GpuBuffer exceeds {} storage elements",
                max / 4
            )));
        }
        // Allow round trips of empty vectors. Their physical placeholder is
        // never bound when dispatching nonempty work.
        let storage = gpu.device.create_buffer(&BufferDescriptor {
            label: Some("Velo storage"),
            size: len.max(1) as u64 * 4,
            usage: Uses::STORAGE | Uses::COPY_SRC,
            mapped_at_creation: true,
        });
        {
            let mut map = storage.slice(..).get_mapped_range_mut();
            for (word, &value) in map.chunks_exact_mut(4).zip(values) {
                word.copy_from_slice(&kind.encode(value)?);
            }
        }
        storage.unmap();
        Ok(Self {
            storage,
            kind,
            len,
            staging: OnceLock::new(),
        })
    }

    pub(super) fn download(&self, gpu: &Gpu) -> Result<Words, RtError> {
        let mut data = VeloVec::try_with_capacity(self.len)?;
        if self.len != 0 {
            let staging = self.staging.get_or_init(|| {
                Mutex::new(gpu.device.create_buffer(&BufferDescriptor {
                    label: Some("Velo readback"),
                    size: self.storage.size(),
                    usage: Uses::MAP_READ | Uses::COPY_DST,
                    mapped_at_creation: false,
                }))
            });
            let staging = staging
                .lock()
                .map_err(|_| invalid("GPU readback lock poisoned"))?;
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&self.storage, 0, &staging, 0, self.storage.size());
            gpu.queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let slice = staging.slice(..);
            slice.map_async(MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
            gpu.sync()?;
            rx.recv()
                .map_err(|_| invalid("GPU readback callback lost"))?
                .map_err(|e| invalid(format!("GPU readback failed: {e}")))?;
            {
                let bytes = slice.get_mapped_range();
                for word in bytes.chunks_exact(4) {
                    data.push(self.kind.expand(word.try_into().unwrap()));
                }
            }
            staging.unmap();
        }
        Ok(Words {
            data: data.into(),
            refs: false,
        })
    }
}

#[test]
fn scalar_slots_round_trip_and_refuse_truncation() {
    use Scalar::*;
    for (kind, x) in [
        (Signed, i32::MIN as i64),
        (Signed, i32::MAX as i64),
        (Unsigned, u32::MAX as i64),
        (Float, (-12.125f64).to_bits() as i64),
        (Float, (-0.0f64).to_bits() as i64),
    ] {
        assert_eq!(kind.expand(kind.encode(x).unwrap()), x);
    }
    assert!(Scalar::decode(3).is_err());
    assert!(Unsigned.encode(-1).is_err());
    assert!(Unsigned.encode(i64::from(u32::MAX) + 1).is_err());
    assert!(Signed.encode(i64::from(i32::MAX) + 1).is_err());
    assert!(Float.encode(f64::MAX.to_bits() as i64).is_err());
}
