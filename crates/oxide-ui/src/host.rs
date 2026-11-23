//! Window host: owns the window, GPU surface, renderer and accessibility
//! adapter, and drives a [`View`] through the frame loop described in
//! docs/rendering.md §6.
//!
//! Phase 0 model (DECISIONS.md D-020): views own their state, receive raw
//! winit events, and repaint the whole scene each frame. There is no
//! element tree or layout engine yet; that's decided at the end of Phase 0.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oxide_render::{Color, GpuContext, Renderer, Scene, TextSystem};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::stats::FrameTimer;

/// `OXIDE_TRACE_STALLS=1`: report anything on the UI thread (a callback,
/// or waiting for a swapchain image) that takes longer than this.
const STALL: Duration = Duration::from_millis(20);

fn trace_stalls() -> bool {
    // (The first call also starts the stall clock.)
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_TRACE_STALLS").is_some())
}

/// `OXIDE_TRACE_FRAMES=1`: log each step of the frame loop with a
/// timestamp (input, redraw request, frame, damage, present).
fn trace_frames() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_TRACE_FRAMES").is_some())
}

fn trace(what: std::fmt::Arguments) {
    if trace_frames() {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let t = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
        eprintln!("{t:9.2} ms  {what}");
    }
}

fn report_stall(what: &str, since: Instant) {
    let d = since.elapsed();
    if d > STALL && trace_stalls() {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let t = START.get_or_init(Instant::now).elapsed().as_secs_f32();
        eprintln!(
            "stall at {t:.2} s: {what} took {:.1} ms",
            d.as_secs_f32() * 1000.0
        );
    }
}

/// A resize with no further `Resized` events for this long is over.
const RESIZE_SETTLE: Duration = Duration::from_millis(200);

/// Events delivered to the event loop from other threads.
#[derive(Debug)]
pub enum UiEvent {
    Accessibility(accesskit_winit::Event),
    /// A background thread has results for the view; see [`Waker`].
    Wake,
    /// A native menu item was chosen; the payload is its id.
    Menu(String),
}

/// Wakes the UI thread from any thread; the host then calls [`View::wake`].
/// Use it to tell the view that results are waiting in a channel.
#[derive(Clone)]
pub struct Waker(EventLoopProxy<UiEvent>);

impl Waker {
    pub fn wake(&self) {
        let _ = self.0.send_event(UiEvent::Wake);
    }
}

impl From<accesskit_winit::Event> for UiEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        Self::Accessibility(e)
    }
}

pub struct HostOptions {
    pub title: String,
    /// Logical px.
    pub size: (f64, f64),
    pub background: Color,
    /// Render one frame offscreen to this PNG and exit, without showing the
    /// window.
    pub snapshot: Option<PathBuf>,
    /// A transparent title bar over the content, with the traffic lights
    /// inset (macOS; D-111). The view keeps `Cx::titlebar_height` clear.
    pub transparent_titlebar: bool,
}

/// State a view can read and requests it can make while handling events or
/// updating.
pub struct Cx {
    pub window: Arc<Window>,
    /// Logical px.
    pub size: (f32, f32),
    pub scale: f32,
    /// Last cursor position in logical px.
    pub cursor: Option<(f32, f32)>,
    /// Frame timings (present intervals and CPU time).
    pub timer: FrameTimer,
    pub refresh_ms: f32,
    /// The window's title bar over the top of the content (logical px;
    /// 0 when it doesn't overlap, e.g. headless or other platforms).
    pub titlebar_height: f32,
    proxy: EventLoopProxy<UiEvent>,
    redraw: bool,
    exit: bool,
    a11y_dirty: bool,
}

impl Cx {
    pub fn request_redraw(&mut self) {
        self.redraw = true;
    }

    /// The accessibility tree changed; push an update after the next frame.
    pub fn accessibility_changed(&mut self) {
        self.a11y_dirty = true;
        self.redraw = true;
    }

    pub fn exit(&mut self) {
        self.exit = true;
    }

    pub fn waker(&self) -> Waker {
        Waker(self.proxy.clone())
    }

    /// Delivers a menu item id to [`View::menu_item`] on the UI thread.
    pub fn menu_sender(&self) -> impl Fn(String) + Send + Sync + 'static {
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        move |id| {
            if let Ok(p) = proxy.lock() {
                let _ = p.send_event(UiEvent::Menu(id));
            }
        }
    }
}

/// Everything a view needs to draw a frame.
pub struct PaintCx<'a> {
    pub scene: &'a mut Scene,
    pub text: &'a mut TextSystem,
    /// Logical px.
    pub size: (f32, f32),
    pub scale: f32,
    /// Ask for another frame at this time without animating continuously
    /// (e.g. caret blink). The earliest request wins.
    pub redraw_at: Option<Instant>,
    /// Retained views only (see [`View::retained_backbuffer`]): the back
    /// buffer has no valid contents, so the whole window must be drawn.
    pub full: bool,
    /// Retained views only: the rects this paint covered (logical px).
    /// `None` = everything; empty = nothing changed, so the host skips
    /// rendering *and* presenting.
    pub damage: Option<Vec<oxide_render::Rect>>,
    /// Retained views only: pixel moves (`scrollRect:by:`) to apply to the
    /// previous frame before rendering `damage`.
    pub blits: Vec<crate::kit::Blit>,
}

impl PaintCx<'_> {
    pub fn redraw_at(&mut self, at: Instant) {
        self.redraw_at = Some(self.redraw_at.map_or(at, |t| t.min(at)));
    }
}

pub trait View: 'static {
    /// Advance animations by `dt` seconds. Return true while anything is
    /// still moving; the host keeps producing frames until it returns false.
    fn update(&mut self, cx: &mut Cx, dt: f32) -> bool;

    fn paint(&mut self, cx: &mut PaintCx, ui: &Cx);

    /// Raw window input. Call `cx.request_redraw()` if anything changed.
    fn event(&mut self, cx: &mut Cx, event: &WindowEvent);

    /// The full accessibility tree for the current state.
    fn accessibility(&mut self, cx: &Cx) -> accesskit::TreeUpdate;

    /// A request from assistive technology (focus, click, expand, …).
    fn accessibility_action(&mut self, cx: &mut Cx, request: accesskit::ActionRequest);

    /// Opt into partial redraw: the host keeps a persistent back buffer,
    /// re-renders only `PaintCx::damage` into it, and copies it to the
    /// window. Views that repaint everything every frame leave this false.
    fn retained_backbuffer(&self) -> bool {
        false
    }

    /// Called on the UI thread after a [`Waker::wake`] from another thread.
    fn wake(&mut self, cx: &mut Cx) {
        let _ = cx;
    }

    /// A native menu item was chosen (see [`Cx::menu_sender`]).
    fn menu_item(&mut self, cx: &mut Cx, id: &str) {
        let _ = (cx, id);
    }

    /// The app is about to exit (window closed or Quit): last chance to
    /// save.
    fn will_exit(&mut self) {}
}

struct Gfx {
    gpu: GpuContext,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    text: TextSystem,
    scene: Scene,
    adapter: accesskit_winit::Adapter,
    /// Persistent back buffer for retained views (partial redraw), and a
    /// same-sized scratch texture for blits.
    backbuffer: Option<(wgpu::Texture, wgpu::TextureView)>,
    scratch: Option<wgpu::Texture>,
    /// The back buffer holds a frame not yet shown (acquire failed).
    present_pending: bool,
}

/// The title bar is IntelliJ's header's height, which follows the density
/// (D-188), and AppKit's own in full screen (D-190): after a paint or a
/// resize that changed which, remake it; the view sees its new height next
/// frame.
fn sync_title_bar(options: &HostOptions, title_bar: &mut f32, cx: &mut Cx) {
    let want = if cx.window.fullscreen().is_some() {
        0.0
    } else {
        crate::theme::metrics().header
    };
    if options.transparent_titlebar && want != *title_bar {
        *title_bar = want;
        cx.titlebar_height = crate::platform::set_title_bar(&cx.window, want);
        cx.window.request_redraw();
    }
}

struct Host<V: View> {
    view: V,
    /// The title bar's height as last made (D-188, D-190).
    title_bar: f32,
    options: HostOptions,
    proxy: EventLoopProxy<UiEvent>,
    gfx: Option<Gfx>,
    cx: Option<Cx>,
    last_frame: Instant,
    animating: bool,
    occluded: bool,
    /// Timed redraw requested by the last paint (see `PaintCx::redraw_at`).
    redraw_at: Option<Instant>,
    /// The back buffer holds a complete frame (retained views).
    backbuffer_valid: bool,
    /// While set, a live resize is (probably) in progress: presents are
    /// synchronized with Core Animation until this time passes.
    resizing_until: Option<Instant>,
    /// An animating frame had nothing to present, so it didn't wait for
    /// vsync: don't start the next one before this (one refresh later).
    paced_until: Option<Instant>,
    /// When the oldest input not yet shown on screen arrived, and the
    /// input-to-present latencies measured so far (`OXIDE_TRACE_STALLS`).
    input_at: Option<Instant>,
    input_latency: Vec<f32>,
    /// Like `input_at`, for key presses only (the cleanest signal).
    key_at: Option<Instant>,
    key_latency: Vec<f32>,
    /// Key presses as delivered: last press time, gaps between auto-repeats,
    /// and delays from a first press to its first repeat (ms).
    last_key: Option<Instant>,
    repeat_gaps: Vec<f32>,
    repeat_delays: Vec<f32>,
    /// Region re-rendered by the last presented frame (for stats/debug).
    pub(crate) last_damage: Option<Vec<oxide_render::Rect>>,
}

/// Open a window and run `view` until it exits.
pub fn run<V: View>(view: V, options: HostOptions) {
    let event_loop = EventLoop::<UiEvent>::with_user_event()
        .build()
        .expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut host = Host {
        view,
        title_bar: crate::theme::metrics().header,
        options,
        proxy: event_loop.create_proxy(),
        gfx: None,
        cx: None,
        last_frame: Instant::now(),
        animating: true,
        occluded: false,
        redraw_at: None,
        backbuffer_valid: false,
        resizing_until: None,
        paced_until: None,
        input_at: None,
        input_latency: Vec::new(),
        key_at: None,
        key_latency: Vec::new(),
        last_key: None,
        repeat_gaps: Vec::new(),
        repeat_delays: Vec::new(),
        last_damage: None,
    };
    event_loop.run_app(&mut host).expect("run app");
}

impl<V: View> Host<V> {
    fn init(&mut self, event_loop: &ActiveEventLoop) {
        // The AccessKit adapter must exist before the window is first shown.
        let attrs = Window::default_attributes()
            .with_title(self.options.title.clone())
            .with_inner_size(LogicalSize::new(self.options.size.0, self.options.size.1))
            .with_visible(false);
        // A transparent title bar over the content (D-111): the app draws
        // under it and keeps `titlebar_height` clear for the traffic lights.
        #[cfg(target_os = "macos")]
        let attrs = if self.options.transparent_titlebar {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attrs
                .with_titlebar_transparent(true)
                .with_fullsize_content_view(true)
                .with_title_hidden(true)
        } else {
            attrs
        };
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let titlebar_height = if self.options.transparent_titlebar {
            crate::platform::configure_window(&window)
        } else {
            0.0
        };
        let adapter = accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.proxy.clone(),
        );

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window.clone())
            .expect("create surface");
        let gpu = pollster::block_on(GpuContext::new(instance, Some(&surface)));
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .expect("surface unsupported by adapter");
        // sRGB-space blending; see DECISIONS.md D-009.
        config.format = config.format.remove_srgb_suffix();
        config.present_mode = wgpu::PresentMode::Fifo;
        // 3 (triple buffering) didn't reduce compositor-caused drops and
        // adds a frame of latency (D-060).
        config.desired_maximum_frame_latency = 2;
        if self.view.retained_backbuffer() {
            // The back buffer is copied into the swapchain image.
            config.usage |= wgpu::TextureUsages::COPY_DST;
        }
        surface.configure(&gpu.device, &config);
        crate::platform::configure_layer(&surface);

        let text = TextSystem::new();
        let renderer = Renderer::new(&gpu, config.format, &text);
        let scale = window.scale_factor() as f32;
        let refresh_ms = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .map_or(1000.0 / 60.0, |mhz| 1_000_000.0 / mhz as f32);

        self.cx = Some(Cx {
            window: window.clone(),
            size: (config.width as f32 / scale, config.height as f32 / scale),
            scale,
            cursor: None,
            timer: FrameTimer::new(),
            refresh_ms,
            titlebar_height,
            proxy: self.proxy.clone(),
            redraw: true,
            exit: false,
            a11y_dirty: true,
        });
        self.gfx = Some(Gfx {
            gpu,
            surface,
            config,
            renderer,
            text,
            scene: Scene::new(scale),
            adapter,
            backbuffer: None,
            scratch: None,
            present_pending: false,
        });

        if let Some(path) = self.options.snapshot.clone() {
            self.snapshot(&path);
            event_loop.exit();
            return;
        }
        window.set_visible(true);
        window.focus_window();
        window.request_redraw();
    }

    fn snapshot(&mut self, path: &std::path::Path) {
        let (cx, gfx) = (self.cx.as_mut().unwrap(), self.gfx.as_mut().unwrap());
        // Let the view settle its animations before capturing.
        for _ in 0..240 {
            if !self.view.update(cx, 1.0 / 60.0) {
                break;
            }
        }
        // `OXIDE_SNAPSHOT_WAIT=secs`: keep running frames and wakes that
        // long first (e.g. for a language server's results).
        if let Some(secs) = std::env::var("OXIDE_SNAPSHOT_WAIT")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
        {
            let start = Instant::now();
            let until = start + std::time::Duration::from_secs_f32(secs);
            // `OXIDE_SNAPSHOT_INPUT="action:ide.gotoClass;text:Todo;wait:500;action:insertNewline"`:
            // menu actions, typed text and clicks (`click:x,y`, logical
            // px), starting halfway through the wait; `wait:ms` runs the
            // rest that much later.
            let mut script: std::collections::VecDeque<String> =
                std::env::var("OXIDE_SNAPSHOT_INPUT")
                    .map(|s| s.split(';').map(str::to_string).collect())
                    .unwrap_or_default();
            let mut next_at = start + std::time::Duration::from_secs_f32(secs / 2.0);
            while Instant::now() < until {
                while Instant::now() >= next_at
                    && let Some(step) = script.pop_front()
                {
                    match step.split_once(':') {
                        Some(("action", a)) => self.view.menu_item(cx, a),
                        Some(("text", t)) => self.view.event(
                            cx,
                            &WindowEvent::Ime(winit::event::Ime::Commit(t.to_string())),
                        ),
                        // `click:x,y`: a left click at logical px, `rclick:x,y`
                        // a right one; `move:x,y` moves the mouse there
                        // (hover).
                        Some((kind @ ("click" | "rclick" | "move"), xy)) => {
                            let mut it = xy.split(',').map(|v| v.trim().parse::<f32>());
                            if let (Some(Ok(x)), Some(Ok(y))) = (it.next(), it.next()) {
                                cx.cursor = Some((x, y));
                                let device_id = winit::event::DeviceId::dummy();
                                let at = winit::dpi::PhysicalPosition::new(
                                    (x * cx.scale) as f64,
                                    (y * cx.scale) as f64,
                                );
                                self.view.event(
                                    cx,
                                    &WindowEvent::CursorMoved {
                                        device_id,
                                        position: at,
                                    },
                                );
                                let presses = if kind == "move" { 0 } else { 2 };
                                let button = if kind == "rclick" {
                                    winit::event::MouseButton::Right
                                } else {
                                    winit::event::MouseButton::Left
                                };
                                for state in [
                                    winit::event::ElementState::Pressed,
                                    winit::event::ElementState::Released,
                                ]
                                .into_iter()
                                .take(presses)
                                {
                                    self.view.event(
                                        cx,
                                        &WindowEvent::MouseInput {
                                            device_id,
                                            state,
                                            button,
                                        },
                                    );
                                }
                            }
                        }
                        Some(("wait", ms)) => {
                            next_at = Instant::now()
                                + std::time::Duration::from_millis(ms.parse().unwrap_or(0));
                        }
                        _ => eprintln!("OXIDE_SNAPSHOT_INPUT: can't do {step:?}"),
                    }
                }
                self.view.wake(cx);
                self.view.update(cx, 1.0 / 60.0);
                // Views do per-frame work when painted; the frames are
                // discarded.
                gfx.scene.clear(cx.scale);
                let mut pcx = PaintCx {
                    scene: &mut gfx.scene,
                    text: &mut gfx.text,
                    size: cx.size,
                    scale: cx.scale,
                    redraw_at: None,
                    full: true,
                    damage: None,
                    blits: Vec::new(),
                };
                self.view.paint(&mut pcx, cx);
                sync_title_bar(&self.options, &mut self.title_bar, cx);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        gfx.scene.clear(cx.scale);
        let mut pcx = PaintCx {
            scene: &mut gfx.scene,
            text: &mut gfx.text,
            size: cx.size,
            scale: cx.scale,
            redraw_at: None,
            full: true,
            damage: None,
            blits: Vec::new(),
        };
        self.view.paint(&mut pcx, cx);
        let size = (gfx.config.width, gfx.config.height);
        let rgba = gfx.renderer.snapshot(
            &gfx.gpu,
            &gfx.scene,
            &mut gfx.text,
            size,
            self.options.background,
        );
        let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create png"));
        let mut enc = png::Encoder::new(file, size.0, size.1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .and_then(|mut w| w.write_image_data(&rgba))
            .expect("write png");
        eprintln!("wrote {} ({}x{})", path.display(), size.0, size.1);
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let since = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        let (cx, gfx) = (self.cx.as_mut().unwrap(), self.gfx.as_mut().unwrap());
        // An animation's first step is one display frame, not the time
        // spent idle before it started (which once moved a tool window 80%
        // of the way in its first frame, D-109); later steps take the real
        // time, so a dropped frame doesn't slow it down.
        let dt = if self.animating {
            since
        } else {
            since.min(cx.refresh_ms / 1000.0)
        };

        let start = Instant::now();
        self.paced_until = None;
        self.animating = self.view.update(cx, dt);
        gfx.scene.clear(cx.scale);
        let retained = self.view.retained_backbuffer();
        let size = (gfx.config.width, gfx.config.height);
        if retained
            && gfx
                .backbuffer
                .as_ref()
                .is_none_or(|(t, _)| (t.width(), t.height()) != size)
        {
            let (texture, view) = gfx.renderer.create_target(&gfx.gpu, size);
            let (scratch, _) = gfx.renderer.create_target(&gfx.gpu, size);
            gfx.scratch = Some(scratch);
            gfx.backbuffer = Some((texture, view));
            gfx.present_pending = false;
            self.backbuffer_valid = false;
        }
        let mut pcx = PaintCx {
            scene: &mut gfx.scene,
            text: &mut gfx.text,
            size: cx.size,
            scale: cx.scale,
            redraw_at: None,
            full: !retained || !self.backbuffer_valid,
            damage: None,
            blits: Vec::new(),
        };
        self.view.paint(&mut pcx, cx);
        self.redraw_at = pcx.redraw_at;
        sync_title_bar(&self.options, &mut self.title_bar, cx);
        let blits = std::mem::take(&mut pcx.blits);
        let damage = if retained && self.backbuffer_valid {
            pcx.damage.take()
        } else {
            None
        };
        let build = start.elapsed();
        let damage_rects = damage.as_ref().map(Vec::len);

        // Retained views: re-render only the damaged region into the back
        // buffer. Nothing damaged and nothing pending means no GPU work and
        // no present at all.
        let mut encode_ms = 0.0;
        if retained {
            let (_, back) = gfx.backbuffer.as_ref().unwrap();
            let s = cx.scale;
            let scissors: Option<Vec<[u32; 4]>> = damage.as_ref().map(|rects| {
                rects
                    .iter()
                    .map(|r| {
                        let x0 = (r.x * s).floor().max(0.0) as u32;
                        let y0 = (r.y * s).floor().max(0.0) as u32;
                        let x1 = ((r.x + r.w) * s).ceil().max(0.0) as u32;
                        let y1 = ((r.y + r.h) * s).ceil().max(0.0) as u32;
                        [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
                    })
                    .filter(|[_, _, w, h]| *w > 0 && *h > 0)
                    .collect()
            });
            let empty = scissors.as_ref().is_some_and(|v| v.is_empty());
            // scrollRect:by: moves first, then the damage on top.
            if damage.is_some()
                && let (Some((target, _)), Some(scratch)) = (&gfx.backbuffer, &gfx.scratch)
            {
                for b in &blits {
                    let r = b.rect;
                    let x0 = (r.x * s).round().max(0.0) as u32;
                    let y0 = (r.y * s).round().max(0.0) as u32;
                    let x1 = ((r.x + r.w) * s).round().max(0.0) as u32;
                    let y1 = ((r.y + r.h) * s).round().max(0.0) as u32;
                    gfx.renderer.blit(
                        &gfx.gpu,
                        target,
                        scratch,
                        [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)],
                        (b.dx * s).round() as i32,
                        (b.dy * s).round() as i32,
                    );
                }
            }
            if !empty {
                let stats = gfx.renderer.render_region(
                    &gfx.gpu,
                    &gfx.scene,
                    &mut gfx.text,
                    back,
                    gfx.backbuffer.as_ref().map(|(t, _)| t),
                    size,
                    damage.is_none().then_some(self.options.background),
                    scissors.as_deref(),
                );
                encode_ms = stats.encode_ms;
                if stats.needs_redraw {
                    cx.redraw = true;
                }
                self.backbuffer_valid = true;
                gfx.present_pending = true;
                self.last_damage = damage;
            }
            trace(format_args!(
                "frame: damage {:?}, present pending {}",
                damage_rects, gfx.present_pending
            ));
            if !gfx.present_pending {
                // Nothing to show, so no vsync wait: pace the animation to
                // the display instead of spinning (D-060).
                if self.animating {
                    self.paced_until =
                        Some(start + Duration::from_secs_f32(cx.refresh_ms / 1000.0));
                }
                return;
            }
        }

        // Blocks until a swapchain image is free (vsync); excluded from CPU time.
        let acquire = Instant::now();
        let texture = gfx.surface.get_current_texture();
        report_stall("acquiring a swapchain image", acquire);
        let texture = match texture {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Occluded => {
                self.occluded = true;
                cx.timer.pause();
                return;
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gfx.surface.configure(&gfx.gpu.device, &gfx.config);
                cx.redraw = true;
                return;
            }
            _ => return,
        };
        self.occluded = false;
        if retained {
            let (back, _) = gfx.backbuffer.as_ref().unwrap();
            let mut encoder =
                gfx.gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("present-copy"),
                    });
            encoder.copy_texture_to_texture(
                back.as_image_copy(),
                texture.texture.as_image_copy(),
                wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
            );
            gfx.gpu.queue.submit([encoder.finish()]);
            gfx.present_pending = false;
        } else {
            let view = texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let stats = gfx.renderer.render(
                &gfx.gpu,
                &gfx.scene,
                &mut gfx.text,
                &view,
                size,
                self.options.background,
            );
            encode_ms = stats.encode_ms;
            if stats.needs_redraw {
                cx.redraw = true;
            }
        }
        cx.window.pre_present_notify();
        gfx.gpu.queue.present(texture);
        trace(format_args!("present"));
        cx.timer
            .record(build + Duration::from_secs_f32(encode_ms / 1000.0));
        if let Some(at) = self.key_at.take()
            && trace_stalls()
        {
            self.key_latency.push(at.elapsed().as_secs_f32() * 1000.0);
        }
        if let Some(at) = self.input_at.take()
            && trace_stalls()
        {
            let ms = at.elapsed().as_secs_f32() * 1000.0;
            self.input_latency.push(ms);
            if ms > 25.0 {
                report_stall("input → present", at);
            }
        }

        if cx.a11y_dirty {
            cx.a11y_dirty = false;
            let view = &mut self.view;
            let t = Instant::now();
            gfx.adapter.update_if_active(|| view.accessibility(cx));
            report_stall("accessibility update", t);
        }
    }

    /// Apply requests the view made while handling an event.
    fn flush(&mut self, event_loop: &ActiveEventLoop) {
        let Some(cx) = self.cx.as_mut() else { return };
        if cx.exit {
            event_loop.exit();
            return;
        }
        if cx.redraw && !self.occluded {
            cx.redraw = false;
            trace(format_args!("request_redraw"));
            cx.window.request_redraw();
        }
    }
}

impl<V: View> ApplicationHandler<UiEvent> for Host<V> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_none() {
            self.init(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let t = Instant::now();
        // Inputs that should show on screen: presses, not releases.
        let input = match &event {
            WindowEvent::KeyboardInput { event: k, .. } => k.state.is_pressed(),
            WindowEvent::MouseInput { state, .. } => state.is_pressed(),
            WindowEvent::MouseWheel { .. } | WindowEvent::Ime(_) => true,
            _ => false,
        };
        if input && self.input_at.is_none() {
            self.input_at = Some(t);
        }
        if matches!(&event, WindowEvent::KeyboardInput { event: k, .. } if k.state.is_pressed())
            && self.key_at.is_none()
        {
            self.key_at = Some(t);
        }
        if let WindowEvent::KeyboardInput { event: k, .. } = &event
            && k.state.is_pressed()
            && trace_stalls()
        {
            if let Some(last) = self.last_key {
                let gap = (t - last).as_secs_f32() * 1000.0;
                if k.repeat {
                    // The first repeat follows the initial delay.
                    if self.repeat_gaps.is_empty() || gap > 300.0 {
                        self.repeat_delays.push(gap);
                    } else {
                        self.repeat_gaps.push(gap);
                    }
                }
            }
            self.last_key = Some(t);
        }
        if input || matches!(event, WindowEvent::RedrawRequested) {
            trace(format_args!(
                "event {}",
                format!("{event:?}").chars().take(60).collect::<String>()
            ));
        }
        let name =
            trace_stalls().then(|| format!("{event:?}").chars().take(40).collect::<String>());
        self.window_event_inner(event_loop, id, event);
        if let Some(name) = name {
            report_stall(&format!("window event {name}"), t);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UiEvent) {
        let t = Instant::now();
        trace(format_args!(
            "user event {}",
            format!("{event:?}").chars().take(40).collect::<String>()
        ));
        let name =
            trace_stalls().then(|| format!("{event:?}").chars().take(40).collect::<String>());
        self.user_event_inner(event_loop, event);
        if let Some(name) = name {
            report_stall(&format!("user event {name}"), t);
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        self.new_events_inner(event_loop, cause);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.about_to_wait_inner(event_loop);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.view.will_exit();
        if trace_stalls() && !self.repeat_gaps.is_empty() {
            let g = crate::stats::Summary::of(&self.repeat_gaps);
            let d = crate::stats::Summary::of(&self.repeat_delays);
            eprintln!(
                "key auto-repeat as delivered: {} repeats, interval p50 {:.1} p95 {:.1} max {:.1} ms; first-repeat delay p50 {:.0} ms",
                g.count, g.p50, g.p95, g.max, d.p50
            );
        }
        if trace_stalls() && !self.key_latency.is_empty() {
            let s = crate::stats::Summary::of(&self.key_latency);
            eprintln!(
                "key press → present: {} presses, p50 {:.1} p95 {:.1} p99 {:.1} max {:.1} ms",
                s.count, s.p50, s.p95, s.p99, s.max
            );
        }
        if trace_stalls() && !self.input_latency.is_empty() {
            let s = crate::stats::Summary::of(&self.input_latency);
            eprintln!(
                "input → present: {} inputs, p50 {:.1} p95 {:.1} p99 {:.1} max {:.1} ms",
                s.count, s.p50, s.p95, s.p99, s.max
            );
        }
    }
}

impl<V: View> Host<V> {
    fn window_event_inner(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: WindowEvent,
    ) {
        let mut resized = false;
        let (Some(cx), Some(gfx)) = (self.cx.as_mut(), self.gfx.as_mut()) else {
            return;
        };
        gfx.adapter.process_event(&cx.window, &event);
        match &event {
            WindowEvent::CloseRequested => cx.exit = true,
            WindowEvent::Resized(size) => {
                sync_title_bar(&self.options, &mut self.title_bar, cx);
                gfx.config.width = size.width.max(1);
                gfx.config.height = size.height.max(1);
                gfx.surface.configure(&gfx.gpu.device, &gfx.config);
                cx.size = (
                    gfx.config.width as f32 / cx.scale,
                    gfx.config.height as f32 / cx.scale,
                );
                cx.accessibility_changed();
                // Live resize (D-048): present in Core Animation's
                // transaction while resizing, and draw synchronously below,
                // so the new size and the new frame appear together.
                if self.resizing_until.is_none() {
                    crate::platform::set_presents_with_transaction(&gfx.surface, true);
                }
                self.resizing_until = Some(Instant::now() + RESIZE_SETTLE);
                resized = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                cx.scale = *scale_factor as f32;
                cx.accessibility_changed();
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = *occluded;
                cx.timer.pause();
                cx.redraw = !occluded;
            }
            WindowEvent::CursorMoved { position, .. } => {
                cx.cursor = Some((position.x as f32 / cx.scale, position.y as f32 / cx.scale));
            }
            WindowEvent::CursorLeft { .. } => cx.cursor = None,
            WindowEvent::RedrawRequested => {
                self.frame();
                if !self.animating
                    && let Some(cx) = self.cx.as_mut()
                {
                    cx.timer.pause();
                }
            }
            _ => {}
        }
        if !matches!(event, WindowEvent::RedrawRequested)
            && let Some(cx) = self.cx.as_mut()
        {
            self.view.event(cx, &event);
        }
        if resized && !self.occluded {
            // Don't wait for RedrawRequested: by then AppKit has already
            // shown the resized window with the old (stretched) frame.
            self.frame();
        }
        self.flush(event_loop);
    }

    fn user_event_inner(&mut self, event_loop: &ActiveEventLoop, event: UiEvent) {
        let (Some(cx), Some(gfx)) = (self.cx.as_mut(), self.gfx.as_mut()) else {
            return;
        };
        match event {
            UiEvent::Accessibility(e) => match e.window_event {
                accesskit_winit::WindowEvent::InitialTreeRequested => {
                    let view = &mut self.view;
                    gfx.adapter.update_if_active(|| view.accessibility(cx));
                }
                accesskit_winit::WindowEvent::ActionRequested(request) => {
                    self.view.accessibility_action(cx, request);
                }
                accesskit_winit::WindowEvent::AccessibilityDeactivated => {}
            },
            UiEvent::Wake => self.view.wake(cx),
            UiEvent::Menu(id) => self.view.menu_item(cx, &id),
        }
        self.flush(event_loop);
    }

    fn new_events_inner(&mut self, _event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        // Occlusion poll: retry a frame each time the 100 ms timer fires.
        // Paced animation frames (see `paced_until`) resume the same way.
        if (self.occluded || self.animating)
            && matches!(cause, winit::event::StartCause::ResumeTimeReached { .. })
            && let Some(cx) = self.cx.as_ref()
        {
            cx.window.request_redraw();
        }
    }

    fn about_to_wait_inner(&mut self, event_loop: &ActiveEventLoop) {
        // wgpu reports `Occluded` from the window's occlusion state, which can
        // be briefly "hidden" right after the window is shown, and winit only
        // sends `Occluded(false)` if it saw the window become hidden. So
        // while occluded, poll at 10 Hz instead of waiting for an event that
        // may never come (DECISIONS.md D-022).
        if self.occluded {
            // Sleep 100 ms; `new_events` requests the retry when the timer
            // fires. (Requesting a redraw here would be delivered at once,
            // ignoring `WaitUntil`, and spin at 100% CPU.)
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(100),
            ));
            return;
        }
        // Leave live-resize mode once resize events stop. Returning early
        // here keeps the WaitUntil below from being overwritten, and the
        // blink/animation logic resumes next time round.
        if let Some(until) = self.resizing_until {
            if Instant::now() >= until {
                self.resizing_until = None;
                if let Some(gfx) = self.gfx.as_ref() {
                    crate::platform::set_presents_with_transaction(&gfx.surface, false);
                }
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(until));
                self.flush(event_loop);
                return;
            }
        }
        // Timed redraws (caret blink): sleep until due, then draw once.
        match self.redraw_at {
            Some(at) if !self.animating => {
                if Instant::now() >= at {
                    trace(format_args!("timed redraw due"));
                    self.redraw_at = None;
                    if let Some(cx) = self.cx.as_mut() {
                        cx.redraw = true;
                    }
                    event_loop.set_control_flow(ControlFlow::Wait);
                } else {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(at));
                }
            }
            _ => event_loop.set_control_flow(ControlFlow::Wait),
        }
        // Redraw on demand: keep producing frames only while animating.
        // A frame that presented nothing didn't block on vsync, so wait a
        // refresh for the next (`new_events` requests it); requesting it
        // now would spin (D-046, D-060).
        if self.animating && !self.occluded {
            if let Some(at) = self.paced_until.take() {
                event_loop.set_control_flow(ControlFlow::WaitUntil(at));
            } else if let Some(cx) = self.cx.as_mut() {
                trace(format_args!("animating: next frame"));
                cx.redraw = true;
            }
        }
        self.flush(event_loop);
    }
}
