//! Common vertex layout, separate bind group layouts for writing and
//! sampling the sun depth texture. No pipeline work on 2D-only frames.
use super::{InstanceData, Vertex};
use std::collections::HashMap;
use wgpu::*;

pub(super) const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const WGSL: &str = include_str!("scene.wgsl");

fn bindings(d: &Device, label: &'static str, types: &[BindingType]) -> BindGroupLayout {
    let entries: Vec<_> = types
        .iter()
        .enumerate()
        .map(|(binding, &ty)| BindGroupLayoutEntry {
            binding: binding as u32,
            visibility: match ty {
                BindingType::Buffer { .. } => ShaderStages::VERTEX_FRAGMENT,
                _ => ShaderStages::FRAGMENT,
            },
            ty,
            count: None,
        })
        .collect();
    d.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &entries,
    })
}
const UNIFORM: BindingType = BindingType::Buffer {
    ty: BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Stage {
    Shadow,
    Lit(TextureFormat),
    Sky(TextureFormat),
}

pub(super) struct Pipelines {
    pub frame: BindGroupLayout,
    pub material: BindGroupLayout,
    pub shadow_map: BindGroupLayout,
    base: PipelineLayout,
    lit: PipelineLayout,
    shader: ShaderModule,
    compiled: HashMap<(Stage, bool), RenderPipeline>,
}
impl Pipelines {
    pub fn new(d: &Device) -> Self {
        let frame = bindings(d, "VeloPlay.3D.frame", &[UNIFORM]);
        let material = bindings(
            d,
            "VeloPlay.3D.diffuse",
            &[
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Filtering),
                UNIFORM,
            ],
        );
        let shadow_map = bindings(
            d,
            "VeloPlay.3D.shadow_map",
            &[
                BindingType::Texture {
                    sample_type: TextureSampleType::Depth,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Comparison),
            ],
        );
        let layout = |groups: &[&BindGroupLayout]| {
            d.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("VeloPlay.3D"),
                bind_group_layouts: groups,
                push_constant_ranges: &[],
            })
        };
        let base = layout(&[&frame, &material]);
        let lit = layout(&[&frame, &material, &shadow_map]);
        let shader = d.create_shader_module(ShaderModuleDescriptor {
            label: Some("VeloPlay.3D"),
            source: ShaderSource::Wgsl(WGSL.into()),
        });
        Self {
            frame,
            material,
            shadow_map,
            base,
            lit,
            shader,
            compiled: HashMap::new(),
        }
    }
    pub fn get(&mut self, d: &Device, stage: Stage, mirrored: bool) -> &RenderPipeline {
        let layout = if matches!(stage, Stage::Lit(_)) {
            &self.lit
        } else {
            &self.base
        };
        self.compiled
            .entry((stage, mirrored))
            .or_insert_with(|| compile(d, &self.shader, layout, stage, mirrored))
    }
}
fn compile(
    d: &Device,
    shader: &ShaderModule,
    layout: &PipelineLayout,
    stage: Stage,
    mirrored: bool,
) -> RenderPipeline {
    let (vertex, fragment, target) = match stage {
        Stage::Lit(format) => ("vs_lit", "fs_lit", Some(format)),
        Stage::Sky(format) => ("vs_sky", "fs_sky", Some(format)),
        Stage::Shadow => ("vs_shadow", "fs_shadow", None),
    };
    let targets = target.map(|format| {
        Some(ColorTargetState {
            format,
            blend: None,
            write_mask: ColorWrites::ALL,
        })
    });
    let attributes = [
        VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2],
        },
        VertexBufferLayout {
            array_stride: size_of::<InstanceData>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4,
                        7=>Float32x3,8=>Float32x3,9=>Float32x3,10=>Float32x4,11=>Float32],
        },
    ];
    let sky = matches!(stage, Stage::Sky(_));
    d.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(vertex),
        layout: Some(layout),
        vertex: VertexState {
            module: shader,
            entry_point: Some(vertex),
            buffers: if sky { &[] } else { &attributes },
            compilation_options: Default::default(),
        },
        fragment: Some(FragmentState {
            module: shader,
            entry_point: Some(fragment),
            targets: targets.as_slice(),
            compilation_options: Default::default(),
        }),
        primitive: PrimitiveState {
            // A negative determinant reverses winding in clip space.
            front_face: if mirrored {
                FrontFace::Cw
            } else {
                FrontFace::Ccw
            },
            cull_mode: Some(Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(DepthStencilState {
            format: DEPTH,
            depth_write_enabled: !sky,
            depth_compare: if sky {
                CompareFunction::LessEqual
            } else {
                CompareFunction::Less
            },
            stencil: Default::default(),
            bias: if stage == Stage::Shadow {
                DepthBiasState {
                    constant: 2,
                    slope_scale: 1.5,
                    clamp: 0.,
                }
            } else {
                Default::default()
            },
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

#[cfg(test)]
#[test]
fn scene_wgsl_is_valid_with_downlevel_features() {
    let module =
        naga::front::wgsl::parse_str(WGSL).unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
    assert_eq!(module.entry_points.len(), 6);
}
