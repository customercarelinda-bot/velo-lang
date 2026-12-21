//! Forward renderer with a directional shadow map and a sky pass at far depth.
//! Mesh buffers and materials live for the window. Only frame constants and
//! instance transforms are uploaded again on subsequent frames.
mod pipeline;
use super::{
    Camera, Scene,
    mesh::{Mesh, Vertex},
};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3};
use pipeline::{DEPTH, Pipelines, Stage};
use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    *,
};

const SHADOW_SIZE: u32 = 1024;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    view_projection: [[f32; 4]; 4],
    unproject: [[f32; 4]; 4],
    light_projection: [[f32; 4]; 4],
    eye: [f32; 4],
    sun_shadows: [f32; 4],
    sunlight: [f32; 4],
    ambient: [f32; 4],
    fog_density: [f32; 4],
    top_panorama: [f32; 4],
    bottom: [f32; 4],
    points: [[[f32; 4]; 2]; 8],
}

fn shadow_projection(camera: &Camera, sun: Vec3) -> Mat4 {
    let up = if sun.y.abs() > 0.98 { Vec3::Z } else { Vec3::Y };
    let axis = Mat4::look_to_rh(Vec3::ZERO, sun, up);
    // Stabilize this single near-field cascade by snapping the light-space
    // center to an integral texel. Keep room for casters behind the eye.
    let r = (camera.far * 0.35).clamp(10., 36.);
    let aim = camera.eye + (camera.target - camera.eye).normalize() * (r * 0.55);
    let pitch = 2. * r / SHADOW_SIZE as f32;
    let center = (axis.transform_point3(aim) / pitch).round() * pitch;
    Mat4::orthographic_rh(-r, r, -r, r, -3. * r, 3. * r) * Mat4::from_translation(-center) * axis
}
impl Frame {
    fn new(s: &Scene, camera: Camera, aspect: f32) -> Result<Self, String> {
        let projection = camera.view_projection(aspect);
        // Translation-free view keeps the panorama stationary during movement.
        let rotation = Camera {
            target: camera.target - camera.eye,
            eye: Vec3::ZERO,
            ..camera
        };
        let unproject = rotation.view_projection(aspect).inverse();
        let sun = s.sun.normalize_or(Vec3::NEG_Y);
        let light = shadow_projection(&camera, sun);
        if !projection.is_finite() || !unproject.is_finite() || !light.is_finite() {
            return Err("invalid 3D camera matrix".into());
        }
        let mut points = [[[0.; 4]; 2]; 8];
        for (p, light) in points.iter_mut().zip(&s.lights) {
            *p = [
                light.position.extend(light.range).to_array(),
                light.color.extend(0.).to_array(),
            ];
        }
        Ok(Self {
            view_projection: projection.to_cols_array_2d(),
            unproject: unproject.to_cols_array_2d(),
            light_projection: light.to_cols_array_2d(),
            eye: camera.eye.extend(1.).to_array(),
            sun_shadows: sun.extend(s.shadows as u8 as f32).to_array(),
            sunlight: s.sun_color.extend(0.).to_array(),
            ambient: s.ambient.extend(0.).to_array(),
            fog_density: s.fog.extend(s.density).to_array(),
            top_panorama: s.sky_top.extend(s.sky.is_some() as u8 as f32).to_array(),
            bottom: s.sky_bottom.extend(0.).to_array(),
            points,
        })
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceData {
    transform: [[f32; 4]; 4],
    normal: [[f32; 3]; 3],
    tint: [f32; 4],
    grid: f32,
}
struct Batch {
    mesh: usize,
    mirrored: bool,
    range: std::ops::Range<u32>,
}
struct Part {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
    material: BindGroup,
}
fn extent([width, height]: [u32; 2]) -> Extent3d {
    Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
fn depth(d: &Device, size: [u32; 2], shadow: bool) -> TextureView {
    let mut usage = TextureUsages::RENDER_ATTACHMENT;
    if shadow {
        usage |= TextureUsages::TEXTURE_BINDING;
    }
    d.create_texture(&TextureDescriptor {
        label: Some(if shadow {
            "VeloPlay.shadow"
        } else {
            "VeloPlay.depth"
        }),
        size: extent(size),
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: DEPTH,
        usage,
        view_formats: &[],
    })
    .create_view(&Default::default())
}
fn upload(d: &Device, q: &Queue, size: [u32; 2], data: &[u8]) -> Result<TextureView, String> {
    if size
        .iter()
        .any(|&n| n == 0 || n > d.limits().max_texture_dimension_2d)
    {
        return Err("3D texture exceeds GPU dimensions".into());
    }
    let tex = d.create_texture(&TextureDescriptor {
        label: Some("VeloPlay.diffuse"),
        size: extent(size),
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8UnormSrgb,
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    q.write_texture(
        tex.as_image_copy(),
        data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: None,
        },
        extent(size),
    );
    Ok(tex.create_view(&Default::default()))
}

fn material(
    d: &Device,
    layout: &BindGroupLayout,
    texture: &TextureView,
    sampler: &Sampler,
    tint: [f32; 4],
) -> BindGroup {
    let color = d.create_buffer_init(&BufferInitDescriptor {
        label: Some("VeloPlay.tint"),
        usage: BufferUsages::UNIFORM,
        contents: bytemuck::bytes_of(&tint),
    });
    d.create_bind_group(&BindGroupDescriptor {
        label: Some("VeloPlay.material"),
        layout,
        entries: &[
            BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(texture),
            },
            BindGroupEntry {
                binding: 1,
                resource: BindingResource::Sampler(sampler),
            },
            BindGroupEntry {
                binding: 2,
                resource: color.as_entire_binding(),
            },
        ],
    })
}
fn instance_buffer(d: &Device, size: u64) -> Buffer {
    d.create_buffer(&BufferDescriptor {
        label: Some("VeloPlay.3D.instances"),
        usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        size,
        mapped_at_creation: false,
    })
}

pub(crate) struct Renderer3d {
    pipelines: Pipelines,
    depth: Option<([u32; 2], TextureView)>,
    shadow: TextureView,
    shadow_group: BindGroup,
    white: TextureView,
    repeat: Sampler,
    panorama: Sampler,
    sky: Option<(u64, BindGroup)>,
    frame: Buffer,
    frame_group: BindGroup,
    models: Vec<Option<Vec<Part>>>,
    buffer: Buffer,
    instances: Vec<InstanceData>,
    batches: Vec<Batch>,
}

impl Renderer3d {
    pub(crate) fn new(d: &Device, q: &Queue) -> Result<Self, String> {
        let pipelines = Pipelines::new(d);
        let shadow = depth(d, [SHADOW_SIZE; 2], true);
        let compare = d.create_sampler(&SamplerDescriptor {
            compare: Some(CompareFunction::LessEqual),
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let shadow_group = d.create_bind_group(&BindGroupDescriptor {
            label: Some("VeloPlay.sun"),
            layout: &pipelines.shadow_map,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&shadow),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&compare),
                },
            ],
        });
        let sampler = |v| {
            d.create_sampler(&SamplerDescriptor {
                address_mode_u: AddressMode::Repeat,
                address_mode_v: v,
                min_filter: FilterMode::Linear,
                mag_filter: FilterMode::Linear,
                ..Default::default()
            })
        };
        let frame = d.create_buffer(&BufferDescriptor {
            label: Some("VeloPlay.3D.view"),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            size: size_of::<Frame>() as u64,
            mapped_at_creation: false,
        });
        let frame_group = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipelines.frame,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }],
        });
        Ok(Self {
            pipelines,
            depth: None,
            shadow,
            shadow_group,
            white: upload(d, q, [1; 2], &[255; 4])?,
            repeat: sampler(AddressMode::Repeat),
            panorama: sampler(AddressMode::ClampToEdge),
            sky: None,
            frame,
            frame_group,
            models: Vec::new(),
            buffer: instance_buffer(d, 4096),
            instances: Vec::new(),
            batches: Vec::new(),
        })
    }
    fn material(
        &self,
        d: &Device,
        q: &Queue,
        image: Option<&image::RgbaImage>,
        sampler: &Sampler,
        tint: [f32; 4],
    ) -> Result<BindGroup, String> {
        let view = image
            .map(|img| upload(d, q, [img.width(), img.height()], img.as_raw()))
            .transpose()?;
        Ok(material(
            d,
            &self.pipelines.material,
            view.as_ref().unwrap_or(&self.white),
            sampler,
            tint,
        ))
    }
    fn upload_mesh(&self, d: &Device, q: &Queue, mesh: &Mesh) -> Result<Vec<Part>, String> {
        let upload = |data: &[u8], usage| {
            if data.is_empty() || data.len() as u64 > d.limits().max_buffer_size {
                return Err("invalid 3D mesh buffer size".to_owned());
            }
            Ok(d.create_buffer_init(&BufferInitDescriptor {
                label: Some("VeloPlay.mesh"),
                contents: data,
                usage,
            }))
        };
        mesh.parts
            .iter()
            .map(|part| {
                Ok(Part {
                    vertices: upload(bytemuck::cast_slice(&part.vertices), BufferUsages::VERTEX)?,
                    indices: upload(bytemuck::cast_slice(&part.indices), BufferUsages::INDEX)?,
                    count: part.indices.len() as u32,
                    material: self.material(
                        d,
                        q,
                        part.texture.as_ref(),
                        &self.repeat,
                        part.color,
                    )?,
                })
            })
            .collect()
    }

    fn prepare(&mut self, d: &Device, q: &Queue, s: &Scene) -> Result<(), String> {
        if self
            .sky
            .as_ref()
            .is_none_or(|(id, _)| *id != s.sky_revision)
        {
            self.sky = Some((
                s.sky_revision,
                self.material(d, q, s.sky.as_ref(), &self.panorama, [1.; 4])?,
            ));
        }
        self.instances.clear();
        self.batches.clear();
        self.models.resize_with(s.meshes.len(), || None);
        let bytes = s.draws.len() as u64 * size_of::<InstanceData>() as u64;
        if bytes > d.limits().max_buffer_size {
            return Err("too many 3D instances".into());
        }
        for (i, draw) in s.draws.iter().enumerate() {
            let key = draw.mesh;
            let model = s.meshes.get(key).ok_or("unknown mesh handle")?;
            if self.models[key].is_none() {
                self.models[key] = Some(self.upload_mesh(d, q, model)?);
            }
            let axes = Mat3::from_mat4(draw.transform);
            let normal = axes.inverse().transpose();
            if !normal.is_finite() || !draw.transform.is_finite() {
                return Err("singular 3D transform".into());
            }
            let mirrored = axes.determinant() < 0.;
            self.instances.push(InstanceData {
                transform: draw.transform.to_cols_array_2d(),
                normal: normal.to_cols_array_2d(),
                tint: draw.color,
                grid: draw.grid,
            });
            if let Some(last) = self
                .batches
                .last_mut()
                .filter(|b| b.mesh == key && b.mirrored == mirrored)
            {
                last.range.end += 1;
            } else {
                self.batches.push(Batch {
                    mesh: key,
                    mirrored,
                    range: i as u32..i as u32 + 1,
                });
            }
        }
        if bytes > self.buffer.size() {
            self.buffer =
                instance_buffer(d, bytes.next_power_of_two().min(d.limits().max_buffer_size));
        }
        if bytes != 0 {
            q.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.instances));
        }
        Ok(())
    }
    fn draw_batches(&mut self, d: &Device, pass: &mut RenderPass<'_>, stage: Stage) {
        pass.set_bind_group(0, &self.frame_group, &[]);
        pass.set_vertex_buffer(1, self.buffer.slice(..));
        if matches!(stage, Stage::Lit(_)) {
            pass.set_bind_group(2, &self.shadow_group, &[]);
        }
        for batch in &self.batches {
            pass.set_pipeline(self.pipelines.get(d, stage, batch.mirrored));
            for part in self.models[batch.mesh].as_ref().unwrap() {
                pass.set_vertex_buffer(0, part.vertices.slice(..));
                pass.set_index_buffer(part.indices.slice(..), IndexFormat::Uint32);
                pass.set_bind_group(1, &part.material, &[]);
                #[cfg(target_arch = "wasm32")]
                {
                    let start = batch.range.start as u64 * size_of::<InstanceData>() as u64;
                    pass.set_vertex_buffer(1, self.buffer.slice(start..));
                    pass.draw_indexed(0..part.count, 0, 0..batch.range.len() as u32);
                }
                #[cfg(not(target_arch = "wasm32"))]
                pass.draw_indexed(0..part.count, 0, batch.range.clone());
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(
        &mut self,
        d: &Device,
        q: &Queue,
        encoder: &mut CommandEncoder,
        view: &TextureView,
        format: TextureFormat,
        size: [u32; 2],
        s: &Scene,
        camera: Camera,
    ) -> Result<(), String> {
        let frame = Frame::new(s, camera, size[0] as f32 / size[1] as f32)?;
        self.prepare(d, q, s)?;
        q.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        if self
            .depth
            .as_ref()
            .is_none_or(|(cached, _)| *cached != size)
        {
            self.depth = Some((size, depth(d, size, false)));
        }
        if s.shadows && !self.batches.is_empty() {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("VeloPlay.shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &self.shadow,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            self.draw_batches(d, &mut pass, Stage::Shadow);
        }
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("VeloPlay.3D"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &self.depth.as_ref().unwrap().1,
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(1.),
                    store: StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        self.draw_batches(d, &mut pass, Stage::Lit(format));
        pass.set_pipeline(self.pipelines.get(d, Stage::Sky(format), false));
        pass.set_bind_group(1, &self.sky.as_ref().unwrap().1, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}
