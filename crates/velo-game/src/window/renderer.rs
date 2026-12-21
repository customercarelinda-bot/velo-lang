//! Shared offscreen and swapchain renderer. One instance upload per frame,
//! a lazily cached pipeline per (format, blend, effect), no per-sprite bindings.
use crate::canvas::{CUSTOM, FULL, Graphics, Instance, Material};
use crate::d3::gpu::Renderer3d;
use std::collections::HashMap;
use wgpu::*;
#[cfg(test)]
mod tests;

const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;
const IDENTITY: &str = "fn effect(uv:vec2f,color:vec4f,time:f32,amount:f32)->vec4f{return color;}";
fn source(mode: u32, effect: &str) -> String {
    format!(
        "const MODE:u32={mode}u;\n{}",
        include_str!("canvas.wgsl").replace("// CUSTOM_EFFECT", effect)
    )
}

impl Graphics {
    pub fn shader(&mut self, code: &str) -> Result<u32, String> {
        if let Some(i) = self.shaders.iter().position(|s| s == code) {
            return Ok(i as u32 + CUSTOM);
        }
        let id = self.shaders.len() as u32 + CUSTOM;
        let src = source(id, code);
        let module = naga::front::wgsl::parse_str(&src).map_err(|e| e.emit_to_string(&src))?;
        if module.entry_points.len() != 2 || module.global_variables.len() != 2 {
            return Err("shader must only supply effect() and helper functions".into());
        }
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|e| e.emit_to_string(&src))?;
        self.shaders.push(code.to_string());
        Ok(id)
    }
}

struct Sheet {
    texture: Texture,
    view: TextureView,
    groups: [BindGroup; 2],
}
impl Sheet {
    fn upload(&self, q: &Queue, xy: [u32; 2], size: [u32; 2], bytes: &[u8]) {
        q.write_texture(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: xy[0],
                    y: xy[1],
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            bytes,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: None,
            },
            Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
    }
}
type Key = (TextureFormat, u32, u32);
pub(super) struct Renderer {
    bindings: BindGroupLayout,
    layout: PipelineLayout,
    samplers: [Sampler; 2],
    sheets: HashMap<u32, Sheet>,
    scene: Option<Sheet>,
    world: Option<Renderer3d>,
    pipelines: HashMap<Key, RenderPipeline>,
    buffer: Buffer,
}
impl Renderer {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn texture_stats(&self) -> (usize, u64) {
        let textures = self.sheets.values().chain(self.scene.iter());
        let bytes = textures
            .map(|s| u64::from(s.texture.width()) * u64::from(s.texture.height()) * 4)
            .sum();
        (self.sheets.len(), bytes)
    }
    pub(super) fn new(d: &Device, q: &Queue) -> Self {
        let bindings = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("VeloPlay.sprite"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = d.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&bindings],
            push_constant_ranges: &[],
        });
        let samplers = [FilterMode::Nearest, FilterMode::Linear].map(|filter| {
            d.create_sampler(&SamplerDescriptor {
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        });
        let mut gpu = Self {
            bindings,
            layout,
            samplers,
            sheets: HashMap::new(),
            scene: None,
            world: None,
            pipelines: HashMap::new(),
            buffer: Self::buffer(d, 4096),
        };
        let white = gpu.sheet(d, [1, 1], false);
        white.upload(q, [0, 0], [1, 1], &[255; 4]);
        gpu.sheets.insert(0, white);
        gpu
    }
    fn buffer(d: &Device, size: u64) -> Buffer {
        d.create_buffer(&BufferDescriptor {
            label: Some("VeloPlay.instances"),
            size,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    fn sheet(&self, d: &Device, [width, height]: [u32; 2], render: bool) -> Sheet {
        let mut usage = TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING;
        if render {
            usage |= TextureUsages::RENDER_ATTACHMENT;
        }
        let texture = d.create_texture(&TextureDescriptor {
            label: Some("VeloPlay.sheet"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: FORMAT,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let groups = std::array::from_fn(|i| {
            d.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.bindings,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.samplers[i]),
                    },
                ],
            })
        });
        Sheet {
            texture,
            view,
            groups,
        }
    }
    fn prepare(&mut self, d: &Device, key: Key, g: &Graphics) {
        let (format, blend, mode) = key;
        self.pipelines.entry(key).or_insert_with(||{
            let effect=if mode<CUSTOM{IDENTITY}else{&g.shaders[(mode-CUSTOM) as usize]};
            let shader=d.create_shader_module(ShaderModuleDescriptor{label:Some("VeloPlay.canvas"),source:ShaderSource::Wgsl(source(mode,effect).into())});
            let mut state=BlendState::PREMULTIPLIED_ALPHA_BLENDING;
            match blend {
                1=>state.color.dst_factor=BlendFactor::One,
                2=>state.color.src_factor=BlendFactor::Dst,
                _=>{}
            }
            d.create_render_pipeline(&RenderPipelineDescriptor{
                label:Some("VeloPlay.batch"),layout:Some(&self.layout),
                vertex:VertexState{module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),buffers:&[VertexBufferLayout{
                    array_stride:size_of::<Instance>() as u64,step_mode:VertexStepMode::Instance,
                    attributes:&vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Float32x2,3=>Float32x4,4=>Float32x4,5=>Float32x4],
                }]},
                primitive:PrimitiveState{topology:PrimitiveTopology::TriangleStrip,..Default::default()},
                depth_stencil:None,multisample:Default::default(),multiview:None,cache:None,
                fragment:Some(FragmentState{module:&shader,entry_point:Some("fs"),compilation_options:Default::default(),targets:&[Some(ColorTargetState{format,blend:Some(state),write_mask:ColorWrites::ALL})]}),
            })
        });
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        d: &Device,
        q: &Queue,
        encoder: &mut CommandEncoder,
        screen: &TextureView,
        format: TextureFormat,
        size: [u32; 2],
        g: &mut Graphics,
        background: Color,
        fade: f32,
    ) -> Result<(), String> {
        if g.images_dirty {
            // Drop texture, view and both sampler bindings together. ID 0 is
            // the renderer-owned white pixel used by solid geometry.
            self.sheets
                .retain(|id, _| *id == 0 || g.images.contains_key(id));
            for (&id, image) in &g.images {
                if self
                    .sheets
                    .get(&id)
                    .is_some_and(|old| image.size == [old.texture.width(), old.texture.height()])
                {
                    continue;
                }
                if image
                    .size
                    .iter()
                    .any(|&n| n > d.limits().max_texture_dimension_2d)
                {
                    return Err("texture exceeds GPU limit".into());
                }
                self.sheets
                    .insert(id, self.sheet(d, image.size, image.target));
            }
            g.images_dirty = false;
        }
        for u in g.updates.drain(..) {
            self.sheets
                .get(&u.id)
                .ok_or("missing texture for upload")?
                .upload(q, u.xy, u.size, &u.bytes);
        }
        // Render the world, HUD, clears and effects into the same fitted
        // rectangle. LoadOp::Clear ignores the viewport, so letterboxing
        // always goes through the black-backed final composite.
        let view = super::viewport::Viewport::new(size, g.screen.as_uvec2().to_array());
        let post = g.post.0 != 0 || fade > 0. || view.size != size;
        let size = view.size;
        let screen_fmt = if post { FORMAT } else { format };
        let index = g.instances.len() as u32;
        if post {
            if self
                .scene
                .as_ref()
                .is_none_or(|s| [s.texture.width(), s.texture.height()] != size)
            {
                self.scene = Some(self.sheet(d, size, true));
            }
            self.prepare(d, (format, 0, g.post.0), g);
            g.instances.push(Instance {
                origin: [-1., 1.],
                dx: [2., 0.],
                dy: [0., -2.],
                uv: FULL,
                tint: [1., 1., 1., 1. - fade.clamp(0., 1.)],
                fx: [g.post.1, g.elapsed, 0., 1.],
            });
        }
        let bytes: &[u8] = bytemuck::cast_slice(&g.instances);
        let need = bytes.len() as u64;
        if need > d.limits().max_buffer_size {
            return Err("too many Canvas instances for this GPU".into());
        }
        if self.buffer.size() < need {
            self.buffer = Self::buffer(d, need.next_power_of_two().min(d.limits().max_buffer_size));
        }
        if !bytes.is_empty() {
            q.write_buffer(&self.buffer, 0, bytes);
        }
        if post {
            g.instances.pop();
        }
        // Only allocate 3D resources once a camera has been submitted.
        // The sky fills the entire color attachment. The 2D HUD must load
        // that color, even when the frame started with a Canvas clear.
        let has_world = g.d3.camera.is_some();
        if let Some(camera) = g.d3.camera {
            if self.world.is_none() {
                self.world = Some(Renderer3d::new(d, q)?);
            }
            let destination = if post {
                &self.scene.as_ref().unwrap().view
            } else {
                screen
            };
            self.world.as_mut().unwrap().render(
                d,
                q,
                encoder,
                destination,
                screen_fmt,
                size,
                &g.d3,
                camera,
            )?;
        }
        let mut first = !has_world;
        for p in &g.passes {
            let fmt = if p.target == 0 { screen_fmt } else { FORMAT };
            for batch in &g.batches[p.batches.clone()] {
                let Material { blend, shader, .. } = batch.material;
                self.prepare(d, (fmt, blend, shader), g);
            }
            let view = if p.target == 0 {
                if post {
                    &self.scene.as_ref().unwrap().view
                } else {
                    screen
                }
            } else {
                &self
                    .sheets
                    .get(&p.target)
                    .ok_or("missing render target")?
                    .view
            };
            let mut clear = if first && p.target == 0 {
                Some(background)
            } else {
                None
            };
            if p.target == 0 {
                first = false;
            }
            if let Some([r, g, b, a]) = p.clear.filter(|_| p.target != 0 || !has_world) {
                clear = Some(Color {
                    r: r as f64,
                    g: g as f64,
                    b: b as f64,
                    a: a as f64,
                });
            }
            let mut pass = begin(encoder, view, clear);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            for batch in &g.batches[p.batches.clone()] {
                let Material {
                    texture,
                    linear,
                    blend,
                    shader,
                } = batch.material;
                pass.set_pipeline(&self.pipelines[&(fmt, blend, shader)]);
                pass.set_bind_group(
                    0,
                    &self
                        .sheets
                        .get(&texture)
                        .ok_or("missing sprite texture")?
                        .groups[linear as usize],
                    &[],
                );
                // WebGL2 has no base instance parameter.
                #[cfg(target_arch = "wasm32")]
                {
                    let start = batch.range.start as u64 * size_of::<Instance>() as u64;
                    pass.set_vertex_buffer(0, self.buffer.slice(start..));
                    pass.draw(0..4, 0..batch.range.len() as u32);
                }
                #[cfg(not(target_arch = "wasm32"))]
                pass.draw(0..4, batch.range.clone());
            }
        }
        if first {
            let view = if post {
                &self.scene.as_ref().unwrap().view
            } else {
                screen
            };
            drop(begin(encoder, view, Some(background)));
        }
        if post {
            let mut pass = begin(encoder, screen, Some(Color::BLACK));
            let [x, y] = view.origin;
            let [width, height] = view.size;
            pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0., 1.);
            pass.set_scissor_rect(x, y, width, height);
            pass.set_vertex_buffer(
                0,
                self.buffer
                    .slice(index as u64 * size_of::<Instance>() as u64..),
            );
            pass.set_pipeline(&self.pipelines[&(format, 0, g.post.0)]);
            pass.set_bind_group(0, &self.scene.as_ref().unwrap().groups[1], &[]);
            pass.draw(0..4, 0..1);
        }
        Ok(())
    }
}
fn begin<'a>(
    encoder: &'a mut CommandEncoder,
    view: &TextureView,
    clear: Option<Color>,
) -> RenderPass<'a> {
    encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some("VeloPlay.canvas"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: clear.map_or(LoadOp::Load, LoadOp::Clear),
                store: StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}
