//! Turns a [`Scene`] into wgpu draw calls.

use std::time::Instant;

use bytemuck::{Pod, Zeroable};

use crate::atlas::Atlas;
use crate::gpu::GpuContext;
use crate::scene::{Color, Quad, Scene, Sprite};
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

        Self {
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
        self.render_region(gpu, scene, text, target, size, Some(clear), None)
    }

    /// Like [`render`](Self::render), for partial redraw into a persistent
    /// target: `clear: None` keeps the target's existing pixels, and each
    /// scissor rect (physical px `x, y, w, h`) gets the scene drawn into it,
    /// leaving everything else untouched. See docs/ui-kit.md.
    #[allow(clippy::too_many_arguments)]
    pub fn render_region(
        &mut self,
        gpu: &GpuContext,
        scene: &Scene,
        text: &mut TextSystem,
        target: &wgpu::TextureView,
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
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: match clear {
                            Some(c) => wgpu::LoadOp::Clear(wgpu::Color {
                                r: c.r as f64,
                                g: c.g as f64,
                                b: c.b as f64,
                                a: c.a as f64,
                            }),
                            None => wgpu::LoadOp::Load,
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let full = [[0, 0, size.0, size.1]];
            for &[x, y, w, h] in scissors.unwrap_or(&full) {
                let x = x.min(size.0);
                let y = y.min(size.1);
                let (w, h) = (w.min(size.0 - x), h.min(size.1 - y));
                if w == 0 || h == 0 {
                    continue;
                }
                pass.set_scissor_rect(x, y, w, h);
                pass.set_bind_group(0, &self.globals_bind_group, &[]);
                for (quads, sprites, color_sprites) in ranges.iter().cloned() {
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
        self.render(gpu, scene, text, &view, size, clear);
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
