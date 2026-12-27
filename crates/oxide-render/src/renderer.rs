//! Turns a [`Scene`] into wgpu draw calls.

use std::collections::HashMap;
use std::time::Instant;

use bytemuck::{Pod, Zeroable};

use crate::atlas::Atlas;
use crate::gpu::GpuContext;
use crate::scene::{Backdrop, Color, Group, Quad, Rect, Scene, Sprite, SurfaceQuad};
use crate::surface::SurfaceId;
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
    /// Surfaces' pixels written this frame (D-333).
    pub surface_upload_bytes: usize,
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

/// Where glass's light comes from at rest: above, a little to the left.
const GLASS_LIGHT: (f32, f32) = (-0.5547, -0.8321);

/// One piece of glass, for `glass.wgsl`: its bounds (logical px), what its
/// blur holds (physical px), its clip (logical px), colours, and
/// `[corner radius, reach (logical px), strength, physical px per texel of the
/// blur]` and the
/// light's `[direction x, y, shine, 0]`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlassInstance {
    bounds: Rect,
    area: Rect,
    clip: Rect,
    tint: Color,
    highlight: Color,
    outline: Color,
    params: [f32; 4],
    light: [f32; 4],
}

/// One group's composite, for `group.wgsl` (D-266): where it shows
/// (logical px, scaled and moved), its clip, `[opacity, offset x, offset
/// y (physical px), scale]` and `[anchor x, anchor y (physical px), 0, 0]`
/// (D-1139).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GroupInstance {
    bounds: Rect,
    clip: Rect,
    params: [f32; 4],
    anchor: [f32; 4],
}

/// The texture groups at one depth are rendered into: the target's size,
/// so content keeps its positions (kept between frames while the size
/// stays the same).
struct GroupTarget {
    size: (u32, u32),
    /// Glass in the group reads it.
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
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
    /// Glass's: the copy (level 0, all it has) shrunk, and blurred.
    frost: Option<Frost>,
}

/// Glass's blur: the strip shrunk, then blurred at half that size.
struct Frost {
    /// The blurred one's size.
    size: (u32, u32),
    shrunk: wgpu::TextureView,
    blurred: wgpu::TextureView,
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
    // Glass: a backdrop drawn with a pipeline of its own.
    glass_pipeline: wgpu::RenderPipeline,
    /// Glass's blur, two passes.
    shrink_pipeline: wgpu::RenderPipeline,
    frost_pipeline: wgpu::RenderPipeline,
    glass_instances: InstanceBuffer,
    glass_data: Vec<GlassInstance>,
    // Groups (D-266).
    group_layout: wgpu::BindGroupLayout,
    group_pipeline: wgpu::RenderPipeline,
    group_instances: InstanceBuffer,
    group_data: Vec<GroupInstance>,
    /// One a depth: groups at depth 1 render into the first, and so on.
    group_targets: Vec<GroupTarget>,
    /// Frames drawn without a group since the last one: the textures go
    /// after [`GROUP_IDLE_FRAMES`] (each is the target's size).
    group_idle: u32,
    // Surfaces (D-333).
    surface_pipeline: wgpu::RenderPipeline,
    surface_instances: InstanceBuffer,
    surface_data: Vec<SurfaceQuad>,
    surface_ids: Vec<SurfaceId>,
    surface_textures: HashMap<u64, SurfaceTexture>,
}

/// A surface's texture, as last uploaded.
struct SurfaceTexture {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    size: (u32, u32),
    generation: u64,
}

/// Frames without a group before its textures are let go (2 s at 120 Hz).
const GROUP_IDLE_FRAMES: u32 = 240;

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
        let glass_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/glass.wgsl"));
        const GLASS_ATTRS: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
            4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
        ];
        const GLASS_BUFFER: wgpu::VertexBufferLayout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GlassInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &GLASS_ATTRS,
        };
        let glass_pipeline = create_pipeline(
            device,
            "glass",
            &blur_pipeline_layout,
            &glass_shader,
            format,
            GLASS_BUFFER,
        );
        let frost_pass = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&blur_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &glass_shader,
                    entry_point: Some("vs_frost"),
                    compilation_options: Default::default(),
                    buffers: &[Some(GLASS_BUFFER)],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &glass_shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let shrink_pipeline = frost_pass("fs_shrink");
        let frost_pipeline = frost_pass("fs_frost");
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

        // Groups (D-266): a texture read texel for texel (no sampler).
        let group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("group"),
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
        let group_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/group.wgsl"));
        let group_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("group"),
                bind_group_layouts: &[Some(&globals_layout), Some(&group_layout)],
                immediate_size: 0,
            });
        const GROUP_ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4
        ];
        let group_pipeline = create_pipeline(
            device,
            "group",
            &group_pipeline_layout,
            &group_shader,
            format,
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GroupInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &GROUP_ATTRS,
            },
        );

        // Surfaces (D-333): a texture each, sampled like a blur's.
        let surface_shader =
            device.create_shader_module(wgpu::include_wgsl!("shaders/surface.wgsl"));
        const SURFACE_ATTRS: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let surface_pipeline = create_pipeline(
            device,
            "surface",
            &blur_pipeline_layout,
            &surface_shader,
            format,
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SurfaceQuad>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SURFACE_ATTRS,
            },
        );

        Self {
            surface_pipeline,
            surface_instances: InstanceBuffer::new(device, "surface-instances"),
            surface_data: Vec::new(),
            surface_ids: Vec::new(),
            surface_textures: HashMap::new(),
            group_layout,
            group_pipeline,
            group_instances: InstanceBuffer::new(device, "group-instances"),
            group_data: Vec::new(),
            group_targets: Vec::new(),
            group_idle: 0,
            blur_layout,
            blur_sampler,
            down_pipeline,
            backdrop_pipeline,
            backdrop_instances: InstanceBuffer::new(device, "backdrop-instances"),
            backdrop_data: Vec::new(),
            blur_targets: Vec::new(),
            glass_pipeline,
            shrink_pipeline,
            frost_pipeline,
            glass_instances: InstanceBuffer::new(device, "glass-instances"),
            glass_data: Vec::new(),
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
        // Surfaces' new frames (D-333), and textures of surfaces gone.
        self.surface_textures
            .retain(|id, _| crate::surface::exists(*id));
        for layer in &scene.layers {
            for (id, _) in &layer.surfaces {
                stats.surface_upload_bytes += self.upload_surface(gpu, *id);
            }
        }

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
        self.glass_data.clear();
        // Each backdrop's glass, if it is one (its place in `glass_data`).
        let mut glass_of: Vec<Option<u32>> = Vec::new();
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
                glass_of.push(b.glass.map(|g| {
                    // Grown about its centre; the area it reads isn't.
                    let k = 1.0 + g.grow;
                    let (dw, dh) = (g.bounds.w * g.grow, g.bounds.h * g.grow);
                    let (sin, cos) = g.turn.sin_cos();
                    let (lx, ly) = GLASS_LIGHT;
                    self.glass_data.push(GlassInstance {
                        bounds: Rect::new(
                            g.bounds.x - dw / 2.0,
                            g.bounds.y - dh / 2.0,
                            g.bounds.w + dw,
                            g.bounds.h + dh,
                        ),
                        area: Rect::new(x as f32, y as f32, w as f32, h as f32),
                        clip: b.clip,
                        tint: if source.is_some() {
                            g.tint
                        } else {
                            g.tint.with_alpha(1.0)
                        },
                        highlight: g.highlight,
                        outline: g.outline,
                        params: [
                            g.corner_radius * k,
                            g.reach,
                            g.strength.clamp(0.0, 1.0),
                            // Even: it's shrunk to half of it first.
                            2.0 * (b.radius * s / 4.0).round().max(1.0),
                        ],
                        light: [
                            lx * cos - ly * sin,
                            lx * sin + ly * cos,
                            g.shine.clamp(0.0, 1.0),
                            0.0,
                        ],
                    });
                    self.glass_data.len() as u32 - 1
                }));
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
        self.glass_instances
            .write(gpu, bytemuck::cast_slice(&self.glass_data));
        let mut ranges = Vec::with_capacity(scene.layers.len());
        self.surface_data.clear();
        self.surface_ids.clear();
        let mut surface_ranges = Vec::with_capacity(scene.layers.len());
        for layer in &scene.layers {
            let f0 = self.surface_data.len() as u32;
            for (id, q) in &layer.surfaces {
                self.surface_ids.push(*id);
                self.surface_data.push(*q);
            }
            surface_ranges.push(f0..self.surface_data.len() as u32);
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
        self.surface_instances
            .write(gpu, bytemuck::cast_slice(&self.surface_data));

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
        // Groups (D-266): each one's composite, and textures for each depth.
        self.group_data.clear();
        for g in &scene.groups {
            let (dx, dy) = ((g.offset.0 * s).round(), (g.offset.1 * s).round());
            // Scaled about its anchor (D-1139), then moved.
            let k = g.scale;
            let (ax, ay) = g.anchor;
            self.group_data.push(GroupInstance {
                bounds: Rect::new(
                    ax + (g.bounds.x - ax) * k + dx / s,
                    ay + (g.bounds.y - ay) * k + dy / s,
                    g.bounds.w * k,
                    g.bounds.h * k,
                ),
                clip: g.clip,
                params: [g.opacity, dx, dy, k],
                anchor: [ax * s, ay * s, 0.0, 0.0],
            });
        }
        self.group_instances
            .write(gpu, bytemuck::cast_slice(&self.group_data));
        let depth = scene.groups.iter().map(|g| g.depth).max().unwrap_or(0) as usize;
        self.ensure_group_targets(gpu, depth, size);
        let mut main_load = Some(match clear {
            Some(c) => wgpu::LoadOp::Clear(wgpu::Color {
                r: c.r as f64,
                g: c.g as f64,
                b: c.b as f64,
                a: c.a as f64,
            }),
            None => wgpu::LoadOp::Load,
        });
        // Each depth's texture needs clearing before a group draws into it.
        let mut fresh = vec![false; depth];
        let mut open: Vec<u32> = Vec::new();
        let mut li = 0;
        let mut blur_index = 0;
        // Passes, split where a layer starts with backdrops (their strips
        // are copied out of the target and blurred between) and where
        // layers go into or out of a group (its texture is drawn into,
        // then composited into its parent's).
        while li < ranges.len() {
            let group = scene.layers[li].group;
            // Groups left: composited into their parents, innermost first.
            let chain = Self::group_chain(&scene.groups, group);
            while let Some(&top) = open.last() {
                if chain.contains(&top) {
                    break;
                }
                open.pop();
                self.composite(
                    &mut encoder,
                    target,
                    &scene.groups,
                    top,
                    &scissors,
                    &mut main_load,
                    &mut fresh,
                    &mut stats,
                );
            }
            // Groups entered: their textures start clear.
            for &g in &chain[open.len()..] {
                fresh[scene.groups[g as usize].depth as usize - 1] = true;
                open.push(g);
            }
            if li > 0 && !backdrops[li].is_empty() {
                // Backdrops blur the target itself: in a group they get
                // just what the target held before it. Glass reads what
                // it's drawn on, the group's own content (a button in a
                // dialog fading in).
                if let Some(source) = source {
                    for b in &backdrops[li] {
                        let [x, y, w, h] = strip(b);
                        let touched = scissors.iter().any(|&[sx, sy, sw, sh]| {
                            x < sx + sw && sx < x + w && y < sy + sh && sy < y + h
                        });
                        if w > 0 && h > 0 && touched {
                            let within = match group {
                                Some(g) if b.glass.is_some() => {
                                    let d = scene.groups[g as usize].depth as usize - 1;
                                    // Cheap: a texture is a handle.
                                    self.group_targets[d].texture.clone()
                                }
                                _ => source.clone(),
                            };
                            let strip = [x, y, w, h];
                            match glass_of[blur_index] {
                                Some(g) => {
                                    self.frost(gpu, &mut encoder, &within, strip, blur_index, g)
                                }
                                None => self.blur(gpu, &mut encoder, &within, strip, blur_index),
                            }
                        }
                        blur_index += 1;
                    }
                } else {
                    // Nothing to read: an empty pyramid, so what's drawn
                    // is the tint.
                    for _ in &backdrops[li] {
                        if self.blur_targets.len() <= blur_index {
                            self.blur_targets
                                .push(Self::create_blur(gpu, self.format, (1, 1), 1));
                        }
                        blur_index += 1;
                    }
                }
            }
            // Draw this layer and every following one without backdrops,
            // in the same group.
            let first = li;
            li += 1;
            while li < ranges.len() && backdrops[li].is_empty() && scene.layers[li].group == group {
                li += 1;
            }
            let (view, load) = match group {
                None => (target, main_load.take().unwrap_or(wgpu::LoadOp::Load)),
                Some(g) => {
                    let d = scene.groups[g as usize].depth as usize - 1;
                    let load = if std::mem::take(&mut fresh[d]) {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    } else {
                        wgpu::LoadOp::Load
                    };
                    (&self.group_targets[d].view, load)
                }
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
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
            for &[x, y, w, h] in &scissors {
                pass.set_scissor_rect(x, y, w, h);
                pass.set_bind_group(0, &self.globals_bind_group, &[]);
                for l in first..li {
                    let (quads, sprites, color_sprites) = ranges[l].clone();
                    let composites = backdrop_ranges[l].clone();
                    if !composites.is_empty() {
                        for i in composites {
                            let k = i as usize;
                            // Glass has a pipeline and instances of its own.
                            let i = match glass_of[k] {
                                Some(g) => {
                                    pass.set_pipeline(&self.glass_pipeline);
                                    pass.set_vertex_buffer(
                                        0,
                                        self.glass_instances.buffer.slice(..),
                                    );
                                    g
                                }
                                None => {
                                    pass.set_pipeline(&self.backdrop_pipeline);
                                    pass.set_vertex_buffer(
                                        0,
                                        self.backdrop_instances.buffer.slice(..),
                                    );
                                    i
                                }
                            };
                            let Some(t) = self.blur_targets.get(k) else {
                                continue;
                            };
                            let view = t.frost.as_ref().map_or(&t.all, |f| &f.blurred);
                            let group = self.blur_group(gpu, view);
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
                    let surfaces = surface_ranges[l].clone();
                    if !surfaces.is_empty() {
                        pass.set_pipeline(&self.surface_pipeline);
                        pass.set_vertex_buffer(0, self.surface_instances.buffer.slice(..));
                        for i in surfaces {
                            let id = self.surface_ids[i as usize];
                            let Some(t) = self.surface_textures.get(&id.0) else {
                                continue;
                            };
                            pass.set_bind_group(1, &t.bind_group, &[]);
                            pass.draw(0..4, i..i + 1);
                            stats.draw_calls += 1;
                        }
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
        // Groups still open at the end: composited too.
        while let Some(top) = open.pop() {
            self.composite(
                &mut encoder,
                target,
                &scene.groups,
                top,
                &scissors,
                &mut main_load,
                &mut fresh,
                &mut stats,
            );
        }
        // Nothing drawn to the target itself: it still gets its clear.
        if let Some(load @ wgpu::LoadOp::Clear(_)) = main_load {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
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
        }
        gpu.queue.submit([encoder.finish()]);
        stats.needs_redraw = text.end_frame();
        stats.encode_ms = start.elapsed().as_secs_f32() * 1000.0;
        stats
    }
}

impl Renderer {
    /// Bring surface `id`'s texture up to its latest frame: made (again)
    /// at a new size, then its changed rows written. Returns the bytes
    /// written.
    fn upload_surface(&mut self, gpu: &GpuContext, id: SurfaceId) -> usize {
        let have = self.surface_textures.get(&id.0).map_or(0, |t| t.generation);
        let Some((frame, generation, dirty)) = crate::surface::update(id, have) else {
            return 0;
        };
        if frame.width == 0 || frame.height == 0 {
            return 0;
        }
        let size = (frame.width, frame.height);
        let fresh = self
            .surface_textures
            .get(&id.0)
            .is_none_or(|t| t.size != size);
        if fresh {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("surface"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = self.blur_group(gpu, &view);
            self.surface_textures.insert(
                id.0,
                SurfaceTexture {
                    texture,
                    bind_group,
                    size,
                    generation: 0,
                },
            );
        }
        let t = self.surface_textures.get_mut(&id.0).expect("made above");
        // A new texture gets everything.
        let [x, y, w, h] = match dirty {
            Some(d) if !fresh => d,
            _ => [0, 0, size.0, size.1],
        };
        let (x, y) = (x.min(size.0), y.min(size.1));
        let (w, h) = (w.min(size.0 - x), h.min(size.1 - y));
        if w > 0 && h > 0 {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &t.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &frame.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: ((y * size.0 + x) * 4) as u64,
                    bytes_per_row: Some(size.0 * 4),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        t.generation = generation;
        (w * h * 4) as usize
    }

    /// The groups from the outermost to `group` (empty for none).
    fn group_chain(groups: &[Group], group: Option<u32>) -> Vec<u32> {
        let mut chain = Vec::new();
        let mut g = group;
        while let Some(id) = g {
            chain.push(id);
            g = groups[id as usize].parent;
        }
        chain.reverse();
        chain
    }

    /// Textures for groups `depth` deep, the target's size.
    fn ensure_group_targets(&mut self, gpu: &GpuContext, depth: usize, size: (u32, u32)) {
        if depth == 0 {
            self.group_idle = self.group_idle.saturating_add(1);
            if self.group_idle > GROUP_IDLE_FRAMES {
                self.group_targets.clear();
            }
            return;
        }
        self.group_idle = 0;
        if self.group_targets.first().is_some_and(|t| t.size != size) {
            self.group_targets.clear();
        }
        while self.group_targets.len() < depth {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("group"),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("group"),
                layout: &self.group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            self.group_targets.push(GroupTarget {
                size,
                texture,
                view,
                bind_group,
            });
        }
    }

    /// Group `g`'s texture composited into its parent's (or the target),
    /// within the scissors.
    #[allow(clippy::too_many_arguments)]
    fn composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        groups: &[Group],
        g: u32,
        scissors: &[[u32; 4]],
        main_load: &mut Option<wgpu::LoadOp<wgpu::Color>>,
        fresh: &mut [bool],
        stats: &mut FrameStats,
    ) {
        let group = &groups[g as usize];
        let d = group.depth as usize - 1;
        // Nothing was drawn into it: nothing to show.
        if std::mem::take(&mut fresh[d]) {
            return;
        }
        let (view, load) = match group.parent {
            None => (target, main_load.take().unwrap_or(wgpu::LoadOp::Load)),
            Some(p) => {
                let pd = groups[p as usize].depth as usize - 1;
                let load = if std::mem::take(&mut fresh[pd]) {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                } else {
                    wgpu::LoadOp::Load
                };
                (&self.group_targets[pd].view, load)
            }
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("group"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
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
        pass.set_pipeline(&self.group_pipeline);
        pass.set_bind_group(0, &self.globals_bind_group, &[]);
        pass.set_bind_group(1, &self.group_targets[d].bind_group, &[]);
        pass.set_vertex_buffer(0, self.group_instances.buffer.slice(..));
        for &[x, y, w, h] in scissors {
            pass.set_scissor_rect(x, y, w, h);
            pass.draw(0..4, g..g + 1);
            stats.draw_calls += 1;
        }
    }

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

    /// Copy `strip` (physical px) of `source` into blur target
    /// `index` and build its pyramid.
    fn blur(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        strip: [u32; 4],
        index: usize,
    ) {
        let levels = Self::blur_levels((strip[2], strip[3]));
        self.copy_strip(gpu, encoder, source, strip, index, levels);
        let t = &mut self.blur_targets[index];
        t.frost = None;
        let t = &self.blur_targets[index];
        for level in 1..t.levels.len() {
            let group = self.blur_group(gpu, &t.levels[level - 1]);
            let mut pass = Self::blur_pass(encoder, "blur-down", &t.levels[level]);
            pass.set_pipeline(&self.down_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_bind_group(1, &group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Copy glass `glass`'s strip of `source` into blur target `index`,
    /// shrink it and blur it (`glass.wgsl`).
    fn frost(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        strip: [u32; 4],
        index: usize,
        glass: u32,
    ) {
        self.copy_strip(gpu, encoder, source, strip, index, 1);
        let texel = self.glass_data[glass as usize].params[3] as u32;
        let size = (strip[2].div_ceil(texel), strip[3].div_ceil(texel));
        let t = &mut self.blur_targets[index];
        if t.frost.as_ref().is_none_or(|f| f.size != size) {
            let new = |size| Self::create_blur(gpu, self.format, size, 1).all;
            t.frost = Some(Frost {
                size,
                shrunk: new((size.0 * 2, size.1 * 2)),
                blurred: new(size),
            });
        }
        let t = &self.blur_targets[index];
        let Some(f) = &t.frost else { return };
        for (pipeline, from, to) in [
            (&self.shrink_pipeline, &t.all, &f.shrunk),
            (&self.frost_pipeline, &f.shrunk, &f.blurred),
        ] {
            let group = self.blur_group(gpu, from);
            let mut pass = Self::blur_pass(encoder, "frost", to);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_bind_group(1, &group, &[]);
            pass.set_vertex_buffer(0, self.glass_instances.buffer.slice(..));
            pass.draw(0..3, glass..glass + 1);
        }
    }

    /// A pass that draws all of `view`, a blur's texture.
    fn blur_pass<'e>(
        encoder: &'e mut wgpu::CommandEncoder,
        label: &str,
        view: &wgpu::TextureView,
    ) -> wgpu::RenderPass<'e> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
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
        })
    }

    /// Copy strip `[x, y, w, h]` (physical px) of `source` into blur target
    /// `index`, made anew if it isn't of that size with `levels` levels.
    fn copy_strip(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        [x, y, w, h]: [u32; 4],
        index: usize,
        levels: u32,
    ) {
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
            frost: None,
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
        // Inside both textures: a rect laid out for a size the window is
        // only moving to (a resize or zoom step) can reach past them, which
        // wgpu rejects with a panic.
        let (tw, th) = (
            target.width().min(scratch.width()) as i32,
            target.height().min(scratch.height()) as i32,
        );
        let [x, y, w, h] = rect;
        let (x0, y0) = ((x as i32).min(tw), (y as i32).min(th));
        let (x1, y1) = ((x as i32 + w as i32).min(tw), (y as i32 + h as i32).min(th));
        let (x, y, w, h) = (x0, y0, x1 - x0, y1 - y0);
        if w <= 0 || h <= 0 {
            return;
        }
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
