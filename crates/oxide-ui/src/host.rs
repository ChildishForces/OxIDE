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

/// Events delivered to the event loop from other threads.
#[derive(Debug)]
pub enum UiEvent {
    Accessibility(accesskit_winit::Event),
    /// A background thread has results for the view; see [`Waker`].
    Wake,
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

    /// Called on the UI thread after a [`Waker::wake`] from another thread.
    fn wake(&mut self, cx: &mut Cx) {
        let _ = cx;
    }
}

struct Gfx {
    gpu: GpuContext,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    text: TextSystem,
    scene: Scene,
    adapter: accesskit_winit::Adapter,
}

struct Host<V: View> {
    view: V,
    options: HostOptions,
    proxy: EventLoopProxy<UiEvent>,
    gfx: Option<Gfx>,
    cx: Option<Cx>,
    last_frame: Instant,
    animating: bool,
    occluded: bool,
    /// Timed redraw requested by the last paint (see `PaintCx::redraw_at`).
    redraw_at: Option<Instant>,
}

/// Open a window and run `view` until it exits.
pub fn run<V: View>(view: V, options: HostOptions) {
    let event_loop = EventLoop::<UiEvent>::with_user_event()
        .build()
        .expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut host = Host {
        view,
        options,
        proxy: event_loop.create_proxy(),
        gfx: None,
        cx: None,
        last_frame: Instant::now(),
        animating: true,
        occluded: false,
        redraw_at: None,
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
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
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
        config.desired_maximum_frame_latency = 2;
        surface.configure(&gpu.device, &config);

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
        gfx.scene.clear(cx.scale);
        let mut pcx = PaintCx {
            scene: &mut gfx.scene,
            text: &mut gfx.text,
            size: cx.size,
            scale: cx.scale,
            redraw_at: None,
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
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        let (cx, gfx) = (self.cx.as_mut().unwrap(), self.gfx.as_mut().unwrap());

        let start = Instant::now();
        self.animating = self.view.update(cx, dt);
        gfx.scene.clear(cx.scale);
        let mut pcx = PaintCx {
            scene: &mut gfx.scene,
            text: &mut gfx.text,
            size: cx.size,
            scale: cx.scale,
            redraw_at: None,
        };
        self.view.paint(&mut pcx, cx);
        self.redraw_at = pcx.redraw_at;
        let build = start.elapsed();

        // Blocks until a swapchain image is free (vsync); excluded from CPU time.
        let texture = match gfx.surface.get_current_texture() {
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
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let stats = gfx.renderer.render(
            &gfx.gpu,
            &gfx.scene,
            &mut gfx.text,
            &view,
            (gfx.config.width, gfx.config.height),
            self.options.background,
        );
        cx.window.pre_present_notify();
        gfx.gpu.queue.present(texture);
        cx.timer
            .record(build + Duration::from_secs_f32(stats.encode_ms / 1000.0));
        if stats.needs_redraw {
            cx.redraw = true;
        }

        if cx.a11y_dirty {
            cx.a11y_dirty = false;
            let view = &mut self.view;
            gfx.adapter.update_if_active(|| view.accessibility(cx));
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

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let (Some(cx), Some(gfx)) = (self.cx.as_mut(), self.gfx.as_mut()) else {
            return;
        };
        gfx.adapter.process_event(&cx.window, &event);
        match &event {
            WindowEvent::CloseRequested => cx.exit = true,
            WindowEvent::Resized(size) => {
                gfx.config.width = size.width.max(1);
                gfx.config.height = size.height.max(1);
                gfx.surface.configure(&gfx.gpu.device, &gfx.config);
                cx.size = (
                    gfx.config.width as f32 / cx.scale,
                    gfx.config.height as f32 / cx.scale,
                );
                cx.accessibility_changed();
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
        self.flush(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UiEvent) {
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
        }
        self.flush(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // wgpu reports `Occluded` from the window's occlusion state, which can
        // be briefly "hidden" right after the window is shown, and winit only
        // sends `Occluded(false)` if it saw the window become hidden. So
        // while occluded, poll at 10 Hz instead of waiting for an event that
        // may never come (DECISIONS.md D-022).
        if self.occluded {
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(100),
            ));
            if let Some(cx) = self.cx.as_ref() {
                cx.window.request_redraw();
            }
            return;
        }
        // Timed redraws (caret blink): sleep until due, then draw once.
        match self.redraw_at {
            Some(at) if !self.animating => {
                if Instant::now() >= at {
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
        if self.animating
            && !self.occluded
            && let Some(cx) = self.cx.as_mut()
        {
            cx.redraw = true;
        }
        self.flush(event_loop);
    }
}
