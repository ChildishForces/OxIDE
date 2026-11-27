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

pub fn trace_stalls() -> bool {
    // (The first call also starts the stall clock.)
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_TRACE_STALLS").is_some())
}

/// When the process started, as near as the app can say: `main` calls
/// [`started`] first; otherwise the host's first use of it.
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

static HEADLESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this run is headless (`--snapshot`): its window is never seen,
/// and only what the renderer draws is in the picture.
pub fn headless() -> bool {
    HEADLESS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Mark the process's start, for `OXIDE_TRACE_STALLS`'s startup times
/// (call first thing in `main`).
pub fn started() {
    STARTED.get_or_init(Instant::now);
}

/// Milliseconds since [`started`].
fn since_start() -> f32 {
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f32() * 1000.0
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

/// How long a title bar zoom takes (D-356; about AppKit's own;
/// `motion::ZOOM`).
const ZOOM_SECS: f64 = crate::theme::motion::ZOOM.as_secs_f64();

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

/// Whether a wake is on its way to the UI thread: wakes in between merge
/// into it (D-360), so a burst of them (a watcher, a build's output) runs
/// [`View::wake`] once rather than once each, which kept the UI thread
/// busy for seconds. Cleared just before the view handles it, so a wake
/// sent while it does is never lost.
static WAKE_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Waker {
    pub fn wake(&self) {
        if !WAKE_PENDING.swap(true, std::sync::atomic::Ordering::AcqRel) {
            let _ = self.0.send_event(UiEvent::Wake);
        }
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
    pub background: crate::theme::Paint,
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
    /// A zoom for the host to run (D-358): from and to which frame
    /// (screen points). It steps the window's frame at the start of each
    /// frame and draws that frame at the new size, once.
    pub zoom: Option<(crate::platform::ScreenFrame, crate::platform::ScreenFrame)>,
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

    // ── Secondary windows (ADR 0013) ────────────────────────────────────

    /// Windows to open or close (checked after every callback).
    fn take_window_requests(&mut self) -> Vec<crate::kit::WindowRequest> {
        Vec::new()
    }

    /// The host made the native window for `id`.
    fn window_opened(&mut self, id: crate::kit::WinId, window: Arc<Window>) {
        let _ = (id, window);
    }

    /// Input and other events for a secondary window.
    fn window_event(&mut self, id: crate::kit::WinId, cx: &mut Cx, event: &WindowEvent) {
        let _ = (id, cx, event);
    }

    /// Draw a secondary window (retained, as the main one).
    fn window_paint(&mut self, id: crate::kit::WinId, cx: &mut PaintCx, ui: &Cx) {
        let _ = (id, cx, ui);
    }

    /// The secondary window with keyboard focus, if one has it (menus and
    /// snapshot input go there).
    fn key_window(&self) -> Option<crate::kit::WinId> {
        None
    }

    /// A secondary window has something to repaint.
    fn window_dirty(&self, id: crate::kit::WinId) -> bool {
        let _ = id;
        false
    }

    /// A secondary window's accessibility tree.
    fn window_accessibility(&mut self, id: crate::kit::WinId) -> Option<accesskit::TreeUpdate> {
        let _ = id;
        None
    }

    fn window_accessibility_action(
        &mut self,
        id: crate::kit::WinId,
        cx: &mut Cx,
        request: accesskit::ActionRequest,
    ) {
        let _ = (id, cx, request);
    }
}

/// The main window's content origin on screen (logical px), which
/// secondary windows' frames are relative to in snapshots.
fn screen_origin(window: &Window) -> (f32, f32) {
    let s = window.scale_factor();
    window.inner_position().map_or((0.0, 0.0), |p| {
        let p = p.to_logical::<f32>(s);
        (p.x, p.y)
    })
}

/// Headless (snapshots): note the windows the view opens and closes, and
/// give a new one focus, as the OS would.
fn take_snap_windows<V: View>(
    view: &mut V,
    cx: &mut Cx,
    windows: &mut Vec<(crate::kit::WinId, oxide_render::Rect)>,
) {
    for r in view.take_window_requests() {
        match r {
            crate::kit::WindowRequest::Open(id, spec) => {
                // An overlay's window never takes the focus (D-427).
                if !matches!(spec.style, crate::kit::WindowStyle::Overlay { .. }) {
                    view.event(cx, &WindowEvent::Focused(false));
                    view.window_event(id, cx, &WindowEvent::Focused(true));
                }
                windows.push((id, spec.frame));
            }
            crate::kit::WindowRequest::Close(id) => {
                windows.retain(|w| w.0 != id);
                view.event(cx, &WindowEvent::Focused(true));
            }
        }
    }
}

fn write_png(path: &std::path::Path, size: (u32, u32), rgba: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create png"));
    let mut enc = png::Encoder::new(file, size.0, size.1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(rgba))
        .expect("write png");
    eprintln!("wrote {} ({}x{})", path.display(), size.0, size.1);
}

/// A secondary window's surface and buffers (ADR 0013).
struct Secondary {
    id: crate::kit::WinId,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    scene: Scene,
    adapter: accesskit_winit::Adapter,
    backbuffer: Option<(wgpu::Texture, wgpu::TextureView)>,
    backbuffer_valid: bool,
    /// Timed redraw it asked for.
    redraw_at: Option<Instant>,
    /// The size its system shadow was last worked out for (from its
    /// pixels' shape).
    shadow_size: (u32, u32),
    /// The corner radius its window's shape was given (D-443): its body's,
    /// the quad that fills it.
    corner: Option<f32>,
    /// A titled window (D-324): opaque, the system's frame and shadow.
    titled: bool,
    /// An overlay's window (D-427): closing it gives no focus back (it
    /// never took it).
    overlay: bool,
    /// Since when its surface has read as occluded (retries stop after a
    /// second).
    occluded_since: Option<Instant>,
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
/// The corner radius of a borderless window's body (D-443): the opaque,
/// unblurred quad filling its `w` × `h` (logical px, the window's size
/// rounded up to device px). `None` if nothing fills it.
fn body_radius(scene: &Scene, w: f32, h: f32) -> Option<f32> {
    scene
        .quads()
        .find(|q| {
            q.blur == 0.0
                && q.background.a >= 0.99
                && q.bounds.x.abs() < 0.5
                && q.bounds.y.abs() < 0.5
                && (q.bounds.w - w).abs() < 1.0
                && (q.bounds.h - h).abs() < 1.0
        })
        .map(|q| q.corner_radius)
        .filter(|&r| r > 0.0)
}

fn sync_title_bar(options: &HostOptions, title_bar: &mut f32, cx: &mut Cx) {
    let want = if cx.window.fullscreen().is_some() {
        0.0
    } else {
        crate::theme::metrics().header
    };
    if options.transparent_titlebar && want != *title_bar {
        *title_bar = want;
        let made = crate::platform::set_title_bar(&cx.window, want);
        // Full screen: AppKit's bar slides over the content when the
        // mouse is at the top; the app's header keeps its own height
        // (D-284).
        cx.titlebar_height = if want > 0.0 {
            made
        } else {
            crate::theme::metrics().header
        };
        cx.window.request_redraw();
    }
}

struct Host<V: View> {
    view: V,
    /// Secondary windows (ADR 0013).
    windows: Vec<Secondary>,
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
    /// A zoom under way (D-358): since when, from and to which frame.
    zooming: Option<(
        Instant,
        crate::platform::ScreenFrame,
        crate::platform::ScreenFrame,
    )>,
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
    /// When the main window was first shown (see `about_to_wait_inner`).
    shown_at: Option<Instant>,
    /// The text system, being made on a thread from the start (D-206).
    text: Option<std::thread::JoinHandle<TextSystem>>,
}

/// Open a window and run `view` until it exits.
pub fn run<V: View>(view: V, options: HostOptions) {
    HEADLESS.store(
        options.snapshot.is_some(),
        std::sync::atomic::Ordering::Relaxed,
    );
    if trace_stalls() {
        eprintln!("startup: host starts at {:.0} ms", since_start());
    }
    let event_loop = EventLoop::<UiEvent>::with_user_event()
        .build()
        .expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut host = Host {
        view,
        windows: Vec::new(),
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
        zooming: None,
        paced_until: None,
        input_at: None,
        input_latency: Vec::new(),
        key_at: None,
        key_latency: Vec::new(),
        last_key: None,
        repeat_gaps: Vec::new(),
        repeat_delays: Vec::new(),
        last_damage: None,
        shown_at: None,
        text: std::thread::Builder::new()
            .name("fonts".into())
            .spawn(TextSystem::new)
            .ok(),
    };
    event_loop.run_app(&mut host).expect("run app");
}

impl<V: View> Host<V> {
    fn init(&mut self, event_loop: &ActiveEventLoop) {
        if trace_stalls() {
            eprintln!("startup: event loop running at {:.0} ms", since_start());
        }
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
        if trace_stalls() {
            eprintln!("startup: window made at {:.0} ms", since_start());
        }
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
        if trace_stalls() {
            eprintln!("startup: GPU ready at {:.0} ms", since_start());
        }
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

        // Made on a thread while macOS launched the app (fonts: ~26 ms).
        let text = self
            .text
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default();
        let renderer = Renderer::new(&gpu, config.format, &text);
        if trace_stalls() {
            eprintln!("startup: renderer ready at {:.0} ms", since_start());
        }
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
            zoom: None,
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
        self.shown_at = Some(Instant::now());
    }

    fn snapshot(&mut self, path: &std::path::Path) {
        let (cx, gfx) = (self.cx.as_mut().unwrap(), self.gfx.as_mut().unwrap());
        // Secondary windows the view opened (ADR 0013): no native windows
        // headless; drawn into the snapshot where they'd be.
        let mut snap_windows: Vec<(crate::kit::WinId, oxide_render::Rect)> = Vec::new();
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
            // px), `blur` and `focus` (the window to the background and
            // back), starting halfway through the wait; `wait:ms` runs the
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
                        // Typing goes to the window with focus (ADR 0013).
                        Some(("text", t)) => {
                            let e = WindowEvent::Ime(winit::event::Ime::Commit(t.to_string()));
                            match self.view.key_window() {
                                Some(id) => self.view.window_event(id, cx, &e),
                                None => self.view.event(cx, &e),
                            }
                        }
                        // `click:x,y`: a left click at logical px, `rclick:x,y`
                        // a right one; `move:x,y` moves the mouse there
                        // (hover, or a drag while pressed); `press:x,y` and
                        // `release:x,y` the left button's halves (a drag,
                        // D-344).
                        Some((kind @ ("click" | "rclick" | "move" | "press" | "release"), xy)) => {
                            let mut it = xy.split(',').map(|v| v.trim().parse::<f32>());
                            let states: &[winit::event::ElementState] = match kind {
                                "move" => &[],
                                "press" => &[winit::event::ElementState::Pressed],
                                "release" => &[winit::event::ElementState::Released],
                                _ => &[
                                    winit::event::ElementState::Pressed,
                                    winit::event::ElementState::Released,
                                ],
                            };
                            if let (Some(Ok(x)), Some(Ok(y))) = (it.next(), it.next()) {
                                // In a secondary window: its own
                                // coordinates (its scale is 1 headless).
                                let origin = screen_origin(&cx.window);
                                let inside = snap_windows.iter().rev().find(|(_, f)| {
                                    let (rx, ry) = (f.x - origin.0, f.y - origin.1);
                                    x >= rx && x < rx + f.w && y >= ry && y < ry + f.h
                                });
                                if let Some(&(id, f)) = inside {
                                    let device_id = winit::event::DeviceId::dummy();
                                    let (lx, ly) = (x - (f.x - origin.0), y - (f.y - origin.1));
                                    self.view.window_event(
                                        id,
                                        cx,
                                        &WindowEvent::CursorMoved {
                                            device_id,
                                            position: winit::dpi::PhysicalPosition::new(
                                                lx as f64, ly as f64,
                                            ),
                                        },
                                    );
                                    {
                                        for &state in states {
                                            self.view.window_event(
                                                id,
                                                cx,
                                                &WindowEvent::MouseInput {
                                                    device_id,
                                                    state,
                                                    button: if kind == "rclick" {
                                                        winit::event::MouseButton::Right
                                                    } else {
                                                        winit::event::MouseButton::Left
                                                    },
                                                },
                                            );
                                        }
                                    }
                                    continue;
                                }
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
                                let button = if kind == "rclick" {
                                    winit::event::MouseButton::Right
                                } else {
                                    winit::event::MouseButton::Left
                                };
                                for &state in states {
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
                        // `scroll:x,y,dy`: a trackpad's precise scroll of `dy`
                        // logical px (positive: towards the end) with the
                        // mouse at x,y.
                        Some(("scroll", rest)) => {
                            let v: Vec<f32> = rest
                                .split(',')
                                .filter_map(|v| v.trim().parse::<f32>().ok())
                                .collect();
                            if let [x, y, dy] = v[..] {
                                cx.cursor = Some((x, y));
                                let device_id = winit::event::DeviceId::dummy();
                                self.view.event(
                                    cx,
                                    &WindowEvent::CursorMoved {
                                        device_id,
                                        position: winit::dpi::PhysicalPosition::new(
                                            (x * cx.scale) as f64,
                                            (y * cx.scale) as f64,
                                        ),
                                    },
                                );
                                self.view.event(
                                    cx,
                                    &WindowEvent::MouseWheel {
                                        device_id,
                                        delta: winit::event::MouseScrollDelta::PixelDelta(
                                            winit::dpi::PhysicalPosition::new(
                                                0.0,
                                                -(dy * cx.scale) as f64,
                                            ),
                                        ),
                                        phase: winit::event::TouchPhase::Moved,
                                    },
                                );
                            }
                        }
                        // `drop:x,y,path`: a file dragged in from another app
                        // dropped at logical px (D-285), as winit reports it.
                        Some(("drop", rest)) => {
                            let mut it = rest.splitn(3, ',');
                            if let (Some(Ok(x)), Some(Ok(y)), Some(path)) = (
                                it.next().map(|v| v.trim().parse::<f32>()),
                                it.next().map(|v| v.trim().parse::<f32>()),
                                it.next(),
                            ) {
                                cx.cursor = Some((x, y));
                                self.view
                                    .event(cx, &WindowEvent::DroppedFile(path.trim().into()));
                            }
                        }
                        // `blur` and `focus`: the window goes to the
                        // background and comes back (D-249).
                        None if step == "blur" || step == "focus" => {
                            self.view.event(cx, &WindowEvent::Focused(step == "focus"));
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
                take_snap_windows(&mut self.view, cx, &mut snap_windows);
                // And the secondary windows (laid out, so clicks find
                // their widgets); these frames are discarded too.
                for &(id, f) in snap_windows.iter() {
                    let mut scene = Scene::new(cx.scale);
                    let mut pcx = PaintCx {
                        scene: &mut scene,
                        text: &mut gfx.text,
                        size: (f.w, f.h),
                        scale: cx.scale,
                        redraw_at: None,
                        full: true,
                        damage: None,
                        blits: Vec::new(),
                    };
                    self.view.window_paint(id, &mut pcx, cx);
                }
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
        let mut rgba = gfx.renderer.snapshot(
            &gfx.gpu,
            &gfx.scene,
            &mut gfx.text,
            size,
            self.options.background.get(),
        );
        // Secondary windows: each to its own image, and over the main one
        // where it sits (ADR 0013).
        take_snap_windows(&mut self.view, cx, &mut snap_windows);
        let origin = screen_origin(&cx.window);
        for &(id, f) in &snap_windows {
            let s = cx.scale;
            let mut scene = Scene::new(s);
            let mut pcx = PaintCx {
                scene: &mut scene,
                text: &mut gfx.text,
                size: (f.w, f.h),
                scale: s,
                redraw_at: None,
                full: true,
                damage: None,
                blits: Vec::new(),
            };
            self.view.window_paint(id, &mut pcx, cx);
            let wsize = ((f.w * s).round() as u32, (f.h * s).round() as u32);
            let img = gfx.renderer.snapshot(
                &gfx.gpu,
                &scene,
                &mut gfx.text,
                wsize,
                Color::rgba(0.0, 0.0, 0.0, 0.0),
            );
            let wpath = path.with_file_name(format!(
                "{}-window-{id}.png",
                path.file_stem()
                    .map_or("snapshot".into(), |s| s.to_string_lossy())
            ));
            write_png(&wpath, wsize, &img);
            let (ox, oy) = (
                ((f.x - origin.0) * s).round() as i64,
                ((f.y - origin.1) * s).round() as i64,
            );
            for y in 0..wsize.1 as i64 {
                let ty = oy + y;
                if ty < 0 || ty >= size.1 as i64 {
                    continue;
                }
                for x in 0..wsize.0 as i64 {
                    let tx = ox + x;
                    if tx < 0 || tx >= size.0 as i64 {
                        continue;
                    }
                    let (si, ti) = (
                        ((y * wsize.0 as i64 + x) * 4) as usize,
                        ((ty * size.0 as i64 + tx) * 4) as usize,
                    );
                    // Premultiplied over: the window's margin is
                    // see-through.
                    let a = img[si + 3] as u32;
                    for c in 0..4 {
                        let d = rgba[ti + c] as u32;
                        rgba[ti + c] = (img[si + c] as u32 + d * (255 - a) / 255).min(255) as u8;
                    }
                }
            }
        }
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

        // A zoom (D-358): this frame's window frame first, its size taken
        // at once (not when AppKit's resize event comes), so this frame is
        // drawn once, at it, and presented with it (live resize's path).
        if let Some((from, to)) = cx.zoom.take() {
            self.zooming = Some((Instant::now(), from, to));
        }
        let zooming = if let Some((begun, from, to)) = self.zooming {
            let t = (begun.elapsed().as_secs_f64() / ZOOM_SECS).min(1.0);
            let e = f64::from(crate::theme::motion::EASE_TRAVEL.at(t as f32));
            let mut f = [0.0; 4];
            for i in 0..4 {
                f[i] = (from[i] + (to[i] - from[i]) * e).round();
            }
            crate::platform::set_window_frame(&cx.window, f);
            let size = cx.window.inner_size();
            if (size.width.max(1), size.height.max(1)) != (gfx.config.width, gfx.config.height) {
                gfx.config.width = size.width.max(1);
                gfx.config.height = size.height.max(1);
                gfx.surface.configure(&gfx.gpu.device, &gfx.config);
                cx.size = (
                    gfx.config.width as f32 / cx.scale,
                    gfx.config.height as f32 / cx.scale,
                );
                if self.resizing_until.is_none() {
                    crate::platform::set_presents_with_transaction(&gfx.surface, true);
                }
                self.resizing_until = Some(Instant::now() + RESIZE_SETTLE);
            }
            if t >= 1.0 {
                self.zooming = None;
            }
            true
        } else {
            false
        };
        let start = Instant::now();
        self.paced_until = None;
        self.animating = self.view.update(cx, dt) || zooming;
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
                    damage.is_none().then_some(self.options.background.get()),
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
                self.options.background.get(),
            );
            encode_ms = stats.encode_ms;
            if stats.needs_redraw {
                cx.redraw = true;
            }
        }
        cx.window.pre_present_notify();
        gfx.gpu.queue.present(texture);
        trace(format_args!("present"));
        if trace_stalls() {
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| {
                eprintln!("startup: first frame presented at {:.0} ms", since_start())
            });
        }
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

    /// Open and close the secondary windows the view asked for, and ask
    /// those with something to draw for a frame.
    fn sync_windows(&mut self, event_loop: &ActiveEventLoop) {
        for req in self.view.take_window_requests() {
            match req {
                crate::kit::WindowRequest::Open(id, spec) => self.open_window(event_loop, id, spec),
                crate::kit::WindowRequest::Close(id) => {
                    // Surface first, then the window; the IDE's window
                    // takes focus back.
                    let had = self.windows.len();
                    let overlay = self.windows.iter().any(|w| w.id == id && w.overlay);
                    for w in self.windows.iter().filter(|w| w.id == id) {
                        crate::platform::forget_title_bar(&w.window);
                        crate::platform::forget_corner_radius(&w.window);
                        if w.overlay {
                            crate::platform::forget_overlay(&w.window);
                        }
                    }
                    self.windows.retain(|w| w.id != id);
                    if self.windows.len() < had
                        && !overlay
                        && let Some(cx) = self.cx.as_ref()
                    {
                        cx.window.focus_window();
                    }
                }
            }
        }
        for w in &self.windows {
            if self.view.window_dirty(w.id) || w.redraw_at.is_some_and(|t| Instant::now() >= t) {
                w.window.request_redraw();
            }
        }
    }

    fn open_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: crate::kit::WinId,
        spec: crate::kit::WindowSpec,
    ) {
        let Some(gfx) = self.gfx.as_ref() else { return };
        let attrs = Window::default_attributes()
            .with_title(spec.title.clone())
            .with_inner_size(LogicalSize::new(spec.frame.w as f64, spec.frame.h as f64))
            .with_min_inner_size(LogicalSize::new(
                spec.min_size.0 as f64,
                spec.min_size.1 as f64,
            ))
            .with_position(winit::dpi::LogicalPosition::new(
                spec.frame.x as f64,
                spec.frame.y as f64,
            ))
            .with_visible(false);
        let titled = matches!(spec.style, crate::kit::WindowStyle::Titled { .. });
        let attrs = match spec.style {
            // As IntelliJ's popup windows (D-201): no system frame, the
            // view draws the popup edge to edge (its corners see-through),
            // and the system's shadow follows that shape
            // (`invalidate_shadow` after it draws). The window is just the
            // popup, so snapping and placement use its real edges. Moved
            // by the view's header (`drag_window`), resized by its edges
            // (`WindowFrame`).
            crate::kit::WindowStyle::Popup | crate::kit::WindowStyle::Overlay { .. } => {
                let attrs = attrs.with_decorations(false).with_transparent(true);
                #[cfg(target_os = "macos")]
                let attrs = {
                    use winit::platform::macos::WindowAttributesExtMacOS;
                    attrs.with_has_shadow(true)
                };
                attrs
            }
            // A titled window (D-324): the system's frame, its title bar
            // transparent over the content (which draws the header), the
            // zoom button off unless asked for.
            crate::kit::WindowStyle::Titled { maximizable, .. } => {
                use winit::window::WindowButtons;
                let buttons = if maximizable {
                    WindowButtons::all()
                } else {
                    WindowButtons::CLOSE | WindowButtons::MINIMIZE
                };
                let attrs = attrs.with_resizable(true).with_enabled_buttons(buttons);
                #[cfg(target_os = "macos")]
                let attrs = {
                    use winit::platform::macos::WindowAttributesExtMacOS;
                    attrs
                        .with_titlebar_transparent(true)
                        .with_fullsize_content_view(true)
                        .with_title_hidden(true)
                };
                attrs
            }
        };
        let Ok(window) = event_loop.create_window(attrs) else {
            eprintln!("can't open window {}", spec.title);
            return;
        };
        let window = Arc::new(window);
        match spec.style {
            crate::kit::WindowStyle::Popup => crate::platform::configure_popup(&window),
            crate::kit::WindowStyle::Overlay { hit_test } => {
                crate::platform::configure_popup(&window);
                let _ = window.set_cursor_hittest(hit_test);
            }
            crate::kit::WindowStyle::Titled { title_bar, .. } => {
                crate::platform::set_title_bar(&window, title_bar);
            }
        }
        let adapter = accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.proxy.clone(),
        );
        let Ok(surface) = gfx.gpu.instance.create_surface(window.clone()) else {
            eprintln!("can't draw window {}", spec.title);
            return;
        };
        let size = window.inner_size();
        let mut config = gfx.config.clone();
        config.width = size.width.max(1);
        config.height = size.height.max(1);
        // A popup's corners and shadow are see-through: a compositing
        // alpha mode (the renderer's output is premultiplied). A titled
        // window is opaque.
        let modes = surface.get_capabilities(&gfx.gpu.adapter).alpha_modes;
        let wanted: &[wgpu::CompositeAlphaMode] = if titled {
            &[wgpu::CompositeAlphaMode::Opaque]
        } else {
            &[
                wgpu::CompositeAlphaMode::PreMultiplied,
                wgpu::CompositeAlphaMode::PostMultiplied,
            ]
        };
        config.alpha_mode = wanted
            .iter()
            .copied()
            .find(|m| modes.contains(m))
            .unwrap_or(config.alpha_mode);
        surface.configure(&gfx.gpu.device, &config);
        crate::platform::configure_layer(&surface);
        let scale = window.scale_factor() as f32;
        self.view.window_opened(id, window.clone());
        let overlay = matches!(spec.style, crate::kit::WindowStyle::Overlay { .. });
        if let Some(main) = self.cx.as_ref() {
            if overlay {
                // A child of the IDE's window (which shows it): after the
                // accessibility adapter, which must come first.
                crate::platform::configure_overlay(&window, &main.window);
            } else {
                crate::platform::order_above(&window, &main.window);
            }
        }
        window.set_visible(true);
        // An overlay never takes the keys (D-427).
        if !overlay {
            window.focus_window();
        }
        window.request_redraw();
        self.windows.push(Secondary {
            id,
            window,
            surface,
            config,
            scene: Scene::new(scale),
            adapter,
            backbuffer: None,
            backbuffer_valid: false,
            redraw_at: None,
            shadow_size: (0, 0),
            corner: None,
            titled,
            overlay,
            occluded_since: None,
        });
    }

    /// Draw secondary window `i`: whole each time (see above), into its
    /// back buffer, then to the screen.
    fn frame_window(&mut self, i: usize) {
        let (Some(cx), Some(gfx)) = (self.cx.as_mut(), self.gfx.as_mut()) else {
            return;
        };
        let w = &mut self.windows[i];
        let scale = w.window.scale_factor() as f32;
        let size = (w.config.width, w.config.height);
        if w.backbuffer
            .as_ref()
            .is_none_or(|(t, _)| (t.width(), t.height()) != size)
        {
            w.backbuffer = Some(gfx.renderer.create_target(&gfx.gpu, size));
            w.backbuffer_valid = false;
        }
        w.scene.clear(scale);
        // Always whole: partial repaints would blend over its see-through
        // shadow and darken it (and the window is small).
        let mut pcx = PaintCx {
            scene: &mut w.scene,
            text: &mut gfx.text,
            size: (size.0 as f32 / scale, size.1 as f32 / scale),
            scale,
            redraw_at: None,
            full: true,
            damage: None,
            blits: Vec::new(),
        };
        self.view.window_paint(w.id, &mut pcx, cx);
        w.redraw_at = pcx.redraw_at;
        // A borderless window takes its shape from its body's corners
        // (D-443): macOS's outline and shadow from its alpha alone are
        // stair-stepped.
        if !w.titled {
            let corner = body_radius(&w.scene, size.0 as f32 / scale, size.1 as f32 / scale);
            if corner != w.corner {
                w.corner = corner;
                crate::platform::set_corner_radius(&w.window, corner);
            }
        }
        let Some((target, back)) = &w.backbuffer else {
            return;
        };
        let stats = gfx.renderer.render_region(
            &gfx.gpu,
            &w.scene,
            &mut gfx.text,
            back,
            Some(target),
            size,
            Some(Color::rgba(0.0, 0.0, 0.0, 0.0)),
            None,
        );
        if stats.needs_redraw {
            w.window.request_redraw();
        }
        w.backbuffer_valid = true;
        let texture = match w.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                w.surface.configure(&gfx.gpu.device, &w.config);
                w.backbuffer_valid = false;
                w.window.request_redraw();
                return;
            }
            // A window just shown reads as occluded for a moment (as the
            // main window's does, `about_to_wait_inner`): try again shortly,
            // for up to a second, then wait to be asked (D-427: a new
            // overlay's window drew nothing otherwise).
            wgpu::CurrentSurfaceTexture::Occluded | wgpu::CurrentSurfaceTexture::Timeout => {
                let now = Instant::now();
                let since = *w.occluded_since.get_or_insert(now);
                if now.duration_since(since) < Duration::from_secs(1) {
                    w.redraw_at = Some(now + Duration::from_millis(50));
                }
                return;
            }
            _ => return,
        };
        w.occluded_since = None;
        let mut encoder = gfx
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present-copy"),
            });
        encoder.copy_texture_to_texture(
            target.as_image_copy(),
            texture.texture.as_image_copy(),
            wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
        );
        gfx.gpu.queue.submit([encoder.finish()]);
        w.window.pre_present_notify();
        gfx.gpu.queue.present(texture);
        // A popup's shape (rounded corners) is in its pixels: the system
        // shadow follows once told, when the size changes.
        if !w.titled && w.shadow_size != size {
            w.shadow_size = size;
            crate::platform::invalidate_shadow(&w.window);
        }
        if cx.a11y_dirty
            && let Some(update) = self.view.window_accessibility(w.id)
        {
            w.adapter.update_if_active(|| update);
        }
    }

    /// An event for secondary window `i`.
    fn window_event_secondary(&mut self, i: usize, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_ref() else { return };
        let w = &mut self.windows[i];
        w.adapter.process_event(&w.window, &event);
        let id = w.id;
        match &event {
            WindowEvent::Resized(size) => {
                w.config.width = size.width.max(1);
                w.config.height = size.height.max(1);
                w.surface.configure(&gfx.gpu.device, &w.config);
                w.backbuffer_valid = false;
                w.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                self.frame_window(i);
                return;
            }
            _ => {}
        }
        if let Some(cx) = self.cx.as_mut() {
            self.view.window_event(id, cx, &event);
        }
    }

    /// Apply requests the view made while handling an event.
    fn flush(&mut self, event_loop: &ActiveEventLoop) {
        self.sync_windows(event_loop);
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
        // A secondary window's (ADR 0013).
        if let Some(i) = self.windows.iter().position(|w| w.window.id() == _id) {
            self.window_event_secondary(i, event);
            self.flush(event_loop);
            return;
        }
        let mut resized = false;
        let (Some(cx), Some(gfx)) = (self.cx.as_mut(), self.gfx.as_mut()) else {
            return;
        };
        gfx.adapter.process_event(&cx.window, &event);
        match &event {
            WindowEvent::CloseRequested => cx.exit = true,
            // Already this size (a zoom's frame applied it, D-358): drawn.
            WindowEvent::Resized(size)
                if (size.width.max(1), size.height.max(1))
                    == (gfx.config.width, gfx.config.height)
                    && self.zooming.is_some() => {}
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
            // A drag from another app moves no cursor events: where it is
            // now, for where it drops (D-277).
            WindowEvent::HoveredFile(_) | WindowEvent::DroppedFile(_) => {
                if let Some(pos) = crate::platform::mouse_in_window(&cx.window) {
                    cx.cursor = Some(pos);
                }
            }
            // Owned windows stay above the IDE's (ADR 0013): a pinned popup
            // doesn't drop behind it when it's clicked.
            WindowEvent::Focused(true) => {
                for w in &self.windows {
                    crate::platform::order_above(&w.window, &cx.window);
                }
            }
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
        if let UiEvent::Accessibility(e) = &event
            && let Some(w) = self
                .windows
                .iter_mut()
                .find(|w| w.window.id() == e.window_id)
        {
            match &e.window_event {
                accesskit_winit::WindowEvent::InitialTreeRequested => {
                    if let Some(update) = self.view.window_accessibility(w.id) {
                        w.adapter.update_if_active(|| update);
                    }
                }
                accesskit_winit::WindowEvent::ActionRequested(request) => {
                    self.view
                        .window_accessibility_action(w.id, cx, request.clone());
                }
                accesskit_winit::WindowEvent::AccessibilityDeactivated => {}
            }
            self.flush(event_loop);
            return;
        }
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
            UiEvent::Wake => {
                WAKE_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel);
                self.view.wake(cx)
            }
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
            // ignoring `WaitUntil`, and spin at 100% CPU.) In the first
            // second after the window is shown, every 8 ms: the first frame
            // is usually ready before macOS calls the window visible, and
            // waited up to 100 ms for this retry (D-206).
            let just_shown = self
                .shown_at
                .is_some_and(|t| t.elapsed() < Duration::from_secs(1));
            let retry = Duration::from_millis(if just_shown { 8 } else { 100 });
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + retry));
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
                // A zoom drives its own resizes (no AppKit events come):
                // its next step a display frame on, not when resizing
                // settles (D-358; `new_events` asks for it, as for any
                // animation).
                let next = match (&self.zooming, self.cx.as_ref()) {
                    (Some(_), Some(cx)) => {
                        Instant::now() + Duration::from_secs_f32(cx.refresh_ms / 1000.0)
                    }
                    _ => until,
                };
                event_loop.set_control_flow(ControlFlow::WaitUntil(next.min(until)));
                self.flush(event_loop);
                return;
            }
        }
        // Timed redraws (caret blink): sleep until due, then draw once.
        // Secondary windows' too (ADR 0013): those due redraw now, and the
        // loop wakes for the next.
        let now = Instant::now();
        for w in &mut self.windows {
            if w.redraw_at.is_some_and(|t| now >= t) {
                w.redraw_at = None;
                w.window.request_redraw();
            }
        }
        let windows_next = self.windows.iter().filter_map(|w| w.redraw_at).min();
        let wait = |at: Option<Instant>| match at {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        };
        match self.redraw_at {
            Some(at) if !self.animating => {
                if now >= at {
                    trace(format_args!("timed redraw due"));
                    self.redraw_at = None;
                    if let Some(cx) = self.cx.as_mut() {
                        cx.redraw = true;
                    }
                    event_loop.set_control_flow(wait(windows_next));
                } else {
                    let next = windows_next.map_or(at, |w| w.min(at));
                    event_loop.set_control_flow(ControlFlow::WaitUntil(next));
                }
            }
            _ => event_loop.set_control_flow(wait(windows_next)),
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

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_render::{Quad, Rect};

    #[test]
    fn a_windows_shape_is_its_bodys_corners() {
        let mut scene = Scene::new(2.0);
        // A drawn shadow (blurred) and a row inside don't count.
        scene.quad(
            Quad::fill(
                Rect::new(0.0, 3.0, 200.0, 100.0),
                Color::rgba(0.0, 0.0, 0.0, 1.0),
            )
            .rounded(6.0)
            .blur(9.8),
        );
        scene.quad(Quad::fill(Rect::new(4.0, 4.0, 192.0, 20.0), Color::hex(0x2e436e)).rounded(4.0));
        assert_eq!(body_radius(&scene, 200.0, 100.0), None);
        // The body: the window's size, give or take its rounding up.
        scene.quad(
            Quad::fill(Rect::new(0.0, 0.0, 199.75, 100.0), Color::hex(0x2b2d30)).rounded(6.0),
        );
        assert_eq!(body_radius(&scene, 200.0, 100.0), Some(6.0));
    }
}
