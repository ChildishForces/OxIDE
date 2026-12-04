//! Phase 0 renderer spike.
//!
//! Renders a synthetic 100k-line file in a JetBrains-like shell (tool window,
//! gutter, status bar, popup) and measures frame pacing.
//!
//! Interactive: scroll, `Cmd+1` toggles the tool window, `P` toggles the
//! popup, `Esc` quits.
//! Benchmark: `--bench [seconds]` auto-scrolls (steady, then random jumps)
//! while toggling the tool window and popup, prints a report and exits.

mod doc;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oxide_render::{
    Color, GpuContext, Quad, Rect, Renderer, Scene, ShapedLine, TextStyle, TextSystem,
};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use doc::palette;
use oxide_ui::anim::{Momentum, Spring};
use oxide_ui::stats::{self, FrameTimer, Summary};

const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 1.5;
const LH: f32 = FONT_SIZE * LINE_HEIGHT;
const PANEL_WIDTH: f32 = 260.0;
const GUTTER: f32 = 64.0;
const STATUS: f32 = 24.0;
const TREE_ROWS: usize = 50_000;

struct Args {
    lines: usize,
    bench: Option<f32>,
    snapshot: Option<String>,
    popup: bool,
}

fn parse_args() -> Args {
    let mut args = Args {
        lines: 100_000,
        bench: None,
        snapshot: None,
        popup: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--lines" => args.lines = it.next().and_then(|v| v.parse().ok()).unwrap_or(100_000),
            "--bench" => args.bench = Some(it.next().and_then(|v| v.parse().ok()).unwrap_or(10.0)),
            "--snapshot" => args.snapshot = it.next(),
            "--popup" => args.popup = true,
            other => eprintln!("ignoring unknown argument {other}"),
        }
    }
    args
}

struct Gfx {
    window: Arc<Window>,
    gpu: GpuContext,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    text: TextSystem,
    scene: Scene,
}

struct Bench {
    start: Instant,
    duration: f32,
    next_toggle: f32,
    rng: u64,
}

struct App {
    args: Args,
    doc: Vec<String>,
    gfx: Option<Gfx>,
    style: TextStyle,
    modifiers: ModifiersState,

    scroll: f32,
    momentum: Momentum,
    panel: Spring,
    popup: Spring,
    current_line: usize,

    lines: HashMap<usize, ShapedLine>,
    numbers: HashMap<usize, ShapedLine>,
    tree: HashMap<usize, ShapedLine>,
    overlay: Option<ShapedLine>,
    overlay_updated: Instant,

    timer: FrameTimer,
    last_frame: Instant,
    refresh_ms: f32,
    bench: Option<Bench>,
    shaped_this_frame: usize,
    occluded: bool,
}

impl App {
    fn new(args: Args) -> Self {
        let t = Instant::now();
        let doc = doc::generate(args.lines);
        eprintln!("generated {} lines in {:?}", doc.len(), t.elapsed());
        Self {
            args,
            doc,
            gfx: None,
            style: TextStyle {
                family: Cow::Borrowed("JetBrains Mono, Menlo, monospace"),
                size: FONT_SIZE,
                line_height: LINE_HEIGHT,
                cell_grid: false,
                weight: 400.0,
                ligatures: true,
            },
            modifiers: ModifiersState::empty(),
            scroll: 0.0,
            momentum: Momentum { velocity: 0.0 },
            panel: Spring::new(PANEL_WIDTH, 300.0),
            popup: Spring::new(0.0, 400.0),
            current_line: 12,
            lines: HashMap::new(),
            numbers: HashMap::new(),
            tree: HashMap::new(),
            overlay: None,
            overlay_updated: Instant::now(),
            timer: FrameTimer::new(),
            last_frame: Instant::now(),
            refresh_ms: 1000.0 / 60.0,
            bench: None,
            shaped_this_frame: 0,
            occluded: false,
        }
    }

    fn animating(&self) -> bool {
        !self.occluded
            && (self.bench.is_some()
                || self.momentum.velocity != 0.0
                || !self.panel.is_settled()
                || !self.popup.is_settled())
    }

    fn viewport(&self) -> (f32, f32) {
        let gfx = self.gfx.as_ref().unwrap();
        let scale = gfx.window.scale_factor() as f32;
        (
            gfx.config.width as f32 / scale,
            gfx.config.height as f32 / scale,
        )
    }

    fn max_scroll(&self) -> f32 {
        let (_, h) = self.viewport();
        (self.doc.len() as f32 * LH - (h - STATUS)).max(0.0)
    }

    fn clear_caches(&mut self) {
        self.lines.clear();
        self.numbers.clear();
        self.tree.clear();
        self.overlay = None;
    }

    fn update(&mut self, dt: f32, event_loop: &ActiveEventLoop) {
        if let Some(bench) = &mut self.bench {
            let t = bench.start.elapsed().as_secs_f32();
            if t >= bench.duration {
                self.report();
                event_loop.exit();
                return;
            }
            if t < bench.duration / 2.0 {
                // Phase 1: steady fast scroll (~150 lines/s).
                self.scroll += 3000.0 * dt;
            } else {
                // Phase 2: random jumps every frame, so every visible line is
                // a shaping cache miss — the worst case for "go to line".
                bench.rng ^= bench.rng << 13;
                bench.rng ^= bench.rng >> 7;
                bench.rng ^= bench.rng << 17;
                let max = self.doc.len() as f32 * LH;
                self.scroll = (bench.rng % 1_000_000) as f32 / 1_000_000.0 * max;
            }
            if t >= bench.next_toggle {
                bench.next_toggle += 0.75;
                self.panel.target = if self.panel.target > 0.0 {
                    0.0
                } else {
                    PANEL_WIDTH
                };
                self.popup.target = 1.0 - self.popup.target;
            }
        }
        self.scroll += self.momentum.step(dt);
        self.panel.step(dt);
        self.popup.step(dt);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn shape<'a>(
        cache: &'a mut HashMap<usize, ShapedLine>,
        text: &mut TextSystem,
        style: &TextStyle,
        scale: f32,
        key: usize,
        counter: &mut usize,
        make: impl FnOnce() -> (String, Vec<(std::ops::Range<usize>, Color)>, Color),
    ) -> &'a ShapedLine {
        cache.entry(key).or_insert_with(|| {
            *counter += 1;
            let (s, spans, color) = make();
            text.shape_line(&s, &spans, color, style, scale)
        })
    }

    fn build_scene(&mut self) {
        let (w, h) = self.viewport();
        let gfx = self.gfx.as_mut().unwrap();
        let scale = gfx.window.scale_factor() as f32;
        let scene = &mut gfx.scene;
        let text = &mut gfx.text;
        let style = &self.style;
        scene.clear(scale);
        self.shaped_this_frame = 0;
        let counter = &mut self.shaped_this_frame;

        let body_h = h - STATUS;
        let panel_w = self.panel.value.max(0.0);

        // Tool window: a project tree, sliding in from the left.
        if panel_w > 0.5 {
            let panel = Rect::new(0.0, 0.0, panel_w, body_h);
            scene.quad(Quad::fill(panel, palette::PANEL));
            scene.quad(Quad::fill(
                Rect::new(panel_w - 1.0, 0.0, 1.0, body_h),
                palette::BORDER,
            ));
            scene.push_clip(Rect::new(0.0, 0.0, panel_w - 1.0, body_h));
            // Content is laid out at full width and slides with the panel.
            let x = panel_w - PANEL_WIDTH;
            let rows = (body_h / 22.0) as usize + 1;
            for row in 0..rows.min(TREE_ROWS) {
                let y = 4.0 + row as f32 * 22.0;
                if row == 3 {
                    scene.quad(Quad::fill(
                        Rect::new(0.0, y, panel_w, 22.0),
                        palette::SELECTION,
                    ));
                }
                let line = Self::shape(&mut self.tree, text, style, scale, row, counter, || {
                    let depth = row % 4;
                    let label = format!(
                        "{}{} {}",
                        "    ".repeat(depth),
                        if depth < 3 { "▾" } else { " " },
                        if depth < 3 {
                            format!("module_{row}")
                        } else {
                            format!("file_{row}.rs")
                        }
                    );
                    (label, Vec::new(), palette::TEXT)
                });
                let ty = y + (22.0 - line.height / scale) / 2.0;
                text.paint_line(scene, line, (x + 12.0, ty));
            }
            scene.pop_clip();
        }

        // Editor: gutter + text.
        let ex = panel_w;
        let ew = (w - ex).max(0.0);
        scene.quad(Quad::fill(
            Rect::new(ex, 0.0, GUTTER, body_h),
            palette::GUTTER,
        ));
        let first = (self.scroll / LH) as usize;
        let count = (body_h / LH) as usize + 2;
        let last = (first + count).min(self.doc.len());

        scene.push_clip(Rect::new(ex, 0.0, ew, body_h));
        for i in first..last {
            let y = i as f32 * LH - self.scroll;
            if i == self.current_line {
                scene.quad(Quad::fill(
                    Rect::new(ex + GUTTER, y, ew - GUTTER, LH),
                    palette::CURRENT_LINE,
                ));
            }
            let num = Self::shape(&mut self.numbers, text, style, scale, i, counter, || {
                ((i + 1).to_string(), Vec::new(), palette::LINE_NUMBER)
            });
            let nx = ex + GUTTER - 12.0 - num.width / scale;
            text.paint_line(scene, num, (nx, y));

            scene.push_clip(Rect::new(ex + GUTTER, 0.0, ew - GUTTER, body_h));
            let doc = &self.doc;
            let line = Self::shape(&mut self.lines, text, style, scale, i, counter, || {
                let s = doc[i].clone();
                let spans = doc::highlight(&s);
                (s, spans, palette::TEXT)
            });
            text.paint_line(scene, line, (ex + GUTTER + 8.0, y));
            scene.pop_clip();
        }
        // Caret.
        let caret_y = self.current_line as f32 * LH - self.scroll;
        scene.quad(Quad::fill(
            Rect::new(ex + GUTTER + 8.0 + 7.8 * 4.0, caret_y + 2.0, 2.0, LH - 4.0),
            palette::TEXT,
        ));
        scene.pop_clip();

        // Status bar with live stats.
        scene.quad(Quad::fill(
            Rect::new(0.0, body_h, w, STATUS),
            palette::PANEL,
        ));
        scene.quad(Quad::fill(Rect::new(0.0, body_h, w, 1.0), palette::BORDER));
        if self.overlay.is_none() || self.overlay_updated.elapsed() > Duration::from_millis(250) {
            let (interval, cpu) = self.timer.recent(120);
            let label = format!(
                "{:.0} Hz display | interval p50 {:.2} p99 {:.2} ms | cpu p50 {:.2} p99 {:.2} ms | {} quads {} glyphs | atlas {} ({:.1}%) | line {}/{}",
                1000.0 / self.refresh_ms,
                interval.p50,
                interval.p99,
                cpu.p50,
                cpu.p99,
                scene.quad_count(),
                scene.sprite_count(),
                text.atlas_glyphs(),
                text.atlas_occupancy() * 100.0,
                first + 1,
                self.doc.len(),
            );
            self.overlay = Some(text.shape_line(&label, &[], palette::LINE_NUMBER, style, scale));
            self.overlay_updated = Instant::now();
        }
        let overlay = self.overlay.as_ref().unwrap();
        text.paint_line(
            scene,
            overlay,
            (10.0, body_h + (STATUS - overlay.height / scale) / 2.0),
        );

        // Completion-style popup on its own layer, fading and rising in.
        let a = self.popup.value.clamp(0.0, 1.0);
        if a > 0.01 {
            scene.push_layer();
            let pw = 420.0;
            let ph = 8.0 * LH + 8.0;
            let px = ex + GUTTER + 120.0;
            let py = caret_y + LH + 4.0 + (1.0 - a) * 8.0;
            let rect = Rect::new(px, py, pw, ph);
            scene.quad(
                Quad::fill(rect, Color::rgba(0.0, 0.0, 0.0, 0.45 * a))
                    .rounded(8.0)
                    .blur(14.0),
            );
            scene.quad(
                Quad::fill(rect, palette::PANEL.with_alpha(a))
                    .rounded(8.0)
                    .border(1.0, palette::BORDER.with_alpha(a)),
            );
            scene.quad(
                Quad::fill(
                    Rect::new(px + 4.0, py + 4.0, pw - 8.0, LH),
                    palette::SELECTION.with_alpha(a),
                )
                .rounded(4.0),
            );
            scene.push_clip(rect);
            for (row, name) in doc::COMPLETIONS.iter().enumerate() {
                let line = Self::shape(
                    &mut self.tree,
                    text,
                    style,
                    scale,
                    1_000_000 + row,
                    counter,
                    || {
                        let spans =
                            vec![(0..name.find('(').unwrap_or(name.len()), palette::FUNCTION)];
                        (name.to_string(), spans, palette::TEXT)
                    },
                );
                text.paint_line_with_opacity(
                    scene,
                    line,
                    (px + 12.0, py + 4.0 + row as f32 * LH),
                    a,
                );
            }
            scene.pop_clip();
        }

        // Keep the shaping caches bounded to roughly what's near the viewport.
        if self.lines.len() > 4 * count + 512 {
            self.lines
                .retain(|&k, _| k + 2 * count >= first && k <= last + 2 * count);
            self.numbers
                .retain(|&k, _| k + 2 * count >= first && k <= last + 2 * count);
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        self.update(dt, event_loop);
        if self.gfx.is_none() {
            return;
        }

        let build_start = Instant::now();
        self.build_scene();
        let build = build_start.elapsed();
        let gfx = self.gfx.as_mut().unwrap();
        // Acquiring the drawable blocks until a swapchain image is free (i.e.
        // on vsync), so it's excluded from CPU time.
        let texture = match gfx.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                gfx.surface.configure(&gfx.gpu.device, &gfx.config);
                return;
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                // Stop the frame loop until the window is visible again
                // (WindowEvent::Occluded(false)); otherwise this spins.
                self.occluded = true;
                self.timer.pause();
                return;
            }
            _ => return,
        };
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let stats = gfx.renderer.render(
            &gfx.gpu,
            &gfx.scene,
            &mut gfx.text,
            &view,
            (gfx.config.width, gfx.config.height),
            palette::BG,
        );
        let cpu = build + Duration::from_secs_f32(stats.encode_ms / 1000.0);
        if stats.needs_redraw {
            gfx.window.request_redraw();
        }
        gfx.window.pre_present_notify();
        gfx.gpu.queue.present(texture);
        self.timer.record(cpu);
    }

    fn report(&self) {
        let warmup = 30.min(self.timer.intervals.len());
        let iv = &self.timer.intervals[warmup..];
        let cpu = &self.timer.cpu[warmup..];
        let half = iv.len() / 2;
        let print = |name: &str, s: Summary| {
            println!(
                "{name:<22} n={:<5} mean {:>6.2}  p50 {:>6.2}  p95 {:>6.2}  p99 {:>6.2}  max {:>6.2} ms",
                s.count, s.mean, s.p50, s.p95, s.p99, s.max
            );
        };
        let gfx = self.gfx.as_ref().unwrap();
        println!("== render-spike bench ==");
        println!(
            "lines {} | window {}x{} px @ {:.1}x | display {:.0} Hz | adapter {}",
            self.doc.len(),
            gfx.config.width,
            gfx.config.height,
            gfx.window.scale_factor(),
            1000.0 / self.refresh_ms,
            gfx.gpu.adapter.get_info().name,
        );
        print("interval steady", Summary::of(&iv[..half]));
        print("interval jumps", Summary::of(&iv[half..]));
        print("cpu steady", Summary::of(&cpu[..half.min(cpu.len())]));
        print("cpu jumps", Summary::of(&cpu[half.min(cpu.len())..]));
        println!(
            "dropped (>1.5x refresh): steady {} / {}, jumps {} / {}",
            stats::dropped_frames(&iv[..half], self.refresh_ms),
            half,
            stats::dropped_frames(&iv[half..], self.refresh_ms),
            iv.len() - half,
        );
        println!(
            "atlas: {} glyphs, {:.1}% occupied",
            gfx.text.atlas_glyphs(),
            gfx.text.atlas_occupancy() * 100.0
        );
    }

    fn init_gfx(&mut self, event_loop: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("OxIDE render spike")
            .with_inner_size(winit::dpi::LogicalSize::new(1440.0, 900.0))
            .with_visible(self.args.snapshot.is_none());
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        window.focus_window();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window.clone())
            .expect("create surface");
        let gpu = pollster::block_on(GpuContext::new(instance, Some(&surface)));

        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .expect("surface unsupported by adapter");
        // Blend in sRGB space (like browsers and most native toolkits) rather
        // than linear: text keeps the weight users expect. See decisions.md.
        config.format = config.format.remove_srgb_suffix();
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 2;
        surface.configure(&gpu.device, &config);

        if let Some(mhz) = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
        {
            self.refresh_ms = 1_000_000.0 / mhz as f32;
        }

        let text = TextSystem::new();
        let renderer = Renderer::new(&gpu, config.format, &text);
        let scene = Scene::new(window.scale_factor() as f32);
        self.gfx = Some(Gfx {
            window,
            gpu,
            surface,
            config,
            renderer,
            text,
            scene,
        });
        if let Some(path) = self.args.snapshot.clone() {
            self.save_snapshot(&path);
            event_loop.exit();
            return;
        }
        if let Some(duration) = self.args.bench {
            self.bench = Some(Bench {
                start: Instant::now(),
                duration,
                next_toggle: 0.75,
                rng: 0x9e3779b97f4a7c15,
            });
        }
        self.gfx.as_ref().unwrap().window.request_redraw();
    }

    /// Render one frame offscreen and write it to `path` as PNG.
    fn save_snapshot(&mut self, path: &str) {
        if self.args.popup {
            self.popup = Spring::new(1.0, 400.0);
        }
        self.scroll = 0.0;
        self.build_scene();
        let gfx = self.gfx.as_mut().unwrap();
        let size = (gfx.config.width, gfx.config.height);
        let rgba = gfx
            .renderer
            .snapshot(&gfx.gpu, &gfx.scene, &mut gfx.text, size, palette::BG);
        let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create png"));
        let mut enc = png::Encoder::new(file, size.0, size.1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .and_then(|mut w| w.write_image_data(&rgba))
            .expect("write png");
        eprintln!("wrote {path} ({}x{})", size.0, size.1);
    }

    fn request_redraw(&self) {
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }

    fn on_key(&mut self, event: KeyEvent, event_loop: &ActiveEventLoop) {
        if event.state != ElementState::Pressed {
            return;
        }
        match event.logical_key {
            Key::Named(NamedKey::Escape) => event_loop.exit(),
            Key::Named(NamedKey::PageDown) => self.momentum.velocity += 4000.0,
            Key::Named(NamedKey::PageUp) => self.momentum.velocity -= 4000.0,
            Key::Named(NamedKey::ArrowDown) => {
                self.current_line = (self.current_line + 1).min(self.doc.len() - 1)
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.current_line = self.current_line.saturating_sub(1)
            }
            Key::Character(ref c) if c == "1" && self.modifiers.super_key() => {
                self.panel.target = if self.panel.target > 0.0 {
                    0.0
                } else {
                    PANEL_WIDTH
                };
            }
            Key::Character(ref c) if c.eq_ignore_ascii_case("p") => {
                self.popup.target = 1.0 - self.popup.target;
            }
            _ => {}
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_none() {
            self.init_gfx(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gfx) = &mut self.gfx {
                    gfx.config.width = size.width.max(1);
                    gfx.config.height = size.height.max(1);
                    gfx.surface.configure(&gfx.gpu.device, &gfx.config);
                    gfx.window.request_redraw();
                }
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if !occluded {
                    self.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => self.clear_caches(),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                self.on_key(event, event_loop);
                self.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scale = self
                    .gfx
                    .as_ref()
                    .map_or(1.0, |g| g.window.scale_factor() as f32);
                match delta {
                    // Trackpads deliver their own momentum as pixel deltas.
                    MouseScrollDelta::PixelDelta(p) => self.scroll -= p.y as f32 / scale,
                    MouseScrollDelta::LineDelta(_, y) => self.momentum.velocity -= y * LH * 20.0,
                }
                self.scroll = self.scroll.clamp(0.0, self.max_scroll());
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                self.frame(event_loop);
                if !self.animating() {
                    self.timer.pause();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        // Redraw on demand: keep the frame loop running only while something
        // moves, so the IDE idles at ~0% CPU.
        if self.animating() {
            self.request_redraw();
        }
    }
}

fn main() {
    let args = parse_args();
    let event_loop = EventLoop::new().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(args);
    event_loop.run_app(&mut app).expect("run app");
}
