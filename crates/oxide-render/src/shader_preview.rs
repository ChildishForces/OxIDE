//! Shader previews (D-552): a shader drawn
//! on a plane or a sphere, off screen, on a wgpu device and thread of its
//! own, each frame read back into a [`Surface`] for the UI to show.
//!
//! - **A program** is WGSL, wgpu's own: a fragment stage, and a vertex
//!   stage or OxIDE's (which hands the fragment stage `uv` at location 0,
//!   the normal at 1 and the colour at 2, from bind group 3). Its uniform buffers are
//!   described by the caller (group, binding, size, fields by name, offset
//!   and kind); a language turns its shaders into this.
//! - **The mesh** has its position at location 0, its normal at 1, its
//!   texture coordinates at 2 and a colour at 3 (a gradient across it). The plane fills the picture (`mvp` is the
//!   identity); the sphere turns with the view's yaw and pitch, in
//!   perspective, over the view's background.
//! - **Built-in uniforms** are filled in by name wherever a program
//!   declares them (case, underscores and a `u_`, `u` or `i` prefix aside):
//!   `time`, `resolution`, `mouse`, `frame`, `pixelRatio`, the matrices
//!   `mvp`, `model`, `view`, `projection`, `modelView` and `normalMatrix`,
//!   and `cameraPosition` (Three.js's names among them). The rest come from the view's
//!   values by name, else 1 in every component (a matrix: the identity).
//! - **Textures** (`texture_2d<f32>`, GLSL's `texture2D`) take an image by
//!   their name ([`ShaderPreview::set_image`]), else the preview's sample
//!   picture; each sampler is linear and clamps to the edge. An image's top
//!   row is at `v` = 0, as WebGL uploads it by default.
//! - **Nothing is drawn unasked:** each [`ShaderPreview::render`] draws one
//!   frame (renders queued while one draws collapse into the latest), so an
//!   animation is the UI asking once a frame, and a still shader costs
//!   nothing once drawn.
//! - **Errors** (a stage that doesn't link, an interface mismatch) are
//!   caught in wgpu's error scopes and reported, never a panic.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use crate::surface::{Frame, Surface, SurfaceId};

/// Which mesh a program is drawn on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mesh {
    #[default]
    Plane,
    Sphere,
}

/// A scalar type in a uniform buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scalar {
    F32,
    I32,
    U32,
}

/// A uniform field's type: a scalar, a vector of 2 to 4, or a matrix of
/// `columns` columns of `rows` floats (each column laid out as a vector,
/// so a 3-row column takes 16 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Scalar(Scalar),
    Vector(u8, Scalar),
    Matrix { columns: u8, rows: u8 },
}

impl FieldKind {
    /// How many numbers it holds (a matrix's are its columns' rows).
    pub fn components(self) -> usize {
        match self {
            FieldKind::Scalar(_) => 1,
            FieldKind::Vector(n, _) => n as usize,
            FieldKind::Matrix { columns, rows } => (columns * rows) as usize,
        }
    }
}

/// A field of a uniform buffer: its name, byte offset and type.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub offset: u32,
    pub kind: FieldKind,
}

/// A uniform buffer a program reads.
#[derive(Clone, Debug, PartialEq)]
pub struct UniformBuffer {
    /// Its name in the shader (the variable or block), for the panel.
    pub name: String,
    pub group: u32,
    pub binding: u32,
    /// Bytes.
    pub size: u32,
    pub fields: Vec<Field>,
}

/// A stage: its source and entry point.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    /// WGSL, or the GPU's own language for a native program.
    pub source: String,
    pub entry: String,
}

/// Why a shader didn't compile, where: 0-based line and column (in
/// characters), how far it runs on that line, and the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    pub line: usize,
    pub column: usize,
    pub length: usize,
    pub message: String,
}

impl CompileError {
    /// An error at the file's start (one with no place).
    pub fn general(message: impl Into<String>) -> Self {
        Self {
            line: 0,
            column: 0,
            length: 0,
            message: message.into(),
        }
    }
}

/// A texture a program samples: its name (an image is set for it by that
/// name) and its group and binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureSlot {
    pub name: String,
    pub group: u32,
    pub binding: u32,
}

/// What to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// `None`: OxIDE's vertex stage.
    pub vertex: Option<Stage>,
    pub fragment: Stage,
    pub uniforms: Vec<UniformBuffer>,
    /// The mouse's (and, for the program, the fragment position's) y
    /// runs up from the bottom, as GLSL ES's does.
    pub y_up: bool,
    /// Its stages are in the GPU's own shading language, not WGSL (on
    /// macOS, Metal's; D-556), compiled by the platform as they are: both
    /// stages from one source, its uniforms at group 0 with each binding
    /// the buffer slot it reads (the mesh is at slot 30). Only where the
    /// device takes such sources (`ShaderPreview` says so if not).
    pub native: bool,
    /// The 2D textures it samples (filterable floats).
    pub textures: Vec<TextureSlot>,
    /// Its samplers, by group and binding: each linear, clamped to the
    /// edge.
    pub samplers: Vec<(u32, u32)>,
    /// The preprocessor's switches its source tests (`#ifdef FINAL`) and
    /// doesn't define itself, for the panel to turn on (the language
    /// prepares it again with them).
    pub defines: Vec<String>,
}

/// An image for a texture: straight RGBA8, its top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

impl Program {
    /// Whether it moves by itself (it reads `time` or `frame`): only then
    /// does the UI ask for a frame every frame.
    pub fn animated(&self) -> bool {
        self.uniforms
            .iter()
            .flat_map(|u| &u.fields)
            .any(|f| matches!(builtin(&f.name), Some(Builtin::Time | Builtin::Frame)))
    }

    /// The fields the user sets (not built-ins), by buffer.
    pub fn user_fields(&self) -> impl Iterator<Item = (&UniformBuffer, &Field)> {
        self.uniforms
            .iter()
            .flat_map(|u| u.fields.iter().map(move |f| (u, f)))
            .filter(|(_, f)| builtin(&f.name).is_none())
    }
}

/// What a frame is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub mesh: Mesh,
    /// The picture's size in device pixels.
    pub size: (u32, u32),
    /// Seconds since the preview started (or was restarted).
    pub time: f32,
    pub frame: u32,
    /// Device pixels a point (the `pixelRatio` built-in).
    pub scale: f32,
    /// The pointer in device pixels from the top left, and whether a
    /// button is down (1) or not (0).
    pub mouse: [f32; 3],
    /// The sphere's turn: radians about the vertical axis, then the
    /// horizontal.
    pub yaw: f32,
    pub pitch: f32,
    /// Behind the sphere (straight sRGB, 0 to 1).
    pub background: [f32; 4],
    /// The user's uniforms by name: their numbers, as floats (an integer
    /// field takes them rounded).
    pub values: HashMap<String, Vec<f32>>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            mesh: Mesh::Plane,
            size: (256, 256),
            time: 0.0,
            frame: 0,
            scale: 1.0,
            mouse: [0.0; 3],
            yaw: 0.6,
            pitch: 0.35,
            background: [0.0, 0.0, 0.0, 1.0],
            values: HashMap::new(),
        }
    }
}

/// What the preview's thread reports.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewEvent {
    /// The program given last compiled, or why not.
    Compiled(Result<(), Vec<CompileError>>),
    /// A frame is in the surface: its size in device pixels.
    Frame { width: u32, height: u32 },
}

/// The built-in uniforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Builtin {
    Time,
    Resolution,
    Mouse,
    Frame,
    Mvp,
    Model,
    ViewMatrix,
    Projection,
    ModelView,
    NormalMatrix,
    Camera,
    PixelRatio,
}

/// A field's name as a built-in's: lowercased, underscores and a `u_`,
/// `u` or `i` prefix (before a capital: `uTime`, `iTime`) aside.
fn builtin(name: &str) -> Option<Builtin> {
    let bare = name
        .strip_prefix("u_")
        .or_else(|| {
            let mut c = name.chars();
            match (c.next(), c.next()) {
                (Some('u' | 'i'), Some(n)) if n.is_ascii_uppercase() => Some(&name[1..]),
                _ => None,
            }
        })
        .unwrap_or(name);
    let key: String = bare
        .chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect();
    Some(match key.as_str() {
        "time" | "globaltime" => Builtin::Time,
        "resolution" | "res" => Builtin::Resolution,
        "mouse" => Builtin::Mouse,
        "frame" => Builtin::Frame,
        "mvp" | "modelviewprojection" | "modelviewprojectionmatrix" => Builtin::Mvp,
        "model" | "modelmatrix" => Builtin::Model,
        "view" | "viewmatrix" => Builtin::ViewMatrix,
        "projection" | "projectionmatrix" | "proj" => Builtin::Projection,
        "modelview" | "modelviewmatrix" => Builtin::ModelView,
        "normalmatrix" => Builtin::NormalMatrix,
        "cameraposition" | "camerapos" => Builtin::Camera,
        "pixelratio" | "devicepixelratio" | "dpr" => Builtin::PixelRatio,
        _ => return None,
    })
}

/// Whether a field is a built-in the preview fills in (not the user's).
pub fn is_builtin(name: &str) -> bool {
    builtin(name).is_some()
}

enum Msg {
    Program(Program),
    Render(View),
    Image(String, Option<Image>),
}

/// A shader preview: its thread, device and surface. Dropping it ends the
/// thread and removes the surface.
pub struct ShaderPreview {
    tx: Sender<Msg>,
    surface: SurfaceId,
    events: Arc<Mutex<Vec<PreviewEvent>>>,
}

impl ShaderPreview {
    /// Its thread started, its device made there; `wake` is called after
    /// each event (from that thread).
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = channel();
        let surface = Surface::new();
        let id = surface.id();
        let events = Arc::new(Mutex::new(Vec::new()));
        let out = events.clone();
        std::thread::Builder::new()
            .name("shader-preview".into())
            .spawn(move || run(rx, surface, out, wake))
            .expect("spawn the shader preview's thread");
        Self {
            tx,
            surface: id,
            events,
        }
    }

    pub fn surface(&self) -> SurfaceId {
        self.surface
    }

    /// Compile `program` (reported by an event); it's drawn from the next
    /// render.
    pub fn set_program(&self, program: Program) {
        self.tx.send(Msg::Program(program)).ok();
    }

    /// The image the texture `name` samples from the next render (`None`:
    /// the sample picture again). Kept through programs.
    pub fn set_image(&self, name: impl Into<String>, image: Option<Image>) {
        self.tx.send(Msg::Image(name.into(), image)).ok();
    }

    /// Draw one frame with `view`.
    pub fn render(&self, view: View) {
        self.tx.send(Msg::Render(view)).ok();
    }

    /// Whether something happened since last asked (without taking it).
    pub fn has_events(&self) -> bool {
        !self.events.lock().unwrap().is_empty()
    }

    /// What happened since last asked.
    pub fn take_events(&self) -> Vec<PreviewEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

fn run(
    rx: Receiver<Msg>,
    surface: Surface,
    events: Arc<Mutex<Vec<PreviewEvent>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    let mut gpu = None;
    let push = |e: PreviewEvent| {
        events.lock().unwrap().push(e);
        wake();
    };
    while let Ok(first) = rx.recv() {
        // Renders queued behind each other: only the latest.
        let mut msgs = vec![first];
        msgs.extend(rx.try_iter());
        let last_render = msgs.iter().rposition(|m| matches!(m, Msg::Render(_)));
        for (i, msg) in msgs.into_iter().enumerate() {
            let r = gpu.get_or_insert_with(Renderer::new);
            match msg {
                Msg::Program(p) => push(PreviewEvent::Compiled(
                    r.compile(p).map_err(|e| native_errors(&e)),
                )),
                Msg::Render(view) if Some(i) == last_render => {
                    if let Some(frame) = r.render(&view) {
                        let (width, height) = (frame.width, frame.height);
                        surface.set_frame(frame);
                        push(PreviewEvent::Frame { width, height });
                    }
                }
                Msg::Render(_) => {}
                Msg::Image(name, image) => r.set_image(name, image),
            }
        }
    }
}

/// OxIDE's vertex stage, for a fragment shader on its own.
const OXIDE_VERTEX: &str = r"
struct OxideView {
    mvp: mat4x4f,
    model: mat4x4f,
}
@group(3) @binding(0) var<uniform> oxide_view: OxideView;

struct OxideOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
}

@vertex
fn oxide_vertex(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec3f,
) -> OxideOut {
    var out: OxideOut;
    out.position = oxide_view.mvp * vec4f(position, 1.0);
    out.uv = uv;
    out.normal = (oxide_view.model * vec4f(normal, 0.0)).xyz;
    out.color = color;
    return out;
}
";

/// OxIDE's fragment stage, for a vertex shader with no fragment shader
/// beside it (its entry is `oxide_fragment`): the surface it places, flat,
/// with a grid every 24 device pixels so its shape reads.
pub const OXIDE_FRAGMENT: &str = r"
@fragment
fn oxide_fragment(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let g = abs(fract(at.xy / 24.0 + 0.5) - 0.5) * 24.0;
    let line = 1.0 - smoothstep(0.0, 1.0, min(g.x, g.y));
    let base = vec3f(0.38, 0.45, 0.62);
    return vec4f(base + line * 0.18, 1.0);
}
";

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Samples a pixel (D-1080): a mesh's edges (the sphere's outline)
/// antialiased, resolved into the picture read back. Four is what every
/// adapter takes for these formats.
const SAMPLES: u32 = 4;
/// Floats a vertex holds: position, normal, uv, colour.
const VERTEX_FLOATS: usize = 11;
/// The sample picture's side, in pixels.
const SAMPLE_SIDE: u32 = 512;

struct MeshBuffers {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

struct Compiled {
    program: Program,
    pipeline: wgpu::RenderPipeline,
    /// Bind groups 0 to 3's layouts, and the groups (made again when an
    /// image changes).
    layouts: Vec<wgpu::BindGroupLayout>,
    groups: Vec<wgpu::BindGroup>,
    buffers: Vec<(wgpu::Buffer, UniformBuffer)>,
    /// OxIDE's view buffer (group 3), when its vertex stage is used.
    oxide_view: Option<wgpu::Buffer>,
}

struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Each mesh with its `v` from the top, and from the bottom (for a
    /// program whose `y` runs up).
    plane: [MeshBuffers; 2],
    sphere: [MeshBuffers; 2],
    compiled: Option<Compiled>,
    /// The textures' images by name, the sample picture for the rest, and
    /// the one sampler.
    images: HashMap<String, wgpu::TextureView>,
    sample: wgpu::TextureView,
    sampler: wgpu::Sampler,
    /// The size, the multisampled colour, the resolved picture and the
    /// (multisampled) depth.
    target: Option<(u32, u32, wgpu::Texture, wgpu::Texture, wgpu::Texture)>,
}

impl Renderer {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("no GPU adapter for the shader preview");
        // The platform's own shading language where the adapter takes it
        // (Metal's on macOS, D-556).
        let native = adapter.features() & wgpu::Features::PASSTHROUGH_SHADERS;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("shader-preview"),
            required_features: native,
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .expect("a device for the shader preview");
        // A shader's mistakes are reported through error scopes, never a
        // panic on this thread.
        device.on_uncaptured_error(Arc::new(|e| eprintln!("shader preview: {e}")));
        let plane = [false, true].map(|up| upload(&device, &plane_mesh(64, up)));
        let sphere = [false, true].map(|up| upload(&device, &sphere_mesh(64, 32, up)));
        let sample = image_texture(&device, &queue, &sample_image(SAMPLE_SIDE));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("preview sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            device,
            queue,
            plane,
            sphere,
            compiled: None,
            images: HashMap::new(),
            sample,
            sampler,
            target: None,
        }
    }

    /// `name`'s image (`None`: the sample picture), the program's groups
    /// made again with it.
    fn set_image(&mut self, name: String, image: Option<Image>) {
        match image {
            Some(i) if i.width > 0 && i.height > 0 => {
                let view = image_texture(&self.device, &self.queue, &i);
                self.images.insert(name, view);
            }
            _ => {
                self.images.remove(&name);
            }
        }
        if let Some(c) = &self.compiled {
            let groups = self.groups(&c.program, &c.layouts, &c.buffers, c.oxide_view.as_ref());
            if let Some(c) = &mut self.compiled {
                c.groups = groups;
            }
        }
    }

    /// Bind groups 0 to 3 for `program`: its buffers, textures and
    /// samplers, and OxIDE's view buffer in group 3.
    fn groups(
        &self,
        program: &Program,
        layouts: &[wgpu::BindGroupLayout],
        buffers: &[(wgpu::Buffer, UniformBuffer)],
        oxide_view: Option<&wgpu::Buffer>,
    ) -> Vec<wgpu::BindGroup> {
        (0..4u32)
            .map(|g| {
                let mut entries: Vec<wgpu::BindGroupEntry> = buffers
                    .iter()
                    .filter(|(_, u)| u.group == g)
                    .map(|(b, u)| wgpu::BindGroupEntry {
                        binding: u.binding,
                        resource: b.as_entire_binding(),
                    })
                    .collect();
                for t in program.textures.iter().filter(|t| t.group == g) {
                    let view = self.images.get(&t.name).unwrap_or(&self.sample);
                    entries.push(wgpu::BindGroupEntry {
                        binding: t.binding,
                        resource: wgpu::BindingResource::TextureView(view),
                    });
                }
                for &(_, binding) in program.samplers.iter().filter(|s| s.0 == g) {
                    entries.push(wgpu::BindGroupEntry {
                        binding,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    });
                }
                if let (3, Some(b)) = (g, oxide_view) {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 0,
                        resource: b.as_entire_binding(),
                    });
                }
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &layouts[g as usize],
                    entries: &entries,
                })
            })
            .collect()
    }

    fn compile(&mut self, program: Program) -> Result<(), String> {
        self.compiled = None;
        let device = &self.device;
        let own_vertex = program.vertex.is_none();
        if program.native
            && !device
                .features()
                .contains(wgpu::Features::PASSTHROUGH_SHADERS)
        {
            return Err("This GPU doesn't take shaders in its own language here: Metal shaders are drawn on macOS.".into());
        }
        // A native source through the platform's compiler first, for its
        // errors in its own words (wgpu says only that it failed).
        if program.native {
            check_native(&program.fragment.source)?;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        // A native source's compile errors are the platform compiler's,
        // reported as internal errors.
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let (vertex, fragment) = if program.native {
            let Some(v) = &program.vertex else {
                return Err("A native program brings its own vertex function.".into());
            };
            let entry = |name: &str| wgpu::PassthroughShaderEntryPoint {
                name: name.to_string().into(),
                workgroup_size: (0, 0, 0),
            };
            // SAFETY: the source goes to the platform's compiler as it is;
            // its errors come back through the error scope. Its buffer
            // slots are the layout's (D-556).
            let module = unsafe {
                device.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                    label: Some("preview (native)"),
                    entry_points: vec![entry(&v.entry), entry(&program.fragment.entry)].into(),
                    msl: Some(program.fragment.source.clone().into()),
                    ..Default::default()
                })
            };
            (module.clone(), module)
        } else {
            let fragment = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("preview fragment"),
                source: wgpu::ShaderSource::Wgsl(program.fragment.source.clone().into()),
            });
            let vertex = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("preview vertex"),
                source: wgpu::ShaderSource::Wgsl(
                    program
                        .vertex
                        .as_ref()
                        .map_or(OXIDE_VERTEX.to_string(), |v| v.source.clone())
                        .into(),
                ),
            });
            (vertex, fragment)
        };
        let vertex_entry = program
            .vertex
            .as_ref()
            .map_or("oxide_vertex".to_string(), |v| v.entry.clone());
        // The layout: groups 0 to 3, each buffer visible to both stages.
        let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let mut layouts = Vec::new();
        for g in 0..4u32 {
            let mut entries: Vec<wgpu::BindGroupLayoutEntry> = program
                .uniforms
                .iter()
                .filter(|u| u.group == g)
                .map(|u| wgpu::BindGroupLayoutEntry {
                    binding: u.binding,
                    visibility,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            for t in program.textures.iter().filter(|t| t.group == g) {
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: t.binding,
                    visibility,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                });
            }
            for &(_, binding) in program.samplers.iter().filter(|s| s.0 == g) {
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                });
            }
            if g == 3 && own_vertex {
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                });
            }
            layouts.push(
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: None,
                    entries: &entries,
                }),
            );
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("preview"),
            bind_group_layouts: &layouts.iter().map(Some).collect::<Vec<_>>(),
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2,
            3 => Float32x3
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("preview"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &vertex,
                entry_point: Some(&vertex_entry),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: (VERTEX_FLOATS * 4) as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fragment,
                entry_point: Some(&program.fragment.entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        // Buffers and groups.
        let buffers: Vec<(wgpu::Buffer, UniformBuffer)> = program
            .uniforms
            .iter()
            .map(|u| {
                let b = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&u.name),
                    size: u.size.max(16).next_multiple_of(16) as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                (b, u.clone())
            })
            .collect();
        let oxide_view = own_vertex.then(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("oxide view"),
                size: 128,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let groups = self.groups(&program, &layouts, &buffers, oxide_view.as_ref());
        let internal = block_on(internal.pop());
        let validation = block_on(scope.pop());
        if let Some(e) = internal.or(validation) {
            return Err(e.to_string());
        }
        self.compiled = Some(Compiled {
            program,
            pipeline,
            layouts,
            groups,
            buffers,
            oxide_view,
        });
        Ok(())
    }

    fn render(&mut self, view: &View) -> Option<Frame> {
        let compiled = self.compiled.as_ref()?;
        let (w, h) = (view.size.0.clamp(1, 8192), view.size.1.clamp(1, 8192));
        if self.target.as_ref().is_none_or(|t| (t.0, t.1) != (w, h)) {
            let texture = |format, usage, sample_count| {
                self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("preview target"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            self.target = Some((
                w,
                h,
                texture(COLOR, wgpu::TextureUsages::RENDER_ATTACHMENT, SAMPLES),
                texture(
                    COLOR,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    1,
                ),
                texture(DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT, SAMPLES),
            ));
        }
        let matrices = Matrices::new(view, (w, h));
        for (buffer, u) in &compiled.buffers {
            let bytes = fill(u, view, &matrices, (w, h), compiled.program.y_up);
            self.queue.write_buffer(buffer, 0, &bytes);
        }
        if let Some(b) = &compiled.oxide_view {
            let mut bytes = Vec::with_capacity(128);
            for m in [matrices.mvp, matrices.model] {
                for v in m {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
            self.queue.write_buffer(b, 0, &bytes);
        }
        let (_, _, samples, color, depth) = self.target.as_ref()?;
        let samples_view = samples.create_view(&Default::default());
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let up = usize::from(compiled.program.y_up);
        let mesh = match view.mesh {
            Mesh::Plane => &self.plane[up],
            Mesh::Sphere => &self.sphere[up],
        };
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let bg = view.background;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &samples_view,
                    depth_slice: None,
                    resolve_target: Some(&color_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg[0] as f64,
                            g: bg[1] as f64,
                            b: bg[2] as f64,
                            a: bg[3] as f64,
                        }),
                        // Only the resolved picture is kept.
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&compiled.pipeline);
            for (i, g) in compiled.groups.iter().enumerate() {
                pass.set_bind_group(i as u32, g, &[]);
            }
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        if let Some(e) = block_on(scope.pop()) {
            eprintln!("shader preview: {e}");
            return None;
        }
        let pixels = read_back(&self.device, &self.queue, color);
        Some(Frame {
            width: w,
            height: h,
            pixels: pixels.into(),
            dirty: None,
        })
    }
}

/// A native source compiled by the platform (macOS: Metal), its errors in
/// the compiler's own words (`program_source:12:5: error: …`).
#[cfg(target_os = "macos")]
fn check_native(source: &str) -> Result<(), String> {
    use objc2_foundation::NSString;
    use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};
    let Some(device) = MTLCreateSystemDefaultDevice() else {
        return Ok(());
    };
    device
        .newLibraryWithSource_options_error(&NSString::from_str(source), None)
        .map(|_| ())
        .map_err(|e| e.localizedDescription().to_string())
}

#[cfg(not(target_os = "macos"))]
fn check_native(_source: &str) -> Result<(), String> {
    Ok(())
}

/// A compiler's message as errors on their lines: the Metal compiler's
/// `program_source:12:5: error: …` lines each on line 12, column 5 (each
/// with its notes after it); anything else, one error at the start.
fn native_errors(message: &str) -> Vec<CompileError> {
    let mut out: Vec<CompileError> = Vec::new();
    for line in message.lines() {
        let placed = line
            .find("program_source:")
            .map(|i| &line[i + "program_source:".len()..])
            .and_then(|rest| {
                let mut parts = rest.splitn(4, ':');
                let l: usize = parts.next()?.trim().parse().ok()?;
                let c: usize = parts.next()?.trim().parse().ok()?;
                let kind = parts.next()?.trim().to_string();
                let text = parts.next()?.trim().to_string();
                Some((l, c, kind, text))
            });
        match placed {
            Some((l, c, kind, text)) if kind == "error" => out.push(CompileError {
                line: l.saturating_sub(1),
                column: c.saturating_sub(1),
                length: 1,
                message: text,
            }),
            _ => {}
        }
    }
    if out.is_empty() {
        out.push(CompileError::general(message.trim()));
    }
    out
}

/// The frame's matrices (column-major, as WGSL's).
struct Matrices {
    mvp: [f32; 16],
    model: [f32; 16],
    view: [f32; 16],
    projection: [f32; 16],
    /// The camera's place in the world.
    camera: [f32; 3],
}

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

impl Matrices {
    fn new(view: &View, (w, h): (u32, u32)) -> Self {
        match view.mesh {
            // The plane fills the picture, halfway into the depth range,
            // so a vertex stage can move it either way (by up to 2) and
            // stay in view.
            Mesh::Plane => {
                let mut projection = IDENTITY;
                projection[10] = 0.25;
                projection[14] = 0.5;
                Self {
                    mvp: projection,
                    model: IDENTITY,
                    view: IDENTITY,
                    projection,
                    // In front, looking at it.
                    camera: [0.0, 0.0, 1.0],
                }
            }
            Mesh::Sphere => {
                let model = mul(&rotate_x(view.pitch), &rotate_y(view.yaw));
                // Back far enough that the sphere fills about three
                // quarters of the picture's shorter side.
                let camera = translate(0.0, 0.0, -4.2);
                let aspect = w as f32 / h.max(1) as f32;
                let fov = 0.6_f32;
                // A tall picture: the field of view widened so the sphere
                // fits across.
                let fov = if aspect < 1.0 {
                    2.0 * ((fov / 2.0).tan() / aspect).atan()
                } else {
                    fov
                };
                let projection = perspective(fov, aspect, 0.1, 20.0);
                let mvp = mul(&projection, &mul(&camera, &model));
                Self {
                    mvp,
                    model,
                    view: camera,
                    projection,
                    camera: [-camera[12], -camera[13], -camera[14]],
                }
            }
        }
    }
}

/// `a × b`, column-major.
fn mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    out
}

fn rotate_y(a: f32) -> [f32; 16] {
    let (s, c) = a.sin_cos();
    [
        c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn rotate_x(a: f32) -> [f32; 16] {
    let (s, c) = a.sin_cos();
    [
        1.0, 0.0, 0.0, 0.0, 0.0, c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn translate(x: f32, y: f32, z: f32) -> [f32; 16] {
    let mut m = IDENTITY;
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

/// A right-handed perspective into wgpu's 0-to-1 depth.
fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let f = 1.0 / (fov_y / 2.0).tan();
    let mut m = [0.0; 16];
    m[0] = f / aspect;
    m[5] = f;
    m[10] = far / (near - far);
    m[11] = -1.0;
    m[14] = near * far / (near - far);
    m
}

/// A uniform buffer's bytes for this frame: built-ins by name, the user's
/// values, else 1s (a matrix: the identity).
fn fill(u: &UniformBuffer, view: &View, m: &Matrices, (w, h): (u32, u32), y_up: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; u.size.max(16).next_multiple_of(16) as usize];
    for f in &u.fields {
        let mouse_y = if y_up {
            h as f32 - view.mouse[1]
        } else {
            view.mouse[1]
        };
        let numbers: Vec<f32> = match builtin(&f.name) {
            Some(Builtin::Time) => vec![view.time],
            Some(Builtin::Frame) => vec![view.frame as f32],
            Some(Builtin::Resolution) => vec![w as f32, h as f32, 1.0],
            Some(Builtin::Mouse) => vec![view.mouse[0], mouse_y, view.mouse[2], 0.0],
            Some(Builtin::Mvp) => m.mvp.to_vec(),
            Some(Builtin::Model) => m.model.to_vec(),
            Some(Builtin::ViewMatrix) => m.view.to_vec(),
            Some(Builtin::Projection) => m.projection.to_vec(),
            Some(Builtin::ModelView) => mul(&m.view, &m.model).to_vec(),
            // The model-view's rotation (it has no scale): its inverse
            // transpose is itself. A 4×4 here; a `mat3` takes its corner.
            Some(Builtin::NormalMatrix) => {
                let mut n = mul(&m.view, &m.model);
                n[12] = 0.0;
                n[13] = 0.0;
                n[14] = 0.0;
                n.to_vec()
            }
            Some(Builtin::Camera) => m.camera.to_vec(),
            Some(Builtin::PixelRatio) => vec![view.scale],
            None => view
                .values
                .get(&f.name)
                .cloned()
                .unwrap_or_else(|| default_value(f.kind)),
        };
        write_field(&mut bytes, f, &numbers);
    }
    bytes
}

/// A user's field before it's set: 1 in every component, a matrix the
/// identity.
pub fn default_value(kind: FieldKind) -> Vec<f32> {
    match kind {
        FieldKind::Matrix { columns, rows } => (0..columns)
            .flat_map(|c| (0..rows).map(move |r| if c == r { 1.0 } else { 0.0 }))
            .collect(),
        k => vec![1.0; k.components()],
    }
}

/// `numbers` written into `bytes` at the field's offset, in its type. A
/// 4×4 source matrix fills a smaller matrix's columns from its own.
fn write_field(bytes: &mut [u8], f: &Field, numbers: &[f32]) {
    let at = f.offset as usize;
    let put = |bytes: &mut [u8], i: usize, scalar: Scalar, v: f32| {
        let b = match scalar {
            Scalar::F32 => v.to_le_bytes(),
            Scalar::I32 => (v.round() as i32).to_le_bytes(),
            Scalar::U32 => (v.round().max(0.0) as u32).to_le_bytes(),
        };
        if let Some(dst) = bytes.get_mut(i..i + 4) {
            dst.copy_from_slice(&b);
        }
    };
    let get = |i: usize| numbers.get(i).copied().unwrap_or(0.0);
    match f.kind {
        FieldKind::Scalar(s) => put(bytes, at, s, get(0)),
        FieldKind::Vector(n, s) => {
            for i in 0..n as usize {
                put(bytes, at + i * 4, s, get(i));
            }
        }
        FieldKind::Matrix { columns, rows } => {
            let stride = if rows == 2 { 8 } else { 16 };
            // From a 4×4 source when it's one (a built-in), else packed.
            let src_rows = if numbers.len() == 16 {
                4
            } else {
                rows as usize
            };
            for c in 0..columns as usize {
                for r in 0..rows as usize {
                    put(
                        bytes,
                        at + c * stride + r * 4,
                        Scalar::F32,
                        get(c * src_rows + r),
                    );
                }
            }
        }
    }
}

fn upload(device: &wgpu::Device, (vertices, indices): &(Vec<f32>, Vec<u32>)) -> MeshBuffers {
    use wgpu::util::DeviceExt;
    MeshBuffers {
        vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview mesh"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        }),
        indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview indices"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        }),
        count: indices.len() as u32,
    }
}

/// The plane: `n`×`n` quads over clip space (y up), facing the viewer; its
/// `uv` from the top left, as a fragment's position runs (`up`: from the
/// bottom left, as GL's).
fn plane_mesh(n: u32, up: bool) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            let (u, t) = (i as f32 / n as f32, j as f32 / n as f32);
            v.extend_from_slice(&[u * 2.0 - 1.0, 1.0 - t * 2.0, 0.0, 0.0, 0.0, 1.0]);
            v.extend_from_slice(&[u, if up { 1.0 - t } else { t }]);
            v.extend_from_slice(&gradient(u, t));
        }
    }
    (v, grid_indices(n, n))
}

/// A unit sphere: `around`×`down` quads, poles at ±y; `uv` around from the
/// back, down from the top (`up`: up from the bottom); normals outward.
fn sphere_mesh(around: u32, down: u32, up: bool) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    for j in 0..=down {
        let t = j as f32 / down as f32;
        let lat = std::f32::consts::PI * t;
        for i in 0..=around {
            let u = i as f32 / around as f32;
            let lon = std::f32::consts::TAU * u;
            let (x, y, z) = (lat.sin() * lon.sin(), lat.cos(), lat.sin() * lon.cos());
            v.extend_from_slice(&[x, y, z, x, y, z, u, if up { 1.0 - t } else { t }]);
            v.extend_from_slice(&gradient(u, t));
        }
    }
    (v, grid_indices(around, down))
}

/// The mesh's colour at `uv` (from the top left): four corners blended,
/// warm at the top, cool at the bottom.
fn gradient(u: f32, t: f32) -> [f32; 3] {
    const CORNERS: [[f32; 3]; 4] = [
        [1.0, 0.55, 0.2],
        [0.95, 0.3, 0.6],
        [0.2, 0.45, 1.0],
        [0.2, 0.85, 0.7],
    ];
    let lerp = |a: [f32; 3], b: [f32; 3], k: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k);
    lerp(
        lerp(CORNERS[0], CORNERS[1], u),
        lerp(CORNERS[2], CORNERS[3], u),
        t,
    )
}

/// The picture a texture samples until an image is chosen for it: the
/// mesh's gradient, soft light and dark blobs, and a fine grid with bright
/// dots where its lines cross, so blurs, refraction and tone all show.
fn sample_image(side: u32) -> Image {
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    let blobs = [
        (0.3, 0.3, 0.18, 0.35),
        (0.72, 0.4, 0.22, -0.3),
        (0.45, 0.78, 0.2, 0.25),
    ];
    for y in 0..side {
        for x in 0..side {
            let (u, t) = (
                (x as f32 + 0.5) / side as f32,
                (y as f32 + 0.5) / side as f32,
            );
            let mut c = gradient(u, t);
            for (bx, by, r, k) in blobs {
                let d2 = ((u - bx).powi(2) + (t - by).powi(2)) / (r * r);
                let w = (-d2).exp() * k;
                c = c.map(|v| v + w * if k > 0.0 { 1.0 - v } else { v });
            }
            let cell = side as f32 / 8.0;
            let (gx, gy) = (
                ((x as f32 + 0.5) / cell).fract(),
                ((y as f32 + 0.5) / cell).fract(),
            );
            let near = |f: f32| f.min(1.0 - f) * cell;
            let line = 1.0 - near(gx).min(near(gy)).min(1.0);
            let dot = (1.0 - (near(gx).hypot(near(gy)) / 3.0)).clamp(0.0, 1.0);
            c = c.map(|v| v * (1.0 - 0.35 * line) + dot * (1.0 - v));
            rgba.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
            rgba.push(255);
        }
    }
    Image {
        width: side,
        height: side,
        rgba: rgba.into(),
    }
}

/// An image as a texture the preview samples (straight RGBA8, not sRGB, as
/// WebGL's `RGBA`/`UNSIGNED_BYTE` is).
fn image_texture(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let (width, height) = (image.width.clamp(1, 8192), image.height.clamp(1, 8192));
    let size = (width * height * 4) as usize;
    let data: std::borrow::Cow<[u8]> =
        if image.rgba.len() >= size && (width, height) == (image.width, image.height) {
            (&image.rgba[..size]).into()
        } else {
            vec![0u8; size].into()
        };
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("preview image"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        )
        .create_view(&Default::default())
}

fn grid_indices(w: u32, h: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for j in 0..h {
        for i in 0..w {
            let a = j * (w + 1) + i;
            let b = a + w + 1;
            out.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    out
}

fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("preview readback"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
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
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).ok();
    let mapped = buffer.slice(..).get_mapped_range().expect("mapped range");
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let start = (y * row) as usize;
        out.extend_from_slice(&mapped[start..start + (w * 4) as usize]);
    }
    out
}

/// Block on a future on this thread (wgpu's are ready once polled).
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    pollster::block_on(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: &str = r"
struct P { time: f32, tint: vec3f }
@group(0) @binding(0) var<uniform> p: P;
@fragment fn fs(@location(0) uv: vec2f) -> @location(0) vec4f {
    return vec4f(p.tint.x, uv.x, 0.0, 1.0);
}";

    fn program(wgsl: &str) -> Program {
        Program {
            vertex: None,
            fragment: Stage {
                source: wgsl.into(),
                entry: "fs".into(),
            },
            uniforms: vec![UniformBuffer {
                name: "p".into(),
                group: 0,
                binding: 0,
                size: 32,
                fields: vec![
                    Field {
                        name: "time".into(),
                        offset: 0,
                        kind: FieldKind::Scalar(Scalar::F32),
                    },
                    Field {
                        name: "tint".into(),
                        offset: 16,
                        kind: FieldKind::Vector(3, Scalar::F32),
                    },
                ],
            }],
            ..Default::default()
        }
    }

    fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * f.width + x) * 4) as usize;
        [
            f.pixels[i],
            f.pixels[i + 1],
            f.pixels[i + 2],
            f.pixels[i + 3],
        ]
    }

    /// A fragment shader on OxIDE's plane: `uv` runs left to right, the
    /// user's `tint` starts at 1, then takes the view's value.
    #[test]
    fn a_fragment_shader_draws_on_the_plane() {
        let mut r = Renderer::new();
        r.compile(program(RED)).unwrap();
        let mut view = View {
            size: (64, 32),
            ..Default::default()
        };
        let f = r.render(&view).unwrap();
        assert_eq!((f.width, f.height), (64, 32));
        let (left, right) = (px(&f, 0, 16), px(&f, 63, 16));
        assert_eq!(left[0], 255, "tint starts at 1");
        assert!(left[1] < 8 && right[1] > 247, "uv.x: {left:?} {right:?}");
        view.values.insert("tint".into(), vec![0.0, 0.0, 0.0]);
        let f = r.render(&view).unwrap();
        assert_eq!(px(&f, 32, 16)[0], 0, "the user's value");
    }

    /// The sphere sits in the middle over the background; a broken
    /// program is an error, not a panic.
    #[test]
    fn the_sphere_and_errors() {
        let mut r = Renderer::new();
        r.compile(program(RED)).unwrap();
        let view = View {
            mesh: Mesh::Sphere,
            size: (64, 64),
            background: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        };
        let f = r.render(&view).unwrap();
        assert_eq!(px(&f, 1, 1), [0, 0, 255, 255], "the background");
        assert_eq!(px(&f, 32, 32)[0], 255, "the sphere");
        // The fragment wants a location its vertex stage doesn't give.
        let bad = "@fragment fn fs(@location(5) x: vec4f) -> @location(0) vec4f { return x; }";
        let mut p = program(bad);
        p.uniforms.clear();
        assert!(r.compile(p).is_err());
        assert!(r.render(&view).is_none(), "nothing to draw");
    }

    /// The sphere's outline is antialiased (D-1080): along the middle row,
    /// red sphere on blue, pixels between the two where it meets the
    /// background, not a hard step.
    #[test]
    fn the_sphere_s_edge_is_smooth() {
        let mut r = Renderer::new();
        r.compile(program(RED)).unwrap();
        let view = View {
            mesh: Mesh::Sphere,
            size: (128, 128),
            background: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        };
        let f = r.render(&view).unwrap();
        let blended = (0..128)
            .flat_map(|y| (0..128).map(move |x| (x, y)))
            .map(|(x, y)| px(&f, x, y))
            .filter(|p| (16..240).contains(&p[0]) && (16..240).contains(&p[2]))
            .count();
        assert!(blended > 20, "{blended} edge pixels blended");
    }

    /// Through its thread: a program with its own vertex stage compiles,
    /// a render lands in the surface, and each is reported with a wake.
    #[test]
    fn the_thread_compiles_renders_and_wakes() {
        let woke = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = woke.clone();
        let p = ShaderPreview::new(Arc::new(move || {
            w.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let wgsl = r"
struct P { mvp: mat4x4f }
@group(0) @binding(0) var<uniform> p: P;
@vertex fn vs(@location(0) pos: vec3f) -> @builtin(position) vec4f {
    return p.mvp * vec4f(pos, 1.0);
}
@fragment fn fs() -> @location(0) vec4f { return vec4f(0.0, 1.0, 0.0, 1.0); }";
        let program = Program {
            vertex: Some(Stage {
                source: wgsl.into(),
                entry: "vs".into(),
            }),
            fragment: Stage {
                source: wgsl.into(),
                entry: "fs".into(),
            },
            uniforms: vec![UniformBuffer {
                name: "p".into(),
                group: 0,
                binding: 0,
                size: 64,
                fields: vec![Field {
                    name: "mvp".into(),
                    offset: 0,
                    kind: FieldKind::Matrix {
                        columns: 4,
                        rows: 4,
                    },
                }],
            }],
            ..Default::default()
        };
        assert!(!program.animated());
        assert_eq!(program.user_fields().count(), 0, "mvp is a built-in");
        p.set_program(program);
        p.render(View {
            mesh: Mesh::Sphere,
            size: (40, 40),
            ..Default::default()
        });
        let mut events = Vec::new();
        // Making a device can take seconds while other tests use the GPU.
        for _ in 0..1000 {
            events.extend(p.take_events());
            if events.len() >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            events,
            [
                PreviewEvent::Compiled(Ok(())),
                PreviewEvent::Frame {
                    width: 40,
                    height: 40
                }
            ]
        );
        assert!(woke.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    }

    /// `cargo test --release -p oxide-render --lib shader_preview -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_a_frame() {
        let mut r = Renderer::new();
        r.compile(program(RED)).unwrap();
        let view = View {
            mesh: Mesh::Sphere,
            size: (1600, 1200),
            ..Default::default()
        };
        r.render(&view);
        let mut times: Vec<f64> = (0..30)
            .map(|_| {
                let t = std::time::Instant::now();
                r.render(&view).unwrap();
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        eprintln!(
            "1600x1200 sphere, rendered and read back: median {:.2} ms, worst {:.2} ms",
            times[15], times[29]
        );
    }

    /// A texture samples the sample picture until an image is set for
    /// it by name; `None` puts the sample back.
    #[test]
    fn textures_take_images_by_name() {
        let wgsl = r"
@group(0) @binding(1) var pic: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@fragment fn fs(@location(0) uv: vec2f) -> @location(0) vec4f {
    return textureSample(pic, smp, uv);
}";
        let program = Program {
            fragment: Stage {
                source: wgsl.into(),
                entry: "fs".into(),
            },
            textures: vec![TextureSlot {
                name: "pic".into(),
                group: 0,
                binding: 1,
            }],
            samplers: vec![(0, 2)],
            ..Default::default()
        };
        let mut r = Renderer::new();
        r.compile(program).unwrap();
        let view = View {
            size: (32, 32),
            ..Default::default()
        };
        let sample = r.render(&view).unwrap();
        // The sample's top is warm, its bottom cool.
        let (top, bottom) = (px(&sample, 16, 2), px(&sample, 16, 29));
        assert!(
            top[0] > top[2] && bottom[2] > bottom[0],
            "{top:?} {bottom:?}"
        );
        let green = Image {
            width: 2,
            height: 2,
            rgba: [0, 255, 0, 255].repeat(4).into(),
        };
        r.set_image("pic".into(), Some(green));
        assert_eq!(px(&r.render(&view).unwrap(), 16, 16), [0, 255, 0, 255]);
        r.set_image("pic".into(), None);
        assert_eq!(r.render(&view).unwrap().pixels, sample.pixels);
    }

    #[test]
    fn compilers_messages_are_placed() {
        let m = "Compilation failed: \n\nprogram_source:21:42: error: no member named 'nope' in 'Params'\n    float v = params.nope;\n";
        let e = native_errors(m);
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].line, e[0].column), (20, 41));
        assert_eq!(e[0].message, "no member named 'nope' in 'Params'");
        assert_eq!(native_errors("Validation Error")[0].line, 0);
    }

    #[test]
    fn builtins_by_name() {
        for (n, b) in [
            ("time", Builtin::Time),
            ("u_time", Builtin::Time),
            ("iTime", Builtin::Time),
            ("uResolution", Builtin::Resolution),
            ("u_mouse", Builtin::Mouse),
            ("model_view_projection", Builtin::Mvp),
            ("ModelMatrix", Builtin::Model),
            ("u_res", Builtin::Resolution),
            ("modelViewMatrix", Builtin::ModelView),
            ("normalMatrix", Builtin::NormalMatrix),
            ("cameraPosition", Builtin::Camera),
            ("u_dpr", Builtin::PixelRatio),
            ("pixelRatio", Builtin::PixelRatio),
        ] {
            assert_eq!(builtin(n), Some(b), "{n}");
        }
        for n in ["intensity", "tint", "uv_scale", "speed"] {
            assert_eq!(builtin(n), None, "{n}");
        }
    }

    /// A matrix's columns at their stride; integers rounded.
    #[test]
    fn fields_are_written_in_their_types() {
        let mut bytes = vec![0u8; 64];
        let m3 = Field {
            name: "m".into(),
            offset: 0,
            kind: FieldKind::Matrix {
                columns: 3,
                rows: 3,
            },
        };
        write_field(&mut bytes, &m3, &default_value(m3.kind));
        let f = |i: usize| f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        assert_eq!((f(0), f(4), f(16), f(20), f(40)), (1.0, 0.0, 0.0, 1.0, 1.0));
        let i = Field {
            name: "bands".into(),
            offset: 48,
            kind: FieldKind::Scalar(Scalar::I32),
        };
        write_field(&mut bytes, &i, &[2.6]);
        assert_eq!(i32::from_le_bytes(bytes[48..52].try_into().unwrap()), 3);
    }
}
