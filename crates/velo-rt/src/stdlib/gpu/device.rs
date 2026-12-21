//! Native wgpu backend. Device acquisition is lazy and process-wide. Kernels
//! with the same WGSL source share a pipeline across all Velo callers.
use super::*;
use std::collections::HashMap;
use wgpu::{Backends, DeviceType, naga};

pub(super) struct Gpu {
    pub(super) name: String,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pipelines: Mutex<HashMap<String, Kernel>>,
}

struct Kernel {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    bindings: Vec<Binding>,
}

#[derive(Debug)]
struct Binding {
    kind: Scalar,
    read_only: bool,
}

fn backend_choice(name: &str) -> Result<Backends, RtError> {
    match name {
        "" | "auto" => Ok(Backends::VULKAN | Backends::DX12 | Backends::METAL),
        "vulkan" => Ok(Backends::VULKAN),
        "metal" => Ok(Backends::METAL),
        "dx12" => Ok(Backends::DX12),
        "none" => Err(invalid("disabled by VELO_GPU_BACKEND=none")),
        _ => Err(invalid(
            "VELO_GPU_BACKEND must be auto, vulkan, dx12, metal or none",
        )),
    }
}
fn rank(t: DeviceType) -> u8 {
    match t {
        DeviceType::DiscreteGpu => 0,
        DeviceType::IntegratedGpu => 1,
        DeviceType::VirtualGpu => 2,
        DeviceType::Other => 3,
        DeviceType::Cpu => 4,
    }
}

impl Gpu {
    pub(super) fn open() -> Result<Self, RtError> {
        let env = |name: &str| {
            std::env::var(name)
                .unwrap_or_default()
                .trim()
                .to_lowercase()
        };
        let filter = env("VELO_GPU_ADAPTER");
        let backends =
            backend_choice(&env("VELO_GPU_BACKEND"))? & wgpu::Instance::enabled_backend_features();
        if backends.is_empty() {
            return Err(invalid(
                "requested GPU backend unavailable on this platform",
            ));
        }
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let mut choices = instance
            .enumerate_adapters(backends)
            .into_iter()
            .filter(|a| {
                a.get_downlevel_capabilities()
                    .flags
                    .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
            })
            .map(|a| (a.get_info(), a))
            .filter(|(info, _)| match filter.as_str() {
                "software" => info.device_type == DeviceType::Cpu,
                _ => info.name.to_lowercase().contains(&filter),
            })
            .collect::<Vec<_>>();
        choices.sort_by_key(|(info, _)| rank(info.device_type));
        let mut failed = Vec::new();
        for (info, adapter) in choices {
            // Request the supported compute limits explicitly. The default web
            // profile caps workgroups at 256 invocations even on larger GPUs.
            let limits = adapter.limits();
            let required_limits = wgpu::Limits {
                max_storage_buffers_per_shader_stage: limits
                    .max_storage_buffers_per_shader_stage
                    .min(16),
                max_compute_workgroup_storage_size: limits.max_compute_workgroup_storage_size,
                max_compute_invocations_per_workgroup: limits.max_compute_invocations_per_workgroup,
                max_compute_workgroup_size_x: limits.max_compute_workgroup_size_x,
                max_compute_workgroup_size_y: limits.max_compute_workgroup_size_y,
                max_compute_workgroup_size_z: limits.max_compute_workgroup_size_z,
                max_compute_workgroups_per_dimension: limits.max_compute_workgroups_per_dimension,
                ..wgpu::Limits::downlevel_defaults().using_alignment(limits)
            };
            let name = format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type);
            match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("Velo compute"),
                required_limits,
                ..Default::default()
            })) {
                Ok((device, queue)) => {
                    return Ok(Self {
                        name,
                        device,
                        queue,
                        pipelines: Mutex::default(),
                    });
                }
                Err(e) => failed.push(format!("{name}: {e}")),
            }
        }
        let message = if failed.is_empty() {
            format!("no compute adapter matching {filter:?} on {backends:?}")
        } else {
            failed.join("; ")
        };
        Err(invalid(format!(
            "{message}. Use velo build --emit-wgsl to inspect the kernel."
        )))
    }
    pub(super) fn sync(&self) -> Result<(), RtError> {
        self.device
            .poll(wgpu::PollType::Wait)
            .map(|_| ())
            .map_err(|e| invalid(format!("GPU synchronization failed: {e}")))
    }

    pub(super) fn grid(&self, dimensions: [i64; 3]) -> Result<[u32; 3], RtError> {
        let max = self.device.limits().max_compute_workgroups_per_dimension;
        if dimensions.iter().any(|&d| d < 0 || d > i64::from(max)) {
            return Err(invalid(format!(
                "dispatch dimensions must be in 0..={max}, got {dimensions:?}"
            )));
        }
        Ok(dimensions.map(|d| d as u32))
    }

    // Scope wgpu validation errors so they are reported with the user's Velo
    // call stack. Concurrent dispatches are serialized only during encoding.
    fn validate<T>(&self, f: impl FnOnce() -> T) -> Result<T, RtError> {
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = crate::protect(|| Ok(f()));
        if let Some(e) = pollster::block_on(self.device.pop_error_scope()) {
            return Err(invalid(format!(
                "GPU validation failed on {}: {e}",
                self.name
            )));
        }
        result
    }

    pub(super) fn dispatch(
        &self,
        source: &str,
        grid: [u32; 3],
        buffers: &[&Buffer],
    ) -> Result<(), RtError> {
        if grid.contains(&0) {
            return Ok(());
        }
        let mut pipelines = self
            .pipelines
            .lock()
            .map_err(|_| invalid("GPU pipeline cache lock poisoned"))?;
        if !pipelines.contains_key(source) {
            let kernel = Kernel::compile(self, source)?;
            // Limit retained pipelines in a long-running REPL.
            if pipelines.len() >= 128 {
                pipelines.clear();
            }
            pipelines.insert(source.to_owned(), kernel);
        }
        let kernel = &pipelines[source];
        kernel.check(buffers)?;
        self.validate(|| {
            let entries = buffers
                .iter()
                .enumerate()
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding: binding as u32,
                    resource: buffer.storage.as_entire_binding(),
                })
                .collect::<Vec<_>>();
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Velo buffers"),
                layout: &kernel.layout,
                entries: &entries,
            });
            let mut commands = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = commands.begin_compute_pass(&Default::default());
                pass.set_pipeline(&kernel.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(grid[0], grid[1], grid[2]);
            }
            self.queue.submit([commands.finish()]);
        })
    }
}

impl Kernel {
    fn compile(gpu: &Gpu, source: &str) -> Result<Self, RtError> {
        let module =
            naga::front::wgsl::parse_str(source).map_err(|e| invalid(e.emit_to_string(source)))?;
        let bindings = reflect(&module)?;
        let device = &gpu.device;
        let entries = bindings
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage {
                        read_only: b.read_only,
                    },
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(4),
                },
                count: None,
            })
            .collect::<Vec<_>>();
        gpu.validate(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Velo WGSL"),
                source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module)),
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Velo group 0"),
                entries: &entries,
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &[&layout],
                ..Default::default()
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Velo kernel"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
            Self {
                pipeline,
                layout,
                bindings,
            }
        })
    }

    fn check(&self, buffers: &[&Buffer]) -> Result<(), RtError> {
        if buffers.len() != self.bindings.len() {
            return Err(invalid("wrong number of GPU buffers"));
        }
        for (i, (binding, buffer)) in self.bindings.iter().zip(buffers).enumerate() {
            if buffer.len == 0 {
                return Err(invalid(format!(
                    "empty buffer at binding {i} for nonempty dispatch"
                )));
            }
            if buffer.kind != binding.kind {
                return Err(invalid(format!("wrong GPU element kind at binding {i}")));
            }
            for (j, other) in buffers[..i].iter().enumerate() {
                if std::ptr::eq(*other, *buffer)
                    && !(self.bindings[j].read_only && binding.read_only)
                {
                    return Err(invalid(format!(
                        "writable GPU bindings {j} and {i} alias the same buffer"
                    )));
                }
            }
        }
        Ok(())
    }
}

// Preserve declared but unused arguments. A default pipeline layout based
// on the entry point alone is allowed to prune those bindings.
fn reflect(module: &naga::Module) -> Result<Vec<Binding>, RtError> {
    use naga::{AddressSpace, ArraySize, ScalarKind, StorageAccess, TypeInner};
    let mut bindings = Vec::new();
    for (_, g) in module.global_variables.iter() {
        let Some(slot) = g.binding.as_ref() else {
            continue;
        };
        let AddressSpace::Storage { access } = g.space else {
            return Err(invalid("expected storage buffer"));
        };
        let TypeInner::Array {
            base,
            size: ArraySize::Dynamic,
            stride: 4,
        } = module.types[g.ty].inner
        else {
            return Err(invalid("expected scalar array GPU buffer"));
        };
        let TypeInner::Scalar(scalar) = module.types[base].inner else {
            return Err(invalid("expected GPU scalar"));
        };
        let kind = match scalar.kind {
            ScalarKind::Sint => Scalar::Signed,
            ScalarKind::Uint => Scalar::Unsigned,
            ScalarKind::Float => Scalar::Float,
            _ => return Err(invalid("expected i32, u32 or f32")),
        };
        if slot.group != 0 || scalar.width != 4 {
            return Err(invalid("unsupported GPU storage layout"));
        }
        bindings.push((
            slot.binding,
            Binding {
                kind,
                read_only: !access.contains(StorageAccess::STORE),
            },
        ));
    }
    bindings.sort_by_key(|b| b.0);
    bindings
        .into_iter()
        .enumerate()
        .map(|(i, (id, b))| {
            if i as u32 == id {
                Ok(b)
            } else {
                Err(invalid("expected consecutive GPU bindings"))
            }
        })
        .collect()
}

#[test]
fn adapter_preference_and_shader_interface_are_checked_without_a_device() {
    assert!(rank(DeviceType::DiscreteGpu) < rank(DeviceType::IntegratedGpu));
    assert!(rank(DeviceType::IntegratedGpu) < rank(DeviceType::Cpu));
    assert!(backend_choice("none").is_err());
    assert!(backend_choice("bad").is_err());
    let m=naga::front::wgsl::parse_str("@group(0) @binding(1) var<storage,read_write> out:array<u32>;\n@group(0) @binding(0) var<storage, read> src:array<f32>;").unwrap();
    let b = reflect(&m).unwrap();
    assert_eq!(b[0].kind, Scalar::Float);
    assert!(b[0].read_only);
    assert_eq!(b[1].kind, Scalar::Unsigned);
    assert!(!b[1].read_only);
    let bad = naga::front::wgsl::parse_str(
        "@group(0) @binding(0) var<storage,read> src:array<vec3<f32>>;",
    )
    .unwrap();
    assert!(reflect(&bad).is_err());
}
