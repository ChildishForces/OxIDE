//! Window host: owns the windows, GPU surfaces, renderer and accessibility
//! adapters, and drives each window's [`View`] through the frame loop
//! described in docs/rendering.md §6.
//!
//! An app has any number of top-level windows (ADR 0022, D-577), each with
//! its own view, surface, title bar, timing and secondary windows; the GPU,
//! the renderer and the text system are shared. A view asks for another
//! window with [`Cx::open_window`] (a command line, as the app's own) and
//! the [`App`] makes it; [`run`] is an app of one window.
//!
//! Phase 0 model (D-020): views own their state, receive raw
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

/// `OXIDE_SNAPSHOT_SCALE=2`: a snapshot draws at this scale, not its
/// screen's, so its picture is the same whichever screen is the main one
/// (the documentation's pictures and videos are 2x, D-1064). Only what's
/// drawn changes: the OS's sizes and positions are still read with the
/// screen's own scale.
fn snapshot_scale() -> Option<f32> {
    static SCALE: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    let forced = *SCALE.get_or_init(|| {
        std::env::var("OXIDE_SNAPSHOT_SCALE")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|s| (0.5..=4.0).contains(s))
    });
    forced.filter(|_| headless())
}

/// The scale a top-level window draws at: its screen's (or a snapshot's
/// `OXIDE_SNAPSHOT_SCALE`), times the zoom.
fn draw_scale(window: &Window) -> f32 {
    snapshot_scale().unwrap_or(window.scale_factor() as f32) * crate::zoom::zoom()
}

/// A top-level window's surface size in pixels: its own, or a snapshot's
/// at `OXIDE_SNAPSHOT_SCALE` (its size in points times that).
fn surface_size(window: &Window) -> (u32, u32) {
    let size = window.inner_size();
    match snapshot_scale() {
        Some(s) => {
            let points = size.to_logical::<f64>(window.scale_factor());
            let px = |v: f64| ((v * f64::from(s)).round() as u32).max(1);
            (px(points.width), px(points.height))
        }
        None => (size.width.max(1), size.height.max(1)),
    }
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
pub(crate) fn trace_frames() -> bool {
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
    /// A native menu item was chosen: its id, and whether by its key
    /// equivalent (D-851).
    Menu(String, bool),
    /// A window asked for from outside (another launch, the Finder): a
    /// command line for [`App::open`].
    Open(Vec<String>),
}

/// Asks the app for a window from any thread (another launch handed over,
/// the Finder's open): [`App::open`] answers on the UI thread.
#[derive(Clone)]
pub struct OpenSender(Arc<std::sync::Mutex<EventLoopProxy<UiEvent>>>);

impl OpenSender {
    pub fn open(&self, args: Vec<String>) {
        if let Ok(p) = self.0.lock() {
            let _ = p.send_event(UiEvent::Open(args));
        }
    }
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
    /// Where it was when it last closed ([`App::framed`]), to open there
    /// again; `None`: at `size`, centered. A snapshot takes no notice.
    pub frame: Option<crate::TopFrame>,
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
    exit: std::cell::Cell<bool>,
    a11y_dirty: bool,
    /// This window's id among the app's (ADR 0022).
    top: TopId,
    /// Windows asked for (their command lines), and whether to close this
    /// one, or bring another forward: asked from anywhere a view has the
    /// context, drawing too.
    open: std::cell::RefCell<Vec<Vec<String>>>,
    /// A window asked for in this one's place (This Window).
    replace: std::cell::RefCell<Option<Vec<String>>>,
    /// Quit, then start the app again with these arguments.
    relaunch: std::cell::RefCell<Option<Vec<String>>>,
    /// Pictures of the window to write (PNG), after the next frame (D-696).
    captures: std::cell::RefCell<Vec<std::path::PathBuf>>,
    close: std::cell::Cell<bool>,
    focus: std::cell::Cell<Option<TopId>>,
}

impl Cx {
    pub fn request_redraw(&mut self) {
        self.redraw = true;
    }

    /// Draw the whole window to a PNG at `path` after the next frame (an
    /// agent's screen context, D-696). Headless, the snapshot is the
    /// picture: nothing is written.
    pub fn capture_to(&self, path: std::path::PathBuf) {
        self.captures.borrow_mut().push(path);
        self.window.request_redraw();
    }

    /// The accessibility tree changed; push an update after the next frame.
    pub fn accessibility_changed(&mut self) {
        self.a11y_dirty = true;
        self.redraw = true;
    }

    /// Quit the app: every window's view saves (`View::will_exit`).
    pub fn exit(&self) {
        self.exit.set(true);
    }

    /// Quit (every view saves, the app remembers its windows), then start
    /// the app again with `args` (Restart).
    pub fn relaunch(&self, args: Vec<String>) {
        *self.relaunch.borrow_mut() = Some(args);
        self.exit.set(true);
    }

    /// This top-level window's id (ADR 0022).
    pub fn top(&self) -> TopId {
        self.top
    }

    /// Ask the app for another window, as if started with `args` (a
    /// folder, `--welcome`): [`App::open`] makes it, or brings forward
    /// one already showing it.
    pub fn open_window(&self, args: Vec<String>) {
        self.open.borrow_mut().push(args);
    }

    /// Open a window as [`open_window`](Self::open_window) does, in this
    /// one's place: where it is and its size, this one closing (saved) once
    /// the new one is made. One already showing it is brought forward and
    /// this one stays.
    pub fn open_window_here(&self, args: Vec<String>) {
        *self.replace.borrow_mut() = Some(args);
    }

    /// Close this window (its view saves first); the app quits, or shows
    /// what [`App::all_closed`] gives, when it was the last.
    pub fn close_window(&self) {
        self.close.set(true);
    }

    /// Bring top-level window `top` forward.
    pub fn focus_top(&self, top: TopId) {
        self.focus.set(Some(top));
    }

    pub fn waker(&self) -> Waker {
        Waker(self.proxy.clone())
    }

    /// Delivers a menu item id to [`View::menu_item`] on the UI thread,
    /// with whether its key equivalent chose it (asked now, while AppKit
    /// dispatches the event; D-851).
    pub fn menu_sender(&self) -> impl Fn(String) + Send + Sync + 'static {
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        move |id| {
            let by_key = crate::platform::current_event_is_key();
            if let Ok(p) = proxy.lock() {
                let _ = p.send_event(UiEvent::Menu(id, by_key));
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

/// A top-level window's id (ADR 0022).
pub type TopId = u64;

/// What [`App::open`] makes of a request.
pub enum Opened {
    /// A new window: its view and options.
    New(Box<dyn View>, HostOptions),
    /// One already open shows it: brought forward.
    Focus(TopId),
    /// One already open shows it: brought forward, and given files to
    /// open in it.
    Show(TopId, OpenRequest),
    /// Nothing (the app said why itself).
    Nothing,
}

/// Files a launch asks a window to open (`--line`, `--wait`): each at a
/// position (0-based line and column) or where it was; and the launch
/// waiting for them to close, when it is ([`crate::instance::release`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenRequest {
    pub files: Vec<(std::path::PathBuf, Option<(u32, u32)>)>,
    pub wait: Option<u64>,
    /// A command for the window (S21): `diff` and its files, `merge` and
    /// its; empty for none.
    pub command: Vec<String>,
}

/// An app of several top-level windows (ADR 0022): makes the windows views
/// ask for, and hears when they close.
pub trait App: 'static {
    /// A window for `args` (a command line, as the app's own), to be
    /// window `id`.
    fn open(&mut self, id: TopId, args: &[String]) -> Opened;

    /// Window `id` closed.
    fn closed(&mut self, id: TopId) {
        let _ = id;
    }

    /// Window `id` is closing (before [`closed`](Self::closed)), or the app
    /// quitting (before [`quitting`](Self::quitting)), with its place and
    /// size: remember them for [`HostOptions::frame`].
    fn framed(&mut self, id: TopId, frame: crate::TopFrame) {
        let _ = (id, frame);
    }

    /// The first window shows: more windows to open (the rest of the
    /// projects open when it last quit), and a sender for windows asked for
    /// from outside.
    fn started(&mut self, open: OpenSender) -> Vec<Vec<String>> {
        let _ = open;
        Vec::new()
    }

    /// The app is quitting with these windows still open (before their
    /// views save): remember them.
    fn quitting(&mut self) {}

    /// Every window closed: one to show instead (a welcome screen), to be
    /// window `id`, or `None` to quit.
    fn all_closed(&mut self, id: TopId) -> Option<(Box<dyn View>, HostOptions)> {
        let _ = id;
        None
    }
}

/// An app of one window ([`run`]).
struct OneWindow;

impl App for OneWindow {
    fn open(&mut self, _: TopId, _: &[String]) -> Opened {
        Opened::Nothing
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

    /// A native menu item was chosen (see [`Cx::menu_sender`]); `by_key`:
    /// by its key equivalent, not the mouse (D-851).
    fn menu_item(&mut self, cx: &mut Cx, id: &str, by_key: bool) {
        let _ = (cx, id, by_key);
    }

    /// The app is about to exit (window closed or Quit): last chance to
    /// save.
    fn will_exit(&mut self) {}

    /// Another launch asked this window to open files (it was already
    /// showing their project).
    fn open_request(&mut self, cx: &mut Cx, request: OpenRequest) {
        let _ = (cx, request);
    }

    /// A key pressed in a remote window (ADR 0023's spike): its keystroke
    /// (as the keymap writes them) and the text it types. winit's key
    /// events can't be made, so the keymap is asked here.
    fn remote_key(&mut self, cx: &mut Cx, keystroke: &str, text: &str) {
        let _ = (cx, keystroke, text);
    }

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

    /// The frame just painted (window `id`'s, or the main one's) goes with
    /// a change to the native layers over it (the caret, ADR 0030): both
    /// must reach the screen at once. Asked once a frame.
    fn frame_with_layers(&mut self, id: Option<crate::kit::WinId>) -> bool {
        let _ = id;
        false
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
    let z = crate::zoom::zoom();
    window.inner_position().map_or((0.0, 0.0), |p| {
        let p = p.to_logical::<f32>(s);
        (p.x / z, p.y / z)
    })
}

/// Headless (snapshots): note the windows the view opens and closes, and
/// give a new one focus, as the OS would.
fn take_snap_windows(
    view: &mut dyn View,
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

/// A headless snapshot's frames, recorded for a video (D-1064): each frame a
/// PNG in a folder, `frame-NNNNN.png`, encoded off the UI thread (a frame's
/// encoding takes longer than a frame), and `frames.txt`, each frame's file
/// and the seconds since recording began, so the video plays at the real
/// speed however many frames were caught.
/// A frame to write: its file, size and pixels.
type FrameJob = (std::path::PathBuf, (u32, u32), Vec<u8>);

struct FrameRecorder {
    dir: std::path::PathBuf,
    start: Instant,
    next: Instant,
    every: std::time::Duration,
    times: Vec<(String, f32)>,
    jobs: Option<std::sync::mpsc::Sender<FrameJob>>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl FrameRecorder {
    /// Recording into `dir` from `start`.
    fn new(dir: std::path::PathBuf, start: Instant) -> Self {
        std::fs::create_dir_all(&dir).expect("create the frames' folder");
        let fps = std::env::var("OXIDE_SNAPSHOT_FPS")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|f| *f > 0.0)
            .unwrap_or(30.0);
        let (tx, rx) = std::sync::mpsc::channel::<FrameJob>();
        let rx = Arc::new(std::sync::Mutex::new(rx));
        let workers = (0..4)
            .map(|_| {
                let rx = rx.clone();
                std::thread::spawn(move || {
                    loop {
                        let job = rx.lock().expect("frames' queue").recv();
                        let Ok((path, size, rgba)) = job else { break };
                        write_png_fast(&path, size, &rgba);
                    }
                })
            })
            .collect();
        Self {
            dir,
            start,
            next: start,
            every: std::time::Duration::from_secs_f32(1.0 / fps),
            times: Vec::new(),
            jobs: Some(tx),
            workers,
        }
    }

    /// Whether a frame is due now (and, if so, when the next one will be).
    fn due(&mut self) -> bool {
        let now = Instant::now();
        if now < self.next {
            return false;
        }
        // Skip what was missed rather than catching up in a burst.
        while self.next <= now {
            self.next += self.every;
        }
        true
    }

    fn push(&mut self, size: (u32, u32), rgba: Vec<u8>) {
        if rgba.is_empty() {
            return;
        }
        let name = format!("frame-{:05}.png", self.times.len());
        self.times
            .push((name.clone(), self.start.elapsed().as_secs_f32()));
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send((self.dir.join(name), size, rgba));
        }
    }

    /// Waits for the frames to be written, then writes `frames.txt`.
    fn finish(mut self) {
        self.jobs = None;
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
        let list: String = self
            .times
            .iter()
            .map(|(name, t)| format!("{name} {t:.4}\n"))
            .collect();
        std::fs::write(self.dir.join("frames.txt"), list).expect("write frames.txt");
        eprintln!(
            "recorded {} frames to {}",
            self.times.len(),
            self.dir.display()
        );
    }
}

/// A frame for a video: written quickly, as it'll be encoded again.
fn write_png_fast(path: &std::path::Path, size: (u32, u32), rgba: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create png"));
    let mut enc = png::Encoder::new(file, size.0, size.1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(rgba))
        .expect("write png");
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
    /// What a scroll's blit copies through (a titled window's).
    scratch: Option<wgpu::Texture>,
    /// The back buffer holds a frame not yet on screen.
    present_pending: bool,
    /// Being resized: frames present in Core Animation's transaction until
    /// then (D-048, as the main window's).
    resizing_until: Option<Instant>,
    /// The last frame was presented with a change to native layers
    /// (`View::frame_with_layers`).
    with_layers: bool,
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

/// What every window shares: the GPU, the renderer and the text system.
struct Gfx {
    gpu: GpuContext,
    renderer: Renderer,
    text: TextSystem,
}

/// A top-level window (ADR 0022): its view, its surface and buffers, its
/// timing, and the secondary windows its view opened.
struct Top {
    id: TopId,
    /// The UI zoom its scale and size are for (D-591).
    zoom: f32,
    view: Box<dyn View>,
    options: HostOptions,
    cx: Cx,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    scene: Scene,
    adapter: accesskit_winit::Adapter,
    /// Persistent back buffer for retained views (partial redraw), and a
    /// same-sized scratch texture for blits.
    backbuffer: Option<(wgpu::Texture, wgpu::TextureView)>,
    scratch: Option<wgpu::Texture>,
    /// The back buffer holds a frame not yet shown (acquire failed).
    present_pending: bool,
    /// The back buffer holds a complete frame (retained views).
    backbuffer_valid: bool,
    /// This frame is drawn whole because the last one left glyphs out (an
    /// atlas filled up and was reset, D-1083). If it fills one too, its
    /// glyphs don't fit even in an empty atlas: it isn't tried again.
    atlas_redraw: bool,
    /// Secondary windows (ADR 0013).
    windows: Vec<Secondary>,
    /// Its place and size, for the app to remember when it closes.
    frame: crate::TopFrame,
    /// The title bar's height as last made (D-188, D-190).
    title_bar: f32,
    last_frame: Instant,
    animating: bool,
    occluded: bool,
    /// Timed redraw requested by the last paint (see `PaintCx::redraw_at`).
    redraw_at: Option<Instant>,
    /// While set, a live resize is (probably) in progress: presents are
    /// synchronized with Core Animation until this time passes.
    resizing_until: Option<Instant>,
    /// The last frame was presented with a change to native layers
    /// (`View::frame_with_layers`).
    with_layers: bool,
    /// A zoom under way (D-358): since when, from and to which frame.
    zooming: Option<(
        Instant,
        crate::platform::ScreenFrame,
        crate::platform::ScreenFrame,
    )>,
    /// An animating frame had nothing to present, so it didn't wait for
    /// vsync: don't start the next one before this (one refresh later).
    paced_until: Option<Instant>,
    /// When it was first shown (see `about_to_wait_inner`).
    shown_at: Option<Instant>,
    /// When it was asked for, until its first frame shows
    /// (`OXIDE_TRACE_STALLS`: how long a window takes to open).
    asked_at: Option<Instant>,
}

struct Host {
    app: Box<dyn App>,
    tops: Vec<Top>,
    /// The first window's view and options, until the event loop runs.
    first: Option<(Box<dyn View>, HostOptions)>,
    next_id: TopId,
    /// The top-level window with the keys (menus go to its view).
    key: Option<TopId>,
    proxy: EventLoopProxy<UiEvent>,
    gfx: Option<Gfx>,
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
    /// The text system, being made on a thread from the start (D-206).
    text: Option<std::thread::JoinHandle<TextSystem>>,
    /// Start the app again with these, once quit (`Cx::relaunch`).
    relaunch: Option<Vec<String>>,
}

/// Open a window and run `view` until it exits: an app of one window.
pub fn run<V: View>(view: V, options: HostOptions) {
    run_app(OneWindow, Box::new(view), options);
}

/// Run an app of several windows (ADR 0022), opening `view` first.
pub fn run_app(app: impl App, view: Box<dyn View>, options: HostOptions) {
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
    // Folders the Finder or `open -a` hand the running app (macOS's open
    // event; from the start, as they come at launch too).
    if options.snapshot.is_none() {
        let sender = OpenSender(Arc::new(std::sync::Mutex::new(event_loop.create_proxy())));
        crate::platform::on_open_paths(Box::new(move |paths| sender.open(paths)));
    }
    let mut host = Host {
        app: Box::new(app),
        tops: Vec::new(),
        first: Some((view, options)),
        next_id: 1,
        key: None,
        proxy: event_loop.create_proxy(),
        gfx: None,
        input_at: None,
        input_latency: Vec::new(),
        key_at: None,
        key_latency: Vec::new(),
        last_key: None,
        repeat_gaps: Vec::new(),
        repeat_delays: Vec::new(),
        text: std::thread::Builder::new()
            .name("fonts".into())
            .spawn(TextSystem::new)
            .ok(),
        relaunch: None,
    };
    event_loop.run_app(&mut host).expect("run app");
}

/// A top-level window's attributes, hidden until its first frame.
fn top_attributes(
    event_loop: &ActiveEventLoop,
    options: &HostOptions,
) -> winit::window::WindowAttributes {
    let attrs = Window::default_attributes()
        .with_title(options.title.clone())
        .with_inner_size(LogicalSize::new(options.size.0, options.size.1))
        .with_visible(false);
    let attrs = match options.frame {
        Some(f) if options.snapshot.is_none() => f.apply(attrs, event_loop),
        _ => attrs,
    };
    // A transparent title bar over the content (D-111): the app draws
    // under it and keeps `titlebar_height` clear for the traffic lights.
    #[cfg(target_os = "macos")]
    let attrs = if options.transparent_titlebar {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs
            .with_titlebar_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_hidden(true)
    } else {
        attrs
    };
    attrs
}

impl Host {
    fn init(&mut self, event_loop: &ActiveEventLoop) {
        if trace_stalls() {
            eprintln!("startup: event loop running at {:.0} ms", since_start());
        }
        let Some((view, options)) = self.first.take() else {
            return;
        };
        let window = Arc::new(
            event_loop
                .create_window(top_attributes(event_loop, &options))
                .expect("create window"),
        );
        if trace_stalls() {
            eprintln!("startup: window made at {:.0} ms", since_start());
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window.clone())
            .expect("create surface");
        let gpu = pollster::block_on(GpuContext::new(instance, Some(&surface)));
        if trace_stalls() {
            eprintln!("startup: GPU ready at {:.0} ms", since_start());
        }
        let format = surface
            .get_default_config(&gpu.adapter, 1, 1)
            .expect("surface unsupported by adapter")
            .format
            .remove_srgb_suffix();
        // Made on a thread while macOS launched the app (fonts: ~26 ms).
        let text = self
            .text
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default();
        let renderer = Renderer::new(&gpu, format, &text);
        if trace_stalls() {
            eprintln!("startup: renderer ready at {:.0} ms", since_start());
        }
        self.gfx = Some(Gfx {
            gpu,
            renderer,
            text,
        });
        let snapshot = options.snapshot.clone();
        self.add_top(event_loop, view, options, Some((window, surface)), None);
        // ADR 0023's spike: frames streamed to a remote window.
        if let Ok(addr) = std::env::var("OXIDE_SERVE") {
            self.serve(&addr);
            // What the window showed last, for looking at afterwards.
            if let Some(path) = &snapshot {
                self.snapshot_top(0, path, Vec::new());
            }
            event_loop.exit();
            return;
        }
        if let Some(path) = snapshot {
            self.snapshot(event_loop, &path);
            event_loop.exit();
            return;
        }
        // The rest of the windows to open (the projects open at the last
        // quit), the first's keys kept by the last opened.
        let sender = OpenSender(Arc::new(std::sync::Mutex::new(self.proxy.clone())));
        for args in self.app.started(sender) {
            self.open_requested(event_loop, args, None);
        }
    }

    /// Make top-level window `view` (with `made`, the first's window and
    /// surface, already made), and show it unless headless.
    fn add_top(
        &mut self,
        event_loop: &ActiveEventLoop,
        view: Box<dyn View>,
        mut options: HostOptions,
        made: Option<(Arc<Window>, wgpu::Surface<'static>)>,
        like: Option<&Window>,
    ) -> Option<TopId> {
        let gfx = self.gfx.as_ref()?;
        let (window, surface) = match made {
            Some(m) => m,
            None => {
                let mut attrs = top_attributes(event_loop, &options);
                // In another's place: its frame.
                if let Some(w) = like {
                    options.frame = None;
                    attrs = attrs.with_inner_size(w.inner_size());
                    if let Ok(p) = w.outer_position() {
                        attrs = attrs.with_position(p);
                    }
                }
                let window = Arc::new(event_loop.create_window(attrs).ok()?);
                let surface = gfx.gpu.instance.create_surface(window.clone()).ok()?;
                (window, surface)
            }
        };
        let titlebar_height = if options.transparent_titlebar {
            crate::platform::configure_window(&window)
        } else {
            0.0
        };
        // The AccessKit adapter must exist before the window is first shown.
        let adapter = accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.proxy.clone(),
        );
        let (w, h) = surface_size(&window);
        let mut config = surface
            .get_default_config(&gfx.gpu.adapter, w, h)
            .expect("surface unsupported by adapter");
        // sRGB-space blending; see D-009.
        config.format = config.format.remove_srgb_suffix();
        config.present_mode = wgpu::PresentMode::Fifo;
        // 3 (triple buffering) didn't reduce compositor-caused drops and
        // adds a frame of latency (D-060).
        config.desired_maximum_frame_latency = 2;
        if view.retained_backbuffer() {
            // The back buffer is copied into the swapchain image.
            config.usage |= wgpu::TextureUsages::COPY_DST;
        }
        surface.configure(&gfx.gpu.device, &config);
        crate::platform::configure_layer(&surface);
        let scale = draw_scale(&window);
        let refresh_ms = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .map_or(1000.0 / 60.0, |mhz| 1_000_000.0 / mhz as f32);
        let id = self.next_id;
        self.next_id += 1;
        let cx = Cx {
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
            exit: std::cell::Cell::new(false),
            a11y_dirty: true,
            top: id,
            open: Default::default(),
            replace: Default::default(),
            relaunch: Default::default(),
            captures: Default::default(),
            close: Default::default(),
            focus: Default::default(),
        };
        let headless = options.snapshot.is_some() || headless();
        let remembered = options.frame;
        // One that opens full screen goes back to the frame remembered.
        let mut frame = remembered.unwrap_or_default();
        frame.note(&window);
        self.tops.push(Top {
            id,
            frame,
            view,
            options,
            cx,
            surface,
            config,
            scene: Scene::new(scale),
            adapter,
            backbuffer: None,
            scratch: None,
            present_pending: false,
            backbuffer_valid: false,
            atlas_redraw: false,
            windows: Vec::new(),
            title_bar: crate::theme::metrics().header,
            last_frame: Instant::now(),
            animating: true,
            occluded: false,
            redraw_at: None,
            resizing_until: None,
            with_layers: false,
            zoom: crate::zoom::zoom(),
            zooming: None,
            paced_until: None,
            shown_at: None,
            asked_at: None,
        });
        self.key = Some(id);
        if !headless {
            let top = self.tops.last_mut().expect("just added");
            if let Some(t) = window.theme() {
                crate::theme::set_system_dark(t == winit::window::Theme::Dark);
            }
            window.set_visible(true);
            window.focus_window();
            window.request_redraw();
            top.shown_at = Some(Instant::now());
            if let Some(f) = remembered {
                f.enter(&window);
            }
        }
        Some(id)
    }

    fn top_index(&self, id: TopId) -> Option<usize> {
        self.tops.iter().position(|t| t.id == id)
    }

    /// The top-level window menus and typing go to.
    fn key_index(&self) -> Option<usize> {
        self.key
            .and_then(|k| self.top_index(k))
            .or_else(|| (!self.tops.is_empty()).then_some(0))
    }

    /// The app's answer to a request for a window (in the place of window
    /// `like`, when given): the new window's id, if one was made.
    fn open_requested(
        &mut self,
        event_loop: &ActiveEventLoop,
        args: Vec<String>,
        like: Option<TopId>,
    ) -> Option<TopId> {
        let id = self.next_id;
        let asked = Instant::now();
        match self.app.open(id, &args) {
            Opened::New(view, options) => {
                if trace_stalls() {
                    eprintln!(
                        "window {id}: made in {:.0} ms",
                        asked.elapsed().as_secs_f32() * 1000.0
                    );
                }
                let like = like
                    .and_then(|l| self.top_index(l))
                    .map(|i| self.tops[i].cx.window.clone());
                let made = self.add_top(event_loop, view, options, None, like.as_deref());
                if let Some(t) = made.and_then(|m| self.top_index(m)) {
                    self.tops[t].asked_at = Some(asked);
                }
                made
            }
            Opened::Focus(id) => {
                self.focus_top(id);
                None
            }
            Opened::Show(id, request) => {
                self.focus_top(id);
                if let Some(i) = self.top_index(id) {
                    let top = &mut self.tops[i];
                    top.view.open_request(&mut top.cx, request);
                }
                None
            }
            Opened::Nothing => None,
        }
    }

    fn focus_top(&mut self, id: TopId) {
        if let Some(i) = self.top_index(id) {
            let w = &self.tops[i].cx.window;
            w.set_minimized(false);
            w.focus_window();
            self.key = Some(id);
        }
    }

    /// Close top-level window `i`: its view saves, its windows go; the app
    /// is told, and quits or shows another when it was the last.
    fn close_top(&mut self, event_loop: &ActiveEventLoop, i: usize) {
        let mut top = self.tops.remove(i);
        top.view.will_exit();
        top.frame.note(&top.cx.window);
        self.app.framed(top.id, top.frame);
        for w in &top.windows {
            crate::platform::forget_title_bar(&w.window);
            crate::platform::forget_corner_radius(&w.window);
            if w.overlay {
                crate::platform::forget_overlay(&w.window);
            }
        }
        crate::platform::forget_title_bar(&top.cx.window);
        top.cx.window.set_visible(false);
        let id = top.id;
        drop(top);
        self.app.closed(id);
        if self.key == Some(id) {
            self.key = self.tops.last().map(|t| t.id);
        }
        if let Some(k) = self.key {
            self.focus_top(k);
        }
        if self.tops.is_empty() {
            match self.app.all_closed(self.next_id) {
                Some((view, options)) => {
                    self.add_top(event_loop, view, options, None, None);
                }
                None => event_loop.exit(),
            }
        }
    }

    /// `OXIDE_SERVE=addr` (ADR 0023's frame-streaming spike): wait for one
    /// remote window on `addr` (TCP), then run the first window for it:
    /// its input in, each frame's damage, blits, new glyphs and scene out.
    /// Painted as a live window is (partial frames), never rendered here.
    fn serve(&mut self, addr: &str) {
        use crate::remote::{FrameHead, Input, read_message, write_message};
        use std::sync::mpsc::RecvTimeoutError;
        let listener = std::net::TcpListener::bind(addr).expect("OXIDE_SERVE: bind");
        eprintln!("serve: waiting on {addr}");
        let (stream, peer) = listener.accept().expect("OXIDE_SERVE: accept");
        let _ = stream.set_nodelay(true);
        eprintln!("serve: {peer} connected");
        let (tx, rx) = std::sync::mpsc::channel::<(u64, Input)>();
        let mut from = stream.try_clone().expect("socket");
        std::thread::spawn(move || {
            while let Ok(Some(body)) = read_message(&mut from) {
                match Input::decode(&body) {
                    Ok(m) => {
                        if tx.send(m).is_err() {
                            return;
                        }
                    }
                    Err(e) => eprintln!("serve: {e}"),
                }
            }
        });
        let mut to = std::io::BufWriter::new(stream);
        let device_id = winit::event::DeviceId::dummy();
        let (mut seq, mut full, mut dirty) = (0u64, true, true);
        // The last input a frame said it includes.
        let mut sent_seq = 0u64;
        let mut last = Instant::now();
        // Frames, bytes, glyph bytes, the largest frame, paint time.
        let (mut frames, mut bytes, mut glyphs, mut largest, mut paint_total) =
            (0usize, 0usize, 0usize, 0usize, 0.0f64);
        let mut surfaces = 0usize;
        let started = Instant::now();
        loop {
            let top = &mut self.tops[0];
            // Sleep until input, a timed redraw, the next animation frame,
            // or (for wakes from other threads, which go to the event loop
            // this loop holds) 16 ms.
            let now = Instant::now();
            let wait = if dirty || top.animating {
                Duration::from_millis(8).saturating_sub(now - last)
            } else {
                let poll = Duration::from_millis(16);
                top.redraw_at
                    .map_or(poll, |at| at.saturating_duration_since(now).min(poll))
            };
            let first = match rx.recv_timeout(wait) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let cx = &mut top.cx;
            for (s, input) in first.into_iter().chain(rx.try_iter().collect::<Vec<_>>()) {
                seq = seq.max(s);
                dirty = true;
                let view = &mut top.view;
                let at = |cx: &Cx, x: f32, y: f32| {
                    winit::dpi::PhysicalPosition::new((x * cx.scale) as f64, (y * cx.scale) as f64)
                };
                match input {
                    Input::Resize { w, h, scale } => {
                        cx.size = (w, h);
                        cx.scale = scale;
                        full = true;
                        view.event(
                            cx,
                            &WindowEvent::Resized(winit::dpi::PhysicalSize::new(
                                (w * scale) as u32,
                                (h * scale) as u32,
                            )),
                        );
                    }
                    Input::Full => full = true,
                    Input::Move { x, y } => {
                        cx.cursor = Some((x, y));
                        let position = at(cx, x, y);
                        view.event(
                            cx,
                            &WindowEvent::CursorMoved {
                                device_id,
                                position,
                            },
                        );
                    }
                    Input::Button {
                        pressed,
                        button,
                        x,
                        y,
                    } => {
                        cx.cursor = Some((x, y));
                        let position = at(cx, x, y);
                        view.event(
                            cx,
                            &WindowEvent::CursorMoved {
                                device_id,
                                position,
                            },
                        );
                        let button = match button {
                            1 => winit::event::MouseButton::Right,
                            2 => winit::event::MouseButton::Middle,
                            _ => winit::event::MouseButton::Left,
                        };
                        let state = if pressed {
                            winit::event::ElementState::Pressed
                        } else {
                            winit::event::ElementState::Released
                        };
                        view.event(
                            cx,
                            &WindowEvent::MouseInput {
                                device_id,
                                state,
                                button,
                            },
                        );
                    }
                    Input::Scroll {
                        x,
                        y,
                        dx,
                        dy,
                        precise,
                    } => {
                        cx.cursor = Some((x, y));
                        let position = at(cx, x, y);
                        view.event(
                            cx,
                            &WindowEvent::CursorMoved {
                                device_id,
                                position,
                            },
                        );
                        let delta = if precise {
                            winit::event::MouseScrollDelta::PixelDelta(
                                winit::dpi::PhysicalPosition::new(
                                    (dx * cx.scale) as f64,
                                    (dy * cx.scale) as f64,
                                ),
                            )
                        } else {
                            winit::event::MouseScrollDelta::LineDelta(dx, dy)
                        };
                        view.event(
                            cx,
                            &WindowEvent::MouseWheel {
                                device_id,
                                delta,
                                phase: winit::event::TouchPhase::Moved,
                            },
                        );
                    }
                    Input::Key { keystroke, text } => view.remote_key(cx, &keystroke, &text),
                    Input::Text(t) => {
                        view.event(cx, &WindowEvent::Ime(winit::event::Ime::Commit(t)));
                    }
                    Input::Menu { action, by_key } => view.menu_item(cx, &action, by_key),
                    Input::Modifiers(m) => {
                        let mut state = winit::keyboard::ModifiersState::empty();
                        for (bit, flag) in [
                            (1, winit::keyboard::ModifiersState::SHIFT),
                            (2, winit::keyboard::ModifiersState::CONTROL),
                            (4, winit::keyboard::ModifiersState::ALT),
                            (8, winit::keyboard::ModifiersState::SUPER),
                        ] {
                            if m & bit != 0 {
                                state |= flag;
                            }
                        }
                        view.event(cx, &WindowEvent::ModifiersChanged(state.into()));
                    }
                }
            }
            if WAKE_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel) {
                top.view.wake(&mut top.cx);
                dirty = true;
            }
            let due = top.redraw_at.is_some_and(|at| Instant::now() >= at);
            if !(dirty || top.animating || due || std::mem::take(&mut top.cx.redraw)) {
                continue;
            }
            let Some(gfx) = self.gfx.as_mut() else { return };
            let start = Instant::now();
            let dt = (start - last).as_secs_f32().min(0.1);
            last = start;
            dirty = false;
            top.animating = top.view.update(&mut top.cx, dt);
            top.scene.clear(top.cx.scale);
            let mut pcx = PaintCx {
                scene: &mut top.scene,
                text: &mut gfx.text,
                size: top.cx.size,
                scale: top.cx.scale,
                redraw_at: None,
                full,
                damage: None,
                blits: Vec::new(),
            };
            top.view.paint(&mut pcx, &top.cx);
            top.redraw_at = pcx.redraw_at;
            let asked_full = full;
            let damage = if full { None } else { pcx.damage.take() };
            let blits = std::mem::take(&mut pcx.blits);
            // Nothing changed: no frame, unless input came (an empty one
            // says it's been handled, for the client's timing).
            if damage.as_ref().is_some_and(|d| d.is_empty()) && blits.is_empty() && seq == sent_seq
            {
                continue;
            }
            sent_seq = seq;
            if std::env::var_os("OXIDE_SERVE_DEBUG").is_some() {
                let area: f32 = damage.as_ref().map_or(1.0, |d| {
                    d.iter().map(|r| r.w * r.h).sum::<f32>() / (top.cx.size.0 * top.cx.size.1)
                });
                eprintln!(
                    "serve frame: damage {:?} ({:.0}% of the window), blits {}, quads {}, glyphs {}",
                    damage.as_ref().map(|d| d
                        .iter()
                        .map(|r| format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h))
                        .collect::<Vec<_>>()),
                    area * 100.0,
                    blits.len(),
                    top.scene.quad_count(),
                    top.scene.sprite_count(),
                );
            }
            let paint_ms = start.elapsed().as_secs_f32() * 1000.0;
            let head = FrameHead {
                seq,
                full: damage.is_none(),
                size: top.cx.size,
                scale: top.cx.scale,
                damage: damage.unwrap_or_default(),
                blits: blits.iter().map(|b| (b.rect, b.dx, b.dy)).collect(),
                paint_ms,
            };
            let mut body = Vec::new();
            head.encode(&mut body);
            let (g, reset) = gfx.text.encode_uploads(&mut body);
            surfaces += top.scene.encode(&mut body).surfaces;
            // Glyphs were missing (an atlas was reset): all of it again.
            full = reset;
            if reset && std::env::var_os("OXIDE_SERVE_DEBUG").is_some() {
                eprintln!("serve: an atlas filled up and was reset (asked full: {asked_full})");
            }
            if write_message(&mut to, &body).is_err() {
                break;
            }
            frames += 1;
            bytes += body.len() + 4;
            glyphs += g;
            largest = largest.max(body.len() + 4);
            paint_total += f64::from(paint_ms);
        }
        let secs = started.elapsed().as_secs_f64();
        eprintln!(
            "serve: {frames} frames in {secs:.1} s, {:.1} MB ({:.1} KB a frame on average, largest {:.1} KB; glyph pixels {:.1} MB), paint {:.2} ms a frame on average; surfaces not sent: {surfaces}",
            bytes as f64 / 1e6,
            bytes as f64 / frames.max(1) as f64 / 1e3,
            largest as f64 / 1e3,
            glyphs as f64 / 1e6,
            paint_total / frames.max(1) as f64,
        );
        self.tops[0].view.will_exit();
    }

    fn snapshot(&mut self, event_loop: &ActiveEventLoop, path: &std::path::Path) {
        // Secondary windows the views opened (ADR 0013), by top-level
        // window: no native windows headless; drawn into the snapshot
        // where they'd be.
        let mut snap_windows: std::collections::HashMap<
            TopId,
            Vec<(crate::kit::WinId, oxide_render::Rect)>,
        > = std::collections::HashMap::new();
        // Let the view settle its animations before capturing.
        {
            let top = &mut self.tops[0];
            for _ in 0..240 {
                if !top.view.update(&mut top.cx, 1.0 / 60.0) {
                    break;
                }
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
            // rest that much later. They go to the top-level window with
            // the keys (the newest opened, ADR 0022).
            let mut script: std::collections::VecDeque<String> =
                std::env::var("OXIDE_SNAPSHOT_INPUT")
                    .map(|s| s.split(';').map(str::to_string).collect())
                    .unwrap_or_default();
            let mut next_at = start + std::time::Duration::from_secs_f32(secs / 2.0);
            // `OXIDE_SNAPSHOT_FRAMES=dir`: the first window's frames, from
            // when the input starts (or `OXIDE_SNAPSHOT_FRAMES_FROM` seconds
            // into the wait) to its end, `fps` a second (`OXIDE_SNAPSHOT_FPS`,
            // default 30), for the documentation's videos (D-1064).
            let mut recording = std::env::var_os("OXIDE_SNAPSHOT_FRAMES").map(|dir| {
                let from = std::env::var("OXIDE_SNAPSHOT_FRAMES_FROM")
                    .ok()
                    .and_then(|s| s.parse::<f32>().ok())
                    .map_or(next_at, |f| {
                        start + std::time::Duration::from_secs_f32(f.clamp(0.0, secs))
                    });
                FrameRecorder::new(dir.into(), from)
            });
            while Instant::now() < until {
                while Instant::now() >= next_at
                    && let Some(step) = script.pop_front()
                {
                    let Some(k) = self.key_index() else { break };
                    let top = &mut self.tops[k];
                    let sw = snap_windows.entry(top.id).or_default();
                    if let Some(wait) = snapshot_step(top, sw, &step) {
                        next_at = Instant::now() + wait;
                    }
                }
                let Some(gfx) = self.gfx.as_mut() else { return };
                for top in &mut self.tops {
                    sync_zoom(top);
                    top.view.wake(&mut top.cx);
                    top.view.update(&mut top.cx, 1.0 / 60.0);
                    // Views do per-frame work when painted; the frames are
                    // discarded.
                    top.scene.clear(top.cx.scale);
                    let mut pcx = PaintCx {
                        scene: &mut top.scene,
                        text: &mut gfx.text,
                        size: top.cx.size,
                        scale: top.cx.scale,
                        redraw_at: None,
                        full: true,
                        damage: None,
                        blits: Vec::new(),
                    };
                    top.view.paint(&mut pcx, &top.cx);
                    sync_title_bar(&top.options, &mut top.title_bar, &mut top.cx);
                    let sw = snap_windows.entry(top.id).or_default();
                    take_snap_windows(top.view.as_mut(), &mut top.cx, sw);
                    // And the secondary windows (laid out, so clicks find
                    // their widgets); these frames are discarded too.
                    for &(id, f) in sw.iter() {
                        let mut scene = Scene::new(top.cx.scale);
                        let mut pcx = PaintCx {
                            scene: &mut scene,
                            text: &mut gfx.text,
                            size: (f.w, f.h),
                            scale: top.cx.scale,
                            redraw_at: None,
                            full: true,
                            damage: None,
                            blits: Vec::new(),
                        };
                        top.view.window_paint(id, &mut pcx, &top.cx);
                    }
                    // Nothing was rendered: an atlas these frames filled
                    // up is reset now, or the snapshot misses glyphs.
                    gfx.text.discard_frame();
                }
                // Windows asked for and closed (ADR 0022), as live.
                self.snapshot_requests(event_loop);
                if let Some(rec) = recording.as_mut()
                    && rec.due()
                    && let Some(first) = self.tops.first().map(|t| t.id)
                {
                    let sw = snap_windows.get(&first).cloned().unwrap_or_default();
                    let (size, rgba) = self.snapshot_image(0, sw, None);
                    rec.push(size, rgba);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if let Some(rec) = recording {
                rec.finish();
            }
        }
        // Each top-level window to its image: the first to `path`, the
        // others beside it (`-top-<id>`).
        let first = self.tops.first().map(|t| t.id);
        for i in 0..self.tops.len() {
            let id = self.tops[i].id;
            let file = if Some(id) == first {
                path.to_path_buf()
            } else {
                path.with_file_name(format!(
                    "{}-top-{id}.png",
                    path.file_stem()
                        .map_or("snapshot".into(), |s| s.to_string_lossy())
                ))
            };
            let sw = snap_windows.remove(&id).unwrap_or_default();
            self.snapshot_top(i, &file, sw);
        }
    }

    /// Headless: open the windows views asked for, close those they
    /// closed.
    fn snapshot_requests(&mut self, event_loop: &ActiveEventLoop) {
        let mut opens = Vec::new();
        let mut closes = Vec::new();
        let mut replaces = Vec::new();
        for top in &mut self.tops {
            opens.append(&mut top.cx.open.borrow_mut());
            if let Some(args) = top.cx.replace.borrow_mut().take() {
                replaces.push((top.id, args));
            }
            if top.cx.close.take() {
                closes.push(top.id);
            }
            if let Some(f) = top.cx.focus.take() {
                self.key = Some(f);
            }
        }
        for args in opens {
            self.open_requested(event_loop, args, None);
        }
        for (id, args) in replaces {
            if self.open_requested(event_loop, args, Some(id)).is_some() {
                closes.push(id);
            }
        }
        for id in closes {
            if let Some(i) = self.top_index(id)
                && self.tops.len() > 1
            {
                let mut top = self.tops.remove(i);
                top.view.will_exit();
                self.app.closed(id);
                if self.key == Some(id) {
                    self.key = self.tops.last().map(|t| t.id);
                }
            }
        }
    }

    /// Headless: top-level window `i` and its secondary windows, to `path`.
    fn snapshot_top(
        &mut self,
        i: usize,
        path: &std::path::Path,
        snap_windows: Vec<(crate::kit::WinId, oxide_render::Rect)>,
    ) {
        let (size, rgba) = self.snapshot_image(i, snap_windows, Some(path));
        if !rgba.is_empty() {
            write_png(path, size, &rgba);
        }
    }

    /// Headless: top-level window `i`'s picture, its secondary windows drawn
    /// over it where they sit; each of those also written beside `path`, if
    /// given. Empty without a GPU.
    fn snapshot_image(
        &mut self,
        i: usize,
        snap_windows: Vec<(crate::kit::WinId, oxide_render::Rect)>,
        path: Option<&std::path::Path>,
    ) -> ((u32, u32), Vec<u8>) {
        let Some(gfx) = self.gfx.as_mut() else {
            return ((0, 0), Vec::new());
        };
        let top = &mut self.tops[i];
        let cx = &mut top.cx;
        // Painted again if an atlas filled up meanwhile (it's reset):
        // the first scene is missing glyphs (D-1083).
        for _ in 0..2 {
            top.scene.clear(cx.scale);
            let mut pcx = PaintCx {
                scene: &mut top.scene,
                text: &mut gfx.text,
                size: cx.size,
                scale: cx.scale,
                redraw_at: None,
                full: true,
                damage: None,
                blits: Vec::new(),
            };
            top.view.paint(&mut pcx, cx);
            if !gfx.text.discard_frame() {
                break;
            }
        }
        let size = (top.config.width, top.config.height);
        let mut rgba = gfx.renderer.snapshot(
            &gfx.gpu,
            &top.scene,
            &mut gfx.text,
            size,
            top.options.background.get(),
        );
        // Secondary windows: each to its own image, and over the main one
        // where it sits (ADR 0013).
        let mut snap_windows = snap_windows;
        take_snap_windows(top.view.as_mut(), cx, &mut snap_windows);
        let origin = screen_origin(&cx.window);
        for &(id, f) in &snap_windows {
            let s = cx.scale;
            let mut scene = Scene::new(s);
            for _ in 0..2 {
                scene.clear(s);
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
                top.view.window_paint(id, &mut pcx, cx);
                if !gfx.text.discard_frame() {
                    break;
                }
            }
            let wsize = ((f.w * s).round() as u32, (f.h * s).round() as u32);
            let img = gfx.renderer.snapshot(
                &gfx.gpu,
                &scene,
                &mut gfx.text,
                wsize,
                Color::rgba(0.0, 0.0, 0.0, 0.0),
            );
            if let Some(path) = path {
                let wpath = path.with_file_name(format!(
                    "{}-window-{id}.png",
                    path.file_stem()
                        .map_or("snapshot".into(), |s| s.to_string_lossy())
                ));
                write_png(&wpath, wsize, &img);
            }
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
        (size, rgba)
    }

    fn frame(&mut self, i: usize) {
        let Host {
            tops,
            gfx,
            key_at,
            key_latency,
            input_at,
            input_latency,
            ..
        } = self;
        let (Some(top), Some(gfx)) = (tops.get_mut(i), gfx.as_mut()) else {
            return;
        };
        let now = Instant::now();
        let since = (now - top.last_frame).as_secs_f32();
        top.last_frame = now;
        sync_zoom(top);
        let cx = &mut top.cx;
        // An animation's first step is one display frame, not the time
        // spent idle before it started (which once moved a tool window 80%
        // of the way in its first frame, D-109); later steps take the real
        // time, so a dropped frame doesn't slow it down.
        let dt = if top.animating {
            since
        } else {
            since.min(cx.refresh_ms / 1000.0)
        };

        // A zoom (D-358): this frame's window frame first, its size taken
        // at once (not when AppKit's resize event comes), so this frame is
        // drawn once, at it, and presented with it (live resize's path).
        if let Some((from, to)) = cx.zoom.take() {
            top.zooming = Some((Instant::now(), from, to));
        }
        let zooming = if let Some((begun, from, to)) = top.zooming {
            let t = (begun.elapsed().as_secs_f64() / ZOOM_SECS).min(1.0);
            let e = f64::from(crate::theme::motion::EASE_TRAVEL.at(t as f32));
            let mut f = [0.0; 4];
            for i in 0..4 {
                f[i] = (from[i] + (to[i] - from[i]) * e).round();
            }
            crate::platform::set_window_frame(&cx.window, f);
            let size = surface_size(&cx.window);
            if size != (top.config.width, top.config.height) {
                (top.config.width, top.config.height) = size;
                top.surface.configure(&gfx.gpu.device, &top.config);
                cx.size = (
                    top.config.width as f32 / cx.scale,
                    top.config.height as f32 / cx.scale,
                );
                if top.resizing_until.is_none() {
                    crate::platform::set_presents_with_transaction(&top.surface, true);
                }
                top.resizing_until = Some(Instant::now() + RESIZE_SETTLE);
            }
            if t >= 1.0 {
                top.zooming = None;
            }
            true
        } else {
            false
        };
        let start = Instant::now();
        top.paced_until = None;
        top.animating = top.view.update(cx, dt) || zooming;
        top.scene.clear(cx.scale);
        let retained = top.view.retained_backbuffer();
        let size = (top.config.width, top.config.height);
        if retained
            && top
                .backbuffer
                .as_ref()
                .is_none_or(|(t, _)| (t.width(), t.height()) != size)
        {
            let (texture, view) = gfx.renderer.create_target(&gfx.gpu, size);
            let (scratch, _) = gfx.renderer.create_target(&gfx.gpu, size);
            top.scratch = Some(scratch);
            top.backbuffer = Some((texture, view));
            top.present_pending = false;
            top.backbuffer_valid = false;
        }
        let mut pcx = PaintCx {
            scene: &mut top.scene,
            text: &mut gfx.text,
            size: cx.size,
            scale: cx.scale,
            redraw_at: None,
            full: !retained || !top.backbuffer_valid,
            damage: None,
            blits: Vec::new(),
        };
        top.view.paint(&mut pcx, cx);
        top.redraw_at = pcx.redraw_at;
        sync_title_bar(&top.options, &mut top.title_bar, cx);
        let blits = std::mem::take(&mut pcx.blits);
        let damage = if retained && top.backbuffer_valid {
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
            let (_, back) = top.backbuffer.as_ref().unwrap();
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
                && let (Some((target, _)), Some(scratch)) = (&top.backbuffer, &top.scratch)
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
                    &top.scene,
                    &mut gfx.text,
                    back,
                    top.backbuffer.as_ref().map(|(t, _)| t),
                    size,
                    damage.is_none().then_some(top.options.background.get()),
                    scissors.as_deref(),
                );
                encode_ms = stats.encode_ms;
                top.backbuffer_valid = true;
                top.present_pending = true;
                // An atlas filled up: glyphs that didn't fit were left out
                // of this frame's damage and the atlas was reset. Repainting
                // only the next frame's damage would leave them missing
                // (D-1083): draw all of it again, with the reset atlas, and
                // don't show this frame meanwhile.
                if stats.needs_redraw && !top.atlas_redraw {
                    cx.redraw = true;
                    top.backbuffer_valid = false;
                    top.present_pending = false;
                    top.atlas_redraw = true;
                } else {
                    top.atlas_redraw = false;
                }
            }
            trace(format_args!(
                "frame: damage {:?}, present pending {}",
                damage_rects, top.present_pending
            ));
            if !top.present_pending {
                // Nothing to show, so no vsync wait: pace the animation to
                // the display instead of spinning (D-060).
                if top.animating {
                    top.paced_until = Some(start + Duration::from_secs_f32(cx.refresh_ms / 1000.0));
                }
                return;
            }
        }

        // Blocks until a swapchain image is free (vsync); excluded from CPU time.
        let acquire = Instant::now();
        let together = top.view.frame_with_layers(None);
        if top.resizing_until.is_none() && together != top.with_layers {
            crate::platform::set_presents_with_transaction(&top.surface, together);
        }
        top.with_layers = together;
        let texture = top.surface.get_current_texture();
        report_stall("acquiring a swapchain image", acquire);
        let texture = match texture {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Occluded => {
                top.occluded = true;
                cx.timer.pause();
                return;
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                top.surface.configure(&gfx.gpu.device, &top.config);
                cx.redraw = true;
                return;
            }
            _ => return,
        };
        top.occluded = false;
        if retained {
            let (back, _) = top.backbuffer.as_ref().unwrap();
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
            top.present_pending = false;
        } else {
            let view = texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let stats = gfx.renderer.render(
                &gfx.gpu,
                &top.scene,
                &mut gfx.text,
                &view,
                size,
                top.options.background.get(),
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
            if let Some(at) = top.asked_at.take() {
                eprintln!(
                    "window {}: first frame presented {:.0} ms after it was asked for",
                    top.id,
                    at.elapsed().as_secs_f32() * 1000.0
                );
            }
        }
        cx.timer
            .record(build + Duration::from_secs_f32(encode_ms / 1000.0));
        if let Some(at) = key_at.take()
            && trace_stalls()
        {
            key_latency.push(at.elapsed().as_secs_f32() * 1000.0);
        }
        if let Some(at) = input_at.take()
            && trace_stalls()
        {
            let ms = at.elapsed().as_secs_f32() * 1000.0;
            input_latency.push(ms);
            if ms > 25.0 {
                report_stall("input → present", at);
            }
        }

        if cx.a11y_dirty {
            cx.a11y_dirty = false;
            let view = &mut top.view;
            let t = Instant::now();
            top.adapter.update_if_active(|| view.accessibility(cx));
            report_stall("accessibility update", t);
        }
        // Pictures of the window asked for (an agent's screen context,
        // D-696): the whole window drawn again, offscreen, to a PNG.
        let captures: Vec<std::path::PathBuf> = cx.captures.borrow_mut().drain(..).collect();
        for path in captures {
            let mut scene = Scene::new(cx.scale);
            let mut pcx = PaintCx {
                scene: &mut scene,
                text: &mut gfx.text,
                size: cx.size,
                scale: cx.scale,
                redraw_at: None,
                full: true,
                damage: None,
                blits: Vec::new(),
            };
            top.view.paint(&mut pcx, cx);
            let size = (top.config.width, top.config.height);
            let rgba = gfx.renderer.snapshot(
                &gfx.gpu,
                &scene,
                &mut gfx.text,
                size,
                top.options.background.get(),
            );
            write_png(&path, size, &rgba);
            cx.redraw = true;
            cx.window.request_redraw();
        }
    }

    /// Open and close the secondary windows top-level window `t`'s view
    /// asked for, and ask those with something to draw for a frame.
    fn sync_windows(&mut self, event_loop: &ActiveEventLoop, t: usize) {
        for req in self.tops[t].view.take_window_requests() {
            match req {
                crate::kit::WindowRequest::Open(id, spec) => {
                    self.open_window(event_loop, t, id, spec)
                }
                crate::kit::WindowRequest::Close(id) => {
                    // Surface first, then the window; the IDE's window
                    // takes focus back.
                    let top = &mut self.tops[t];
                    let had = top.windows.len();
                    let overlay = top.windows.iter().any(|w| w.id == id && w.overlay);
                    for w in top.windows.iter().filter(|w| w.id == id) {
                        crate::platform::forget_title_bar(&w.window);
                        crate::platform::forget_corner_radius(&w.window);
                        if w.overlay {
                            crate::platform::forget_overlay(&w.window);
                        }
                    }
                    top.windows.retain(|w| w.id != id);
                    if top.windows.len() < had && !overlay {
                        top.cx.window.focus_window();
                    }
                }
            }
        }
        let top = &self.tops[t];
        for w in &top.windows {
            if top.view.window_dirty(w.id) || w.redraw_at.is_some_and(|t| Instant::now() >= t) {
                w.window.request_redraw();
            }
        }
    }

    fn open_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        t: usize,
        id: crate::kit::WinId,
        spec: crate::kit::WindowSpec,
    ) {
        let Some(gfx) = self.gfx.as_ref() else { return };
        let top = &mut self.tops[t];
        let attrs = Window::default_attributes()
            .with_title(spec.title.clone())
            .with_inner_size(LogicalSize::new(
                crate::zoom::to_os(spec.frame.w),
                crate::zoom::to_os(spec.frame.h),
            ))
            .with_min_inner_size(LogicalSize::new(
                crate::zoom::to_os(spec.min_size.0),
                crate::zoom::to_os(spec.min_size.1),
            ))
            .with_position(winit::dpi::LogicalPosition::new(
                crate::zoom::to_os(spec.frame.x),
                crate::zoom::to_os(spec.frame.y),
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
            crate::kit::WindowStyle::Overlay { hit_test, .. } => {
                crate::platform::configure_popup(&window);
                let _ = window.set_cursor_hittest(hit_test);
            }
            crate::kit::WindowStyle::Titled { title_bar, .. } => {
                crate::platform::set_title_bar(&window, title_bar * crate::zoom::zoom());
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
        let mut config = top.config.clone();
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
        let scale = crate::zoom::ui_scale(&window);
        top.view.window_opened(id, window.clone());
        let overlay = matches!(spec.style, crate::kit::WindowStyle::Overlay { .. });
        if overlay {
            // A child of the IDE's window (which shows it): after the
            // accessibility adapter, which must come first. A detached one
            // (D-917) is ordered above it but not its child.
            let detached = matches!(
                spec.style,
                crate::kit::WindowStyle::Overlay { detached: true, .. }
            );
            crate::platform::configure_overlay(&window, &top.cx.window, !detached);
        } else {
            crate::platform::order_above(&window, &top.cx.window);
        }
        window.set_visible(true);
        // An overlay never takes the keys (D-427).
        if !overlay {
            window.focus_window();
        }
        window.request_redraw();
        top.windows.push(Secondary {
            id,
            window,
            surface,
            config,
            scene: Scene::new(scale),
            adapter,
            backbuffer: None,
            backbuffer_valid: false,
            scratch: None,
            present_pending: false,
            resizing_until: None,
            with_layers: false,
            redraw_at: None,
            shadow_size: (0, 0),
            corner: None,
            titled,
            overlay,
            occluded_since: None,
        });
    }

    /// Draw secondary window `i` of top-level window `t` into its back
    /// buffer, then to the screen: a titled window only what changed, its
    /// scrolls blitted, as the main window; any other whole each time.
    fn frame_window(&mut self, t: usize, i: usize) {
        let (Some(top), Some(gfx)) = (self.tops.get_mut(t), self.gfx.as_mut()) else {
            return;
        };
        let cx = &mut top.cx;
        let w = &mut top.windows[i];
        let scale = crate::zoom::ui_scale(&w.window);
        let size = (w.config.width, w.config.height);
        if w.backbuffer
            .as_ref()
            .is_none_or(|(t, _)| (t.width(), t.height()) != size)
        {
            w.backbuffer = Some(gfx.renderer.create_target(&gfx.gpu, size));
            w.scratch = w
                .titled
                .then(|| gfx.renderer.create_target(&gfx.gpu, size).0);
            w.backbuffer_valid = false;
            w.present_pending = false;
        }
        w.scene.clear(scale);
        // A borderless window (a popup, an overlay) always whole: partial
        // repaints would blend over its see-through shadow and darken it.
        // A titled one is opaque (its root fills it), so only its damage,
        // like the main window: a big one (Settings) drawn whole on each
        // step of a scroll ran at half the display's rate.
        let full = !w.titled || !w.backbuffer_valid;
        let mut pcx = PaintCx {
            scene: &mut w.scene,
            text: &mut gfx.text,
            size: (size.0 as f32 / scale, size.1 as f32 / scale),
            scale,
            redraw_at: None,
            full,
            damage: None,
            blits: Vec::new(),
        };
        let painting = Instant::now();
        top.view.window_paint(w.id, &mut pcx, cx);
        w.redraw_at = pcx.redraw_at;
        let blits = std::mem::take(&mut pcx.blits);
        let damage = if full { None } else { pcx.damage.take() };
        trace(format_args!(
            "window frame: damage {:?}, paint {:.2} ms",
            damage.as_ref().map(Vec::len),
            painting.elapsed().as_secs_f64() * 1000.0
        ));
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
        let scissors: Option<Vec<[u32; 4]>> = damage.as_ref().map(|rects| {
            rects
                .iter()
                .map(|r| {
                    let x0 = (r.x * scale).floor().max(0.0) as u32;
                    let y0 = (r.y * scale).floor().max(0.0) as u32;
                    let x1 = ((r.x + r.w) * scale).ceil().max(0.0) as u32;
                    let y1 = ((r.y + r.h) * scale).ceil().max(0.0) as u32;
                    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
                })
                .filter(|[_, _, w, h]| *w > 0 && *h > 0)
                .collect()
        });
        // scrollRect:by: moves first, then the damage on top.
        if damage.is_some()
            && let Some(scratch) = &w.scratch
        {
            for b in &blits {
                let r = b.rect;
                let x0 = (r.x * scale).round().max(0.0) as u32;
                let y0 = (r.y * scale).round().max(0.0) as u32;
                let x1 = ((r.x + r.w) * scale).round().max(0.0) as u32;
                let y1 = ((r.y + r.h) * scale).round().max(0.0) as u32;
                gfx.renderer.blit(
                    &gfx.gpu,
                    target,
                    scratch,
                    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)],
                    (b.dx * scale).round() as i32,
                    (b.dy * scale).round() as i32,
                );
            }
        }
        if scissors.as_ref().is_none_or(|v| !v.is_empty()) {
            let stats = gfx.renderer.render_region(
                &gfx.gpu,
                &w.scene,
                &mut gfx.text,
                back,
                Some(target),
                size,
                damage.is_none().then_some(Color::rgba(0.0, 0.0, 0.0, 0.0)),
                scissors.as_deref(),
            );
            w.backbuffer_valid = true;
            w.present_pending = true;
            if stats.needs_redraw {
                w.window.request_redraw();
                // An atlas filled up: glyphs left out of a partial frame
                // would stay missing (D-1083), so all of it again, with
                // the reset atlas, before it's shown.
                if damage.is_some() {
                    w.backbuffer_valid = false;
                    w.present_pending = false;
                    return;
                }
            }
        }
        // Nothing changed and nothing waiting: no present.
        if !w.present_pending {
            if cx.a11y_dirty
                && let Some(update) = top.view.window_accessibility(w.id)
            {
                w.adapter.update_if_active(|| update);
            }
            return;
        }
        let together = top.view.frame_with_layers(Some(w.id));
        if w.resizing_until.is_none() && together != w.with_layers {
            crate::platform::set_presents_with_transaction(&w.surface, together);
        }
        w.with_layers = together;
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
        w.present_pending = false;
        trace(format_args!("window present"));
        // A popup's shape (rounded corners) is in its pixels: the system
        // shadow follows once told, when the size changes.
        if !w.titled && w.shadow_size != size {
            w.shadow_size = size;
            crate::platform::invalidate_shadow(&w.window);
        }
        if cx.a11y_dirty
            && let Some(update) = top.view.window_accessibility(w.id)
        {
            w.adapter.update_if_active(|| update);
        }
    }

    /// An event for secondary window `i` of top-level window `t`.
    fn window_event_secondary(&mut self, t: usize, i: usize, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_ref() else { return };
        let top = &mut self.tops[t];
        let w = &mut top.windows[i];
        w.adapter.process_event(&w.window, &event);
        let id = w.id;
        match &event {
            WindowEvent::Resized(size) => {
                w.config.width = size.width.max(1);
                w.config.height = size.height.max(1);
                w.surface.configure(&gfx.gpu.device, &w.config);
                w.backbuffer_valid = false;
                // Live resize (D-048): the new size and the frame drawn
                // for it shown together, or AppKit shows the old frame in
                // the new size first and the content jumps.
                if w.resizing_until.is_none() {
                    crate::platform::set_presents_with_transaction(&w.surface, true);
                }
                w.resizing_until = Some(Instant::now() + RESIZE_SETTLE);
                top.view.window_event(id, &mut top.cx, &event);
                // Drawn now, not at RedrawRequested: by then AppKit has
                // already shown the resized window with the old frame.
                self.frame_window(t, i);
                return;
            }
            WindowEvent::RedrawRequested => {
                self.frame_window(t, i);
                return;
            }
            // Its top-level window's menus while it has the keys.
            WindowEvent::Focused(true) => self.key = Some(top.id),
            _ => {}
        }
        top.view.window_event(id, &mut top.cx, &event);
    }

    /// Apply requests the views made while handling an event.
    fn flush(&mut self, event_loop: &ActiveEventLoop) {
        let mut opens = Vec::new();
        let mut replaces = Vec::new();
        let mut closes = Vec::new();
        let mut focus = None;
        for t in 0..self.tops.len() {
            self.sync_windows(event_loop, t);
            let top = &mut self.tops[t];
            let cx = &mut top.cx;
            if cx.exit.get() {
                self.relaunch = cx.relaunch.borrow_mut().take();
                event_loop.exit();
                return;
            }
            opens.append(&mut cx.open.borrow_mut());
            if let Some(args) = cx.replace.borrow_mut().take() {
                replaces.push((top.id, args));
            }
            if cx.close.take() {
                closes.push(top.id);
            }
            if let Some(f) = cx.focus.take() {
                focus = Some(f);
            }
            if cx.redraw && !top.occluded {
                cx.redraw = false;
                trace(format_args!("request_redraw"));
                cx.window.request_redraw();
            }
        }
        for args in opens {
            self.open_requested(event_loop, args, None);
        }
        // This Window: the new one in its place, then it closes.
        for (id, args) in replaces {
            if self.open_requested(event_loop, args, Some(id)).is_some() {
                closes.push(id);
            }
        }
        if let Some(f) = focus {
            self.focus_top(f);
        }
        for id in closes {
            if let Some(i) = self.top_index(id) {
                self.close_top(event_loop, i);
            }
        }
    }

    /// Which top-level window, and which of its secondary windows, a native
    /// window is.
    fn find(&self, id: WindowId) -> Option<(usize, Option<usize>)> {
        self.tops.iter().enumerate().find_map(|(t, top)| {
            if top.cx.window.id() == id {
                Some((t, None))
            } else {
                top.windows
                    .iter()
                    .position(|w| w.window.id() == id)
                    .map(|i| (t, Some(i)))
            }
        })
    }
}

impl ApplicationHandler<UiEvent> for Host {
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
        for top in &mut self.tops {
            top.frame.note(&top.cx.window);
            self.app.framed(top.id, top.frame);
        }
        self.app.quitting();
        for top in &mut self.tops {
            top.view.will_exit();
        }
        // Restart: the app again, now that everything's saved.
        if let Some(args) = self.relaunch.take() {
            let args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
            if let Err(e) = crate::platform::open_instance_with(&args) {
                eprintln!("oxide: can't start again: {e}");
            }
        }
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

impl Host {
    fn window_event_inner(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: WindowId,
        event: WindowEvent,
    ) {
        let Some((t, secondary)) = self.find(id) else {
            return;
        };
        // A secondary window's (ADR 0013).
        if let Some(i) = secondary {
            self.window_event_secondary(t, i, event);
            self.flush(event_loop);
            return;
        }
        let mut resized = false;
        let Some(gfx) = self.gfx.as_mut() else {
            return;
        };
        let top = &mut self.tops[t];
        let cx = &mut top.cx;
        top.adapter.process_event(&cx.window, &event);
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
            top.frame.note(&cx.window);
        }
        match &event {
            // Closing a window closes it (its view saves); the app quits
            // after the last unless it shows another (ADR 0022).
            WindowEvent::CloseRequested => cx.close.set(true),
            // Already this size (a zoom's frame applied it, D-358): drawn.
            WindowEvent::Resized(_)
                if surface_size(&cx.window) == (top.config.width, top.config.height)
                    && top.zooming.is_some() => {}
            WindowEvent::Resized(_) => {
                sync_title_bar(&top.options, &mut top.title_bar, cx);
                (top.config.width, top.config.height) = surface_size(&cx.window);
                top.surface.configure(&gfx.gpu.device, &top.config);
                cx.size = (
                    top.config.width as f32 / cx.scale,
                    top.config.height as f32 / cx.scale,
                );
                cx.accessibility_changed();
                // Live resize (D-048): present in Core Animation's
                // transaction while resizing, and draw synchronously below,
                // so the new size and the new frame appear together.
                if top.resizing_until.is_none() {
                    crate::platform::set_presents_with_transaction(&top.surface, true);
                }
                top.resizing_until = Some(Instant::now() + RESIZE_SETTLE);
                resized = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                cx.scale = snapshot_scale().unwrap_or(*scale_factor as f32) * crate::zoom::zoom();
                cx.accessibility_changed();
            }
            // The system's light or dark appearance (D-591).
            WindowEvent::ThemeChanged(t) => {
                crate::theme::set_system_dark(*t == winit::window::Theme::Dark);
                cx.window.request_redraw();
            }
            WindowEvent::Occluded(occluded) => {
                top.occluded = *occluded;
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
                if let Some(pos) = crate::zoom::mouse_in_window(&cx.window) {
                    cx.cursor = Some(pos);
                }
            }
            // Owned windows stay above the IDE's (ADR 0013): a pinned popup
            // doesn't drop behind it when it's clicked. Its menus are the
            // app's while it has the keys (ADR 0022).
            WindowEvent::Focused(true) => {
                for w in &top.windows {
                    crate::platform::order_above(&w.window, &cx.window);
                }
                self.key = Some(top.id);
            }
            WindowEvent::RedrawRequested => {
                self.frame(t);
                let top = &mut self.tops[t];
                if !top.animating {
                    top.cx.timer.pause();
                }
            }
            _ => {}
        }
        if !matches!(event, WindowEvent::RedrawRequested) {
            let top = &mut self.tops[t];
            top.view.event(&mut top.cx, &event);
        }
        if resized && !self.tops[t].occluded {
            // Don't wait for RedrawRequested: by then AppKit has already
            // shown the resized window with the old (stretched) frame.
            self.frame(t);
        }
        self.flush(event_loop);
    }

    fn user_event_inner(&mut self, event_loop: &ActiveEventLoop, event: UiEvent) {
        match event {
            UiEvent::Accessibility(e) => {
                let Some((t, secondary)) = self.find(e.window_id) else {
                    return;
                };
                let top = &mut self.tops[t];
                match secondary {
                    Some(i) => {
                        let w = &mut top.windows[i];
                        match &e.window_event {
                            accesskit_winit::WindowEvent::InitialTreeRequested => {
                                if let Some(update) = top.view.window_accessibility(w.id) {
                                    w.adapter.update_if_active(|| update);
                                }
                            }
                            accesskit_winit::WindowEvent::ActionRequested(request) => {
                                top.view.window_accessibility_action(
                                    w.id,
                                    &mut top.cx,
                                    request.clone(),
                                );
                            }
                            accesskit_winit::WindowEvent::AccessibilityDeactivated => {}
                        }
                    }
                    None => match e.window_event {
                        accesskit_winit::WindowEvent::InitialTreeRequested => {
                            let (view, cx) = (&mut top.view, &top.cx);
                            top.adapter.update_if_active(|| view.accessibility(cx));
                        }
                        accesskit_winit::WindowEvent::ActionRequested(request) => {
                            top.view.accessibility_action(&mut top.cx, request);
                        }
                        accesskit_winit::WindowEvent::AccessibilityDeactivated => {}
                    },
                }
            }
            // Every window's view hears a wake: each checks its own
            // channels.
            UiEvent::Wake => {
                WAKE_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel);
                for top in &mut self.tops {
                    top.view.wake(&mut top.cx);
                }
            }
            // A window asked for from outside: as a window's request.
            UiEvent::Open(args) => {
                self.open_requested(event_loop, args, None);
            }
            // A menu's choice goes to the window with the keys.
            UiEvent::Menu(id, by_key) => {
                if let Some(k) = self.key_index() {
                    let top = &mut self.tops[k];
                    top.view.menu_item(&mut top.cx, &id, by_key);
                }
            }
        }
        self.flush(event_loop);
    }

    fn new_events_inner(&mut self, _event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        // Occlusion poll: retry a frame each time the 100 ms timer fires.
        // Paced animation frames (see `paced_until`) resume the same way.
        if matches!(cause, winit::event::StartCause::ResumeTimeReached { .. }) {
            for top in &self.tops {
                if top.occluded || top.animating {
                    top.cx.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait_inner(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        // The earliest any window wants the loop back.
        let mut next: Option<Instant> = None;
        let mut at = |t: Instant| next = Some(next.map_or(t, |n: Instant| n.min(t)));
        for top in &mut self.tops {
            // wgpu reports `Occluded` from the window's occlusion state,
            // which can be briefly "hidden" right after the window is
            // shown, and winit only sends `Occluded(false)` if it saw the
            // window become hidden. So while occluded, poll at 10 Hz
            // instead of waiting for an event that may never come
            // (D-022). `new_events` requests the retry when
            // the timer fires. In the first second after the window is
            // shown, every 8 ms: the first frame is usually ready before
            // macOS calls the window visible (D-206).
            if top.occluded {
                let just_shown = top
                    .shown_at
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(1));
                at(now + Duration::from_millis(if just_shown { 8 } else { 100 }));
                continue;
            }
            // Leave live-resize mode once resize events stop.
            if let Some(until) = top.resizing_until {
                if now >= until {
                    top.resizing_until = None;
                    crate::platform::set_presents_with_transaction(&top.surface, false);
                } else {
                    // A zoom drives its own resizes (no AppKit events
                    // come): its next step a display frame on, not when
                    // resizing settles (D-358).
                    let step = match top.zooming {
                        Some(_) => now + Duration::from_secs_f32(top.cx.refresh_ms / 1000.0),
                        None => until,
                    };
                    at(step.min(until));
                    continue;
                }
            }
            // Timed redraws (caret blink): sleep until due, then draw
            // once. Secondary windows' too (ADR 0013).
            for w in &mut top.windows {
                // Out of live-resize mode once resize events stop.
                if let Some(until) = w.resizing_until {
                    if now >= until {
                        w.resizing_until = None;
                        crate::platform::set_presents_with_transaction(&w.surface, false);
                    } else {
                        at(until);
                    }
                }
                if w.redraw_at.is_some_and(|t| now >= t) {
                    w.redraw_at = None;
                    w.window.request_redraw();
                }
                if let Some(t) = w.redraw_at {
                    at(t);
                }
            }
            if let Some(due) = top.redraw_at
                && !top.animating
            {
                if now >= due {
                    trace(format_args!("timed redraw due"));
                    top.redraw_at = None;
                    top.cx.redraw = true;
                } else {
                    at(due);
                }
            }
            // Redraw on demand: keep producing frames only while
            // animating. A frame that presented nothing didn't block on
            // vsync, so wait a refresh for the next (`new_events` requests
            // it); requesting it now would spin (D-046, D-060).
            if top.animating {
                if let Some(paced) = top.paced_until.take() {
                    at(paced);
                } else {
                    trace(format_args!("animating: next frame"));
                    top.cx.redraw = true;
                }
            }
        }
        event_loop.set_control_flow(match next {
            Some(t) => ControlFlow::WaitUntil(t),
            None => ControlFlow::Wait,
        });
        self.flush(event_loop);
    }
}

/// One `OXIDE_SNAPSHOT_INPUT` step for a top-level window, headless; a
/// `wait:ms` step's wait.
fn snapshot_step(
    top: &mut Top,
    snap_windows: &mut [(crate::kit::WinId, oxide_render::Rect)],
    step: &str,
) -> Option<Duration> {
    let view = &mut top.view;
    let cx = &mut top.cx;
    match step.split_once(':') {
        Some(("action", a)) => view.menu_item(cx, a, false),
        // A menu item chosen by its key equivalent, as AppKit sends it
        // (D-851): what the item's keys are bound to ahead of it first.
        Some(("menukey", a)) => view.menu_item(cx, a, true),
        // `key:cmd+k`: a key pressed, through the keymap as the window's
        // keys are (two-stroke shortcuts too, D-901).
        Some(("key", k)) => view.remote_key(cx, k, ""),
        // Typing goes to the window with focus (ADR 0013).
        Some(("text", t)) => {
            let e = WindowEvent::Ime(winit::event::Ime::Commit(t.to_string()));
            match view.key_window() {
                Some(id) => view.window_event(id, cx, &e),
                None => view.event(cx, &e),
            }
        }
        // `click:x,y`: a left click at logical px, `rclick:x,y` a right
        // one; `move:x,y` moves the mouse there (hover, or a drag while
        // pressed); `press:x,y` and `release:x,y` the left button's halves
        // (a drag, D-344).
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
                let device_id = winit::event::DeviceId::dummy();
                let button = if kind == "rclick" {
                    winit::event::MouseButton::Right
                } else {
                    winit::event::MouseButton::Left
                };
                // In a secondary window: its own coordinates (its scale
                // is 1 headless).
                let origin = screen_origin(&cx.window);
                let inside = snap_windows.iter().rev().find(|(_, f)| {
                    let (rx, ry) = (f.x - origin.0, f.y - origin.1);
                    x >= rx && x < rx + f.w && y >= ry && y < ry + f.h
                });
                if let Some(&(id, f)) = inside {
                    let (lx, ly) = (x - (f.x - origin.0), y - (f.y - origin.1));
                    view.window_event(
                        id,
                        cx,
                        &WindowEvent::CursorMoved {
                            device_id,
                            position: winit::dpi::PhysicalPosition::new(lx as f64, ly as f64),
                        },
                    );
                    for &state in states {
                        view.window_event(
                            id,
                            cx,
                            &WindowEvent::MouseInput {
                                device_id,
                                state,
                                button,
                            },
                        );
                    }
                    return None;
                }
                cx.cursor = Some((x, y));
                let at =
                    winit::dpi::PhysicalPosition::new((x * cx.scale) as f64, (y * cx.scale) as f64);
                view.event(
                    cx,
                    &WindowEvent::CursorMoved {
                        device_id,
                        position: at,
                    },
                );
                for &state in states {
                    view.event(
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
        // `scroll:x,y,dy`: a trackpad's precise scroll of `dy` logical px
        // (positive: towards the end) with the mouse at x,y.
        Some(("scroll", rest)) => {
            let v: Vec<f32> = rest
                .split(',')
                .filter_map(|v| v.trim().parse::<f32>().ok())
                .collect();
            if let [x, y, dy] = v[..] {
                cx.cursor = Some((x, y));
                let device_id = winit::event::DeviceId::dummy();
                view.event(
                    cx,
                    &WindowEvent::CursorMoved {
                        device_id,
                        position: winit::dpi::PhysicalPosition::new(
                            (x * cx.scale) as f64,
                            (y * cx.scale) as f64,
                        ),
                    },
                );
                view.event(
                    cx,
                    &WindowEvent::MouseWheel {
                        device_id,
                        delta: winit::event::MouseScrollDelta::PixelDelta(
                            winit::dpi::PhysicalPosition::new(0.0, -(dy * cx.scale) as f64),
                        ),
                        phase: winit::event::TouchPhase::Moved,
                    },
                );
            }
        }
        // `drop:x,y,path`: a file dragged in from another app dropped at
        // logical px (D-285), as winit reports it. `hover:x,y,path`: held
        // there; `hover:` ends it.
        Some(("hover", "")) => view.event(cx, &WindowEvent::HoveredFileCancelled),
        Some((what @ ("drop" | "hover"), rest)) => {
            let mut it = rest.splitn(3, ',');
            if let (Some(Ok(x)), Some(Ok(y)), Some(path)) = (
                it.next().map(|v| v.trim().parse::<f32>()),
                it.next().map(|v| v.trim().parse::<f32>()),
                it.next(),
            ) {
                cx.cursor = Some((x, y));
                let path = path.trim().into();
                let event = if what == "drop" {
                    WindowEvent::DroppedFile(path)
                } else {
                    WindowEvent::HoveredFile(path)
                };
                view.event(cx, &event);
            }
        }
        // `blur` and `focus`: the window goes to the background and comes
        // back (D-249).
        None if step == "blur" || step == "focus" => {
            view.event(cx, &WindowEvent::Focused(step == "focus"));
        }
        Some(("wait", ms)) => {
            return Some(Duration::from_millis(ms.parse().unwrap_or(0)));
        }
        _ => eprintln!("OXIDE_SNAPSHOT_INPUT: can't do {step:?}"),
    }
    None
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

/// The UI zoom changed (D-591): the scale `top` draws at and the size it
/// lays out in, and the title bar's height, again; everything redrawn at
/// the new scale.
fn sync_zoom(top: &mut Top) {
    if top.zoom == crate::zoom::zoom() {
        return;
    }
    top.zoom = crate::zoom::zoom();
    let cx = &mut top.cx;
    cx.scale = draw_scale(&cx.window);
    cx.size = (
        top.config.width as f32 / cx.scale,
        top.config.height as f32 / cx.scale,
    );
    top.title_bar = -1.0;
    sync_title_bar(&top.options, &mut top.title_bar, cx);
    cx.accessibility_changed();
    top.backbuffer_valid = false;
}

fn sync_title_bar(options: &HostOptions, title_bar: &mut f32, cx: &mut Cx) {
    let want = if cx.window.fullscreen().is_some() {
        0.0
    } else {
        crate::theme::metrics().header
    };
    if options.transparent_titlebar && want != *title_bar {
        *title_bar = want;
        let z = crate::zoom::zoom();
        let made = crate::platform::set_title_bar(&cx.window, want * z) / z;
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
