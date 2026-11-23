//! Turns a [`Scene`] into wgpu draw calls.

use std::time::Instant;

use bytemuck::{Pod, Zeroable};

use crate::atlas::Atlas;
use crate::gpu::GpuContext;
use crate::scene::{Backdrop, Color, Quad, Rect, Scene, Sprite};
use crate::text::TextSystem;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    viewport: [f32; 2],
    scale: f32,
    _pad: f32,
}

/// Per-frame counters, for the spike's stats overlay and benchmarks.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub quads: usize,
    pub sprites: usize,
    pub draw_calls: usize,
    pub atlas_uploads: usize,
    /// An atlas overflowed and was reset; some glyphs were missing from this
    /// frame, so the caller should draw another one.
    pub needs_redraw: bool,
    /// CPU time spent uploading and encoding, in milliseconds.
    pub encode_ms: f32,
}

struct InstanceBuffer {
    buffer: wgpu::Buffer,
    capacity: u64,
    label: &'static str,
}

impl InstanceBuffer {
    fn new(device: &wgpu::Device, label: &'static str) -> Self {
        let capacity = 64 * 1024;
        Self {
            buffer: Self::create(device, label, capacity),
            capacity,
            label,
        }
    }

    fn create(device: &wgpu::Device, label: &'static str, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn write(&mut self, gpu: &GpuContext, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let needed = data.len() as u64;
        if needed > self.capacity {
            self.capacity = needed.next_power_of_two();
            self.buffer = Self::create(&gpu.device, self.label, self.capacity);
        }
        gpu.queue.write_buffer(&self.buffer, 0, data);
    }
}

/// One backdrop's composite, for `backdrop.wgsl`: bounds and clip (logical
/// px), the tint, and `[max_lod, from_bottom, strength, 0]`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BackdropInstance {
    bounds: Rect,
    clip: Rect,
    tint: Color,
    params: [f32; 4],
    overlay: Color,
}

/// A blur pyramid for one backdrop strip: the strip's pixels at level 0,
/// each level after half the size and blurrier. Kept between frames and
/// reused while the strip's size stays the same.
struct BlurTarget {
    size: (u32, u32),
    texture: wgpu::Texture,
    /// One view per level (render targets), and one of all levels.
    levels: Vec<wgpu::TextureView>,
    all: wgpu::TextureView,
}

pub struct Renderer {
    format: wgpu::TextureFormat,
    globals: wgpu::Buffer,
    globals_bind_group: wgpu::BindGroup,
    mask_atlas: AtlasTexture,
    color_atlas: AtlasTexture,
    quad_pipeline: wgpu::RenderPipeline,
    sprite_pipeline: wgpu::RenderPipeline,
    color_sprite_pipeline: wgpu::RenderPipeline,
    quad_instances: InstanceBuffer,
    sprite_instances: InstanceBuffer,
    color_sprite_instances: InstanceBuffer,
    // Scratch, reused across frames.
    quad_data: Vec<Quad>,
    sprite_data: Vec<Sprite>,
    color_sprite_data: Vec<Sprite>,
    // Backdrop blur (D-138).
    blur_layout: wgpu::BindGroupLayout,
    blur_sampler: wgpu::Sampler,
    down_pipeline: wgpu::RenderPipeline,
    backdrop_pipeline: wgpu::RenderPipeline,
    backdrop_instances: InstanceBuffer,
    backdrop_data: Vec<BackdropInstance>,
    blur_targets: Vec<BlurTarget>,
}

/// A GPU texture mirroring one CPU-side [`Atlas`].
struct AtlasTexture {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

impl AtlasTexture {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        label: &str,
        size: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        Self {
            texture,
            bind_group,
        }
    }

    /// Copy the atlas's pending uploads into the texture. Returns the count.
    fn upload(&self, gpu: &GpuContext, atlas: &mut Atlas) -> usize {
        let count = atlas.pending.len();
        for up in atlas.pending.drain(..) {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: up.x,
                        y: up.y,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &up.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(up.w * atlas.bytes_per_pixel),
                    rows_per_image: Some(up.h),
                },
                wgpu::Extent3d {
                    width: up.w,
                    height: up.h,
                    depth_or_array_layers: 1,
                },
            );
        }
        count
    }
}

impl Renderer {
    pub fn new(gpu: &GpuContext, format: wgpu::TextureFormat, text: &TextSystem) -> Self {
        let device = &gpu.device;

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });

        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("atlas"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let mask_atlas = AtlasTexture::new(
            device,
            &atlas_layout,
            "mask-atlas",
            text.mask_atlas.size,
            wgpu::TextureFormat::R8Unorm,
        );
        let color_atlas = AtlasTexture::new(
            device,
            &atlas_layout,
            "color-atlas",
            text.color_atlas.size,
            wgpu::TextureFormat::Rgba8Unorm,
        );

        let quad_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/quad.wgsl"));
        let sprite_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/sprite.wgsl"));
        let color_sprite_shader =
            device.create_shader_module(wgpu::include_wgsl!("shaders/color_sprite.wgsl"));

        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("quad"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let sprite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprite"),
            bind_group_layouts: &[Some(&globals_layout), Some(&atlas_layout)],
            immediate_size: 0,
        });

        // Quad: bounds, clip, background, border_color, params — 5 × vec4.
        const QUAD_ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
        ];
        // Sprite: bounds, clip, uv, color — 4 × vec4.
        const SPRITE_ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4
        ];

        let quad_pipeline = create_pipeline(
            device,
            "quad",
            &quad_layout,
            &quad_shader,
            format,
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Quad>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &QUAD_ATTRS,
            },
        );
        let sprite_pipeline = create_pipeline(
            device,
            "sprite",
            &sprite_layout,
            &sprite_shader,
            format,
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Sprite>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SPRITE_ATTRS,
            },
        );

        let color_sprite_pipeline = create_pipeline(
            device,
            "color-sprite",
            &sprite_layout,
            &color_sprite_shader,
            format,
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Sprite>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SPRITE_ATTRS,
            },
        );

        // Backdrop blur (D-138): a pyramid of the strip, then a composite.
        let blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let blur_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blur"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let backdrop_shader =
            device.create_shader_module(wgpu::include_wgsl!("shaders/backdrop.wgsl"));
        let blur_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop"),
            bind_group_layouts: &[Some(&globals_layout), Some(&blur_layout)],
            immediate_size: 0,
        });
        const BACKDROP_ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
        ];
        let backdrop_pipeline = create_pipeline(
            device,
            "backdrop",
            &blur_pipeline_layout,
            &backdrop_shader,
            format,
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<BackdropInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &BACKDROP_ATTRS,
            },
        );
        let down_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blur-down"),
            layout: Some(&blur_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &backdrop_shader,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &backdrop_shader,
                entry_point: Some("fs_down"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            blur_layout,
            blur_sampler,
            down_pipeline,
            backdrop_pipeline,
            backdrop_instances: InstanceBuffer::new(device, "backdrop-instances"),
            backdrop_data: Vec::new(),
            blur_targets: Vec::new(),
            format,
            globals,
            globals_bind_group,
            mask_atlas,
            color_atlas,
            quad_pipeline,
            sprite_pipeline,
            color_sprite_pipeline,
            quad_instances: InstanceBuffer::new(device, "quad-instances"),
            sprite_instances: InstanceBuffer::new(device, "sprite-instances"),
            color_sprite_instances: InstanceBuffer::new(device, "color-sprite-instances"),
            quad_data: Vec::new(),
            sprite_data: Vec::new(),
            color_sprite_data: Vec::new(),
        }
    }

    /// Draw `scene` into `target`, which is `size` physical pixels.
    pub fn render(
        &mut self,
        gpu: &GpuContext,
        scene: &Scene,
        text: &mut TextSystem,
        target: &wgpu::TextureView,
        size: (u32, u32),
        clear: Color,
    ) -> FrameStats {
        self.render_region(gpu, scene, text, target, None, size, Some(clear), None)
    }

    /// Like [`render`](Self::render), for partial redraw into a persistent
    /// target: `clear: None` keeps the target's existing pixels, and each
    /// scissor rect (physical px `x, y, w, h`) gets the scene drawn into it,
    /// leaving everything else untouched. See docs/ui-kit.md.
    ///
    /// `source` is the texture behind `target` (`COPY_SRC`): backdrop blurs
    /// (D-138) copy what's already drawn from it. Without it, a backdrop is
    /// just its tint.
    #[allow(clippy::too_many_arguments)]
    pub fn render_region(
        &mut self,
        gpu: &GpuContext,
        scene: &Scene,
        text: &mut TextSystem,
        target: &wgpu::TextureView,
        source: Option<&wgpu::Texture>,
        size: (u32, u32),
        clear: Option<Color>,
        scissors: Option<&[[u32; 4]]>,
    ) -> FrameStats {
        let start = Instant::now();
        // Upload any glyphs rasterized while building this scene.
        let mut stats = FrameStats {
            atlas_uploads: self.mask_atlas.upload(gpu, &mut text.mask_atlas)
                + self.color_atlas.upload(gpu, &mut text.color_atlas),
            ..Default::default()
        };

        gpu.queue.write_buffer(
            &self.globals,
            0,
            bytemuck::bytes_of(&Globals {
                viewport: [size.0 as f32, size.1 as f32],
                scale: scene.scale,
                _pad: 0.0,
            }),
        );

        // Flatten layers into one instance buffer per primitive kind, keeping
        // each layer's range for ordered draws.
        self.quad_data.clear();
        self.sprite_data.clear();
        self.color_sprite_data.clear();
        self.backdrop_data.clear();
        let s = scene.scale;
        // Each backdrop's strip in physical px (whole pixels, inside the
        // target): what's copied and blurred, and what's composited.
        let strip = |b: &Backdrop| {
            let x0 = (b.bounds.x * s).round().clamp(0.0, size.0 as f32);
            let y0 = (b.bounds.y * s).round().clamp(0.0, size.1 as f32);
            let x1 = ((b.bounds.x + b.bounds.w) * s)
                .round()
                .clamp(0.0, size.0 as f32);
            let y1 = ((b.bounds.y + b.bounds.h) * s)
                .round()
                .clamp(0.0, size.1 as f32);
            [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]
        };
        let mut backdrop_ranges = Vec::with_capacity(scene.layers.len());
        for layer in &scene.layers {
            let b0 = self.backdrop_data.len() as u32;
            for b in &layer.backdrops {
                let [x, y, w, h] = strip(b);
                let levels = Self::blur_levels((w, h));
                let lod = (b.radius * s).max(1.0).log2().min(levels as f32 - 1.0);
                self.backdrop_data.push(BackdropInstance {
                    bounds: Rect::new(x as f32 / s, y as f32 / s, w as f32 / s, h as f32 / s),
                    clip: b.clip,
                    // Without a source to blur, just the tint (opaque).
                    tint: if source.is_some() {
                        b.tint
                    } else {
                        b.tint.with_alpha(1.0)
                    },
                    params: [
                        lod,
                        f32::from(u8::from(b.from_bottom)),
                        b.strength.clamp(0.0, 1.0),
                        0.0,
                    ],
                    overlay: b.overlay,
                });
            }
            backdrop_ranges.push(b0..self.backdrop_data.len() as u32);
        }
        self.backdrop_instances
            .write(gpu, bytemuck::cast_slice(&self.backdrop_data));
        let mut ranges = Vec::with_capacity(scene.layers.len());
        for layer in &scene.layers {
            let q0 = self.quad_data.len() as u32;
            let s0 = self.sprite_data.len() as u32;
            let c0 = self.color_sprite_data.len() as u32;
            self.quad_data.extend_from_slice(&layer.quads);
            self.sprite_data.extend_from_slice(&layer.sprites);
            self.color_sprite_data
                .extend_from_slice(&layer.color_sprites);
            ranges.push((
                q0..self.quad_data.len() as u32,
                s0..self.sprite_data.len() as u32,
                c0..self.color_sprite_data.len() as u32,
            ));
        }
        stats.quads = self.quad_data.len();
        stats.sprites = self.sprite_data.len() + self.color_sprite_data.len();
        self.quad_instances
            .write(gpu, bytemuck::cast_slice(&self.quad_data));
        self.sprite_instances
            .write(gpu, bytemuck::cast_slice(&self.sprite_data));
        self.color_sprite_instances
            .write(gpu, bytemuck::cast_slice(&self.color_sprite_data));

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        let full = [[0, 0, size.0, size.1]];
        let scissors: Vec<[u32; 4]> = scissors
            .unwrap_or(&full)
            .iter()
            .filter_map(|&[x, y, w, h]| {
                let x = x.min(size.0);
                let y = y.min(size.1);
                let (w, h) = (w.min(size.0 - x), h.min(size.1 - y));
                (w > 0 && h > 0).then_some([x, y, w, h])
            })
            .collect();
        let backdrops: Vec<Vec<Backdrop>> =
            scene.layers.iter().map(|l| l.backdrops.clone()).collect();
        let mut load = match clear {
            Some(c) => wgpu::LoadOp::Clear(wgpu::Color {
                r: c.r as f64,
                g: c.g as f64,
                b: c.b as f64,
                a: c.a as f64,
            }),
            None => wgpu::LoadOp::Load,
        };
        let mut li = 0;
        let mut blur_index = 0;
        // One render pass, split only where a layer starts with backdrops:
        // their strips are copied out of the target and blurred between.
        while li < ranges.len() {
            if li > 0 && !backdrops[li].is_empty() {
                if let Some(source) = source {
                    for b in &backdrops[li] {
                        let [x, y, w, h] = strip(b);
                        let touched = scissors.iter().any(|&[sx, sy, sw, sh]| {
                            x < sx + sw && sx < x + w && y < sy + sh && sy < y + h
                        });
                        if w > 0 && h > 0 && touched {
                            self.blur(gpu, &mut encoder, source, [x, y, w, h], blur_index);
                        }
                        blur_index += 1;
                    }
                } else {
                    blur_index += backdrops[li].len();
                }
            }
            // Draw this layer and every following one without backdrops.
            let first = li;
            li += 1;
            while li < ranges.len() && backdrops[li].is_empty() {
                li += 1;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            load = wgpu::LoadOp::Load;
            for &[x, y, w, h] in &scissors {
                pass.set_scissor_rect(x, y, w, h);
                pass.set_bind_group(0, &self.globals_bind_group, &[]);
                for l in first..li {
                    let (quads, sprites, color_sprites) = ranges[l].clone();
                    let composites = backdrop_ranges[l].clone();
                    if !composites.is_empty() {
                        pass.set_pipeline(&self.backdrop_pipeline);
                        pass.set_vertex_buffer(0, self.backdrop_instances.buffer.slice(..));
                        for i in composites {
                            let k = i as usize;
                            let Some(t) = self.blur_targets.get(k) else {
                                continue;
                            };
                            let group = self.blur_group(gpu, &t.all);
                            pass.set_bind_group(1, &group, &[]);
                            pass.draw(0..4, i..i + 1);
                            stats.draw_calls += 1;
                        }
                    }
                    if !quads.is_empty() {
                        pass.set_pipeline(&self.quad_pipeline);
                        pass.set_vertex_buffer(0, self.quad_instances.buffer.slice(..));
                        pass.draw(0..4, quads);
                        stats.draw_calls += 1;
                    }
                    if !sprites.is_empty() {
                        pass.set_pipeline(&self.sprite_pipeline);
                        pass.set_bind_group(1, &self.mask_atlas.bind_group, &[]);
                        pass.set_vertex_buffer(0, self.sprite_instances.buffer.slice(..));
                        pass.draw(0..4, sprites);
                        stats.draw_calls += 1;
                    }
                    if !color_sprites.is_empty() {
                        pass.set_pipeline(&self.color_sprite_pipeline);
                        pass.set_bind_group(1, &self.color_atlas.bind_group, &[]);
                        pass.set_vertex_buffer(0, self.color_sprite_instances.buffer.slice(..));
                        pass.draw(0..4, color_sprites);
                        stats.draw_calls += 1;
                    }
                }
            }
        }
        gpu.queue.submit([encoder.finish()]);
        stats.needs_redraw = text.end_frame();
        stats.encode_ms = start.elapsed().as_secs_f32() * 1000.0;
        stats
    }
}

impl Renderer {
    /// How many levels a strip's blur pyramid has (down to a few pixels).
    fn blur_levels(size: (u32, u32)) -> u32 {
        let small = size.0.min(size.1).max(1);
        (32 - small.leading_zeros()).clamp(1, 7)
    }

    /// The composite's bind group for a blur pyramid. Cheap; made only for
    /// backdrops being drawn.
    fn blur_group(&self, gpu: &GpuContext, view: &wgpu::TextureView) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blur"),
            layout: &self.blur_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.blur_sampler),
                },
            ],
        })
    }

    /// Copy strip `[x, y, w, h]` (physical px) of `source` into blur target
    /// `index` and build its pyramid.
    fn blur(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        [x, y, w, h]: [u32; 4],
        index: usize,
    ) {
        let levels = Self::blur_levels((w, h));
        while self.blur_targets.len() <= index {
            self.blur_targets
                .push(Self::create_blur(gpu, self.format, (1, 1), 1));
        }
        if self.blur_targets[index].size != (w, h)
            || self.blur_targets[index].levels.len() as u32 != levels
        {
            self.blur_targets[index] = Self::create_blur(gpu, self.format, (w, h), levels);
        }
        let t = &self.blur_targets[index];
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: source,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &t.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        for level in 1..t.levels.len() {
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blur-down"),
                layout: &self.blur_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&t.levels[level - 1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.blur_sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blur-down"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.levels[level],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.down_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_bind_group(1, &group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    fn create_blur(
        gpu: &GpuContext,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        levels: u32,
    ) -> BlurTarget {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("blur"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let levels = (0..levels)
            .map(|l| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: l,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let all = texture.create_view(&wgpu::TextureViewDescriptor::default());
        BlurTarget {
            size,
            texture,
            levels,
            all,
        }
    }

    /// Render `scene` offscreen and read it back as tightly packed RGBA8.
    /// Used for screenshots and golden-image tests; blocks on the GPU.
    pub fn snapshot(
        &mut self,
        gpu: &GpuContext,
        scene: &Scene,
        text: &mut TextSystem,
        size: (u32, u32),
        clear: Color,
    ) -> Vec<u8> {
        let (w, h) = size;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("snapshot"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // With its texture as the source, so backdrops blur (D-138).
        self.render_region(
            gpu,
            scene,
            text,
            &view,
            Some(&texture),
            size,
            Some(clear),
            None,
        );
        self.read_texture(gpu, &texture)
    }

    /// An offscreen render target in the renderer's format, readable with
    /// [`read_texture`](Self::read_texture).
    pub fn create_target(
        &self,
        gpu: &GpuContext,
        size: (u32, u32),
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen-target"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    }

    /// Move the pixels of `rect` (physical px `x, y, w, h`) in `target` by
    /// `(dx, dy)` physical px, like `scrollRect:by:`. Goes through `scratch`
    /// (same size and format, `COPY_SRC | COPY_DST`) because a texture can't
    /// be copied onto an overlapping region of itself. Pixels moved outside
    /// `rect` are dropped; the exposed strip keeps stale pixels for the
    /// caller to repaint.
    pub fn blit(
        &self,
        gpu: &GpuContext,
        target: &wgpu::Texture,
        scratch: &wgpu::Texture,
        rect: [u32; 4],
        dx: i32,
        dy: i32,
    ) {
        let [x, y, w, h] = rect;
        let (x, y, w, h) = (x as i32, y as i32, w as i32, h as i32);
        // The source part that stays inside `rect` after moving.
        let sx0 = x.max(x - dx);
        let sy0 = y.max(y - dy);
        let sx1 = (x + w).min(x + w - dx);
        let sy1 = (y + h).min(y + h - dy);
        if sx1 <= sx0 || sy1 <= sy0 {
            return;
        }
        let size = wgpu::Extent3d {
            width: (sx1 - sx0) as u32,
            height: (sy1 - sy0) as u32,
            depth_or_array_layers: 1,
        };
        fn at(t: &wgpu::Texture, x: i32, y: i32) -> wgpu::TexelCopyTextureInfo<'_> {
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: x as u32,
                    y: y as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            }
        }
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blit"),
            });
        encoder.copy_texture_to_texture(at(target, sx0, sy0), at(scratch, sx0, sy0), size);
        encoder.copy_texture_to_texture(
            at(scratch, sx0, sy0),
            at(target, sx0 + dx, sy0 + dy),
            size,
        );
        gpu.queue.submit([encoder.finish()]);
    }

    /// Read a texture (created with `COPY_SRC`) back as tightly packed RGBA8.
    /// Blocks on the GPU.
    pub fn read_texture(&self, gpu: &GpuContext, texture: &wgpu::Texture) -> Vec<u8> {
        let (w, h) = (texture.width(), texture.height());
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("snapshot-readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map snapshot"));
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll device");

        let bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mapped = buffer.slice(..).get_mapped_range().expect("mapped range");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let start = (y * row) as usize;
            for px in mapped[start..start + (w * 4) as usize].as_chunks::<4>().0 {
                if bgra {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                } else {
                    out.extend_from_slice(px);
                }
            }
        }
        out
    }
}

fn create_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    instances: wgpu::VertexBufferLayout<'_>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(instances)],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
