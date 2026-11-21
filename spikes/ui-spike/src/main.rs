//! Phase 0 UI spike: a real-filesystem project tree (default: the cargo
//! registry, ~100k entries) with speed search, IME and accessibility.
//!
//! ```text
//! ui-spike [PATH] [--bench | --bench-headless] [--snapshot out.png] [--expand-all] [--search QUERY]
//! ```
//!
//! Keys: arrows / PgUp / PgDn / Home / End navigate, Left/Right collapse and
//! expand, Enter toggles, typing starts speed search (Up/Down = prev/next
//! match, Esc closes), Cmd+E expands everything, Cmd+Shift+E collapses.

use std::path::PathBuf;
use std::time::Instant;

use accesskit::{NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use oxide_render::{Quad, Rect, TextStyle};
use oxide_ui::stats::{Summary, dropped_frames};
use oxide_ui::text_input::TextInput;
use oxide_ui::tree::{A11Y_TREE, FileTree, TreeView};
use oxide_ui::{Cx, HostOptions, PaintCx, View, theme};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::keyboard::{Key, ModifiersState};

const TREE_WIDTH: f32 = 340.0;
const STATUS: f32 = 24.0;
const A11Y_WINDOW: NodeId = NodeId(0);

/// Scripted benchmark phases.
enum Bench {
    Scroll { start: Instant, frames_from: usize },
    Done,
}

struct ProjectView {
    tree: TreeView,
    scan_ms: f32,
    modifiers: ModifiersState,
    style: TextStyle,
    bench: Option<Bench>,
    bench_pending: bool,
    started: bool,
    report: Vec<String>,
    ime_rect: Rect,
}

impl ProjectView {
    fn start_bench(&mut self, cx: &mut Cx) {
        let t = Instant::now();
        self.tree.expand_all();
        let expand = t.elapsed();
        self.report.push(format!(
            "expand all: {} rows in {:.1} ms",
            self.tree.row_count(),
            expand.as_secs_f32() * 1000.0
        ));
        self.bench = Some(Bench::Scroll {
            start: Instant::now(),
            frames_from: cx.timer.intervals.len(),
        });
    }

    /// Typing and match navigation over the fully expanded tree, timed
    /// per keystroke.
    fn bench_search(&mut self) {
        let mut per_key = Vec::new();
        self.tree.search = Some(TextInput::default());
        for c in "mod.rs".chars() {
            let t = Instant::now();
            let search = self.tree.search.as_mut().unwrap();
            search.insert(&c.to_string());
            self.tree.search_edited();
            per_key.push(t.elapsed().as_secs_f32() * 1000.0);
        }
        let s = Summary::of(&per_key);
        self.report.push(format!(
            "speed search keystroke over {} rows: mean {:.2} max {:.2} ms",
            self.tree.row_count(),
            s.mean,
            s.max
        ));
        // Worst case: nothing matches, so each keystroke scans every row.
        let mut miss = Vec::new();
        self.tree.search = Some(TextInput::default());
        for c in "zqxj!".chars() {
            let t = Instant::now();
            self.tree.search.as_mut().unwrap().insert(&c.to_string());
            self.tree.search_edited();
            miss.push(t.elapsed().as_secs_f32() * 1000.0);
        }
        let s = Summary::of(&miss);
        self.report.push(format!(
            "speed search keystroke, no match (full scan): mean {:.2} max {:.2} ms",
            s.mean, s.max
        ));
        self.tree.search = Some(TextInput::default());
        self.tree.search.as_mut().unwrap().insert("mod.rs");
        self.tree.search_edited();
        let mut per_next = Vec::new();
        for _ in 0..50 {
            let t = Instant::now();
            self.tree.next_match(true);
            per_next.push(t.elapsed().as_secs_f32() * 1000.0);
        }
        let s = Summary::of(&per_next);
        self.report.push(format!(
            "next match (50x): mean {:.3} max {:.3} ms",
            s.mean, s.max
        ));
        self.tree.search = None;
        let t = Instant::now();
        self.tree.collapse_all();
        self.report.push(format!(
            "collapse all: {:.2} ms",
            t.elapsed().as_secs_f32() * 1000.0
        ));
    }
}

impl View for ProjectView {
    fn update(&mut self, cx: &mut Cx, dt: f32) -> bool {
        if !self.started {
            self.started = true;
            // The tree has keyboard focus, so CJK input methods can feed
            // speed search.
            cx.window.set_ime_allowed(true);
            if self.bench_pending {
                self.start_bench(cx);
            }
        }
        // Keep the IME candidate window next to the search caret.
        if let Some(search) = &self.tree.search
            && search.caret_rect != self.ime_rect
        {
            self.ime_rect = search.caret_rect;
            let r = self.ime_rect;
            cx.window.set_ime_cursor_area(
                LogicalPosition::new(r.x as f64, r.y as f64),
                LogicalSize::new(r.w as f64, r.h as f64),
            );
        }

        let mut animating = self.tree.update(dt);
        match &mut self.bench {
            Some(Bench::Scroll { start, frames_from }) => {
                animating = true;
                // ~270 rows/s: fast, but every frame shapes new labels.
                self.tree.scroll_by(6000.0 * dt);
                if start.elapsed().as_secs_f32() > 6.0 {
                    let from = (*frames_from + 10).min(cx.timer.intervals.len());
                    if cx.timer.intervals.len() - from < 10 {
                        self.report.push(
                            "scroll 6 s: no frames presented — window occluded (screen locked?); use --bench-headless".into(),
                        );
                    }
                    let iv = &cx.timer.intervals[from..];
                    let cpu = &cx.timer.cpu[from.min(cx.timer.cpu.len())..];
                    let (i, c) = (Summary::of(iv), Summary::of(cpu));
                    self.report.push(format!(
                        "scroll 6 s: interval p50 {:.2} p99 {:.2} max {:.2} ms | cpu p50 {:.2} p99 {:.2} max {:.2} ms | dropped {} / {}",
                        i.p50, i.p99, i.max, c.p50, c.p99, c.max,
                        dropped_frames(iv, cx.refresh_ms), iv.len()
                    ));
                    self.bench_search();
                    self.bench = Some(Bench::Done);
                }
            }
            Some(Bench::Done) => {
                println!("== ui-spike bench ==");
                println!(
                    "tree: {} nodes scanned in {:.0} ms | display {:.0} Hz",
                    self.tree.tree.nodes.len(),
                    self.scan_ms,
                    1000.0 / cx.refresh_ms
                );
                for line in &self.report {
                    println!("{line}");
                }
                cx.exit();
            }
            None => {}
        }
        animating
    }

    fn paint(&mut self, cx: &mut PaintCx, ui: &Cx) {
        let (w, h) = cx.size;
        let body = h - STATUS;
        self.tree.paint(cx, Rect::new(0.0, 0.0, TREE_WIDTH, body));
        cx.scene.quad(Quad::fill(
            Rect::new(TREE_WIDTH, 0.0, 1.0, body),
            theme::BORDER,
        ));

        // Details pane.
        let s = cx.scale;
        let node = self.tree.selected_node();
        let path = self.tree.tree.path(node);
        let lines = [
            format!("{}/{}", self.tree.tree.root.display(), path),
            format!(
                "{} nodes, {} visible rows, row {} selected",
                self.tree.tree.nodes.len(),
                self.tree.row_count(),
                self.tree.selected + 1
            ),
            "Type to speed-search · ↑↓ next/prev match · Esc closes · ⌘E expand all · ⌘⇧E collapse all".into(),
        ];
        for (i, l) in lines.iter().enumerate() {
            let color = if i == 0 {
                theme::TEXT
            } else {
                theme::TEXT_MUTED
            };
            let line = cx.text.shape_line(l, &[], color, &self.style, s);
            cx.text
                .paint_line(cx.scene, &line, (TREE_WIDTH + 20.0, 16.0 + i as f32 * 24.0));
        }

        // Status bar.
        cx.scene
            .quad(Quad::fill(Rect::new(0.0, body, w, STATUS), theme::PANEL));
        cx.scene
            .quad(Quad::fill(Rect::new(0.0, body, w, 1.0), theme::BORDER));
        let (iv, cpu) = ui.timer.recent(120);
        let label = format!(
            "{:.0} Hz | interval p50 {:.2} p99 {:.2} ms | cpu p50 {:.2} p99 {:.2} ms | {} quads {} glyphs",
            1000.0 / ui.refresh_ms,
            iv.p50,
            iv.p99,
            cpu.p50,
            cpu.p99,
            cx.scene.quad_count(),
            cx.scene.sprite_count()
        );
        let line = cx
            .text
            .shape_line(&label, &[], theme::LINE_NUMBER, &self.style, s);
        cx.text.paint_line(
            cx.scene,
            &line,
            (10.0, body + (STATUS - line.height / s) / 2.0),
        );
    }

    fn event(&mut self, cx: &mut Cx, event: &WindowEvent) {
        if let WindowEvent::ModifiersChanged(m) = event {
            self.modifiers = m.state();
            return;
        }
        if let WindowEvent::KeyboardInput { event: key, .. } = event
            && key.state == ElementState::Pressed
            && self.modifiers.super_key()
        {
            if let Key::Character(c) = &key.logical_key
                && c.eq_ignore_ascii_case("e")
            {
                if self.modifiers.shift_key() {
                    self.tree.collapse_all();
                } else {
                    self.tree.expand_all();
                    self.tree.select(self.tree.selected);
                }
                cx.accessibility_changed();
            }
            return; // Cmd shortcuts never reach speed search.
        }
        if self.tree.event(cx, event) {
            cx.request_redraw();
        }
    }

    fn accessibility(&mut self, cx: &Cx) -> TreeUpdate {
        let (mut nodes, focus) = self.tree.accessibility(cx.scale);
        let mut window = accesskit::Node::new(Role::Window);
        window.set_label("OxIDE UI spike");
        window.set_children(vec![A11Y_TREE]);
        nodes.push((A11Y_WINDOW, window));
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(A11Y_WINDOW)),
            tree_id: TreeId::ROOT,
            focus,
        }
    }

    fn accessibility_action(&mut self, cx: &mut Cx, request: accesskit::ActionRequest) {
        if self.tree.accessibility_action(&request) {
            cx.accessibility_changed();
        }
    }
}

/// Benchmark without a window: build and render frames into an offscreen
/// texture as fast as possible, waiting for the GPU each frame. Measures
/// tree paint + encode (CPU) and the full CPU+GPU frame cost, independent of
/// vsync and window visibility.
fn headless_bench(view: &mut ProjectView) {
    use oxide_render::{GpuContext, Renderer, Scene, TextSystem};
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let (w, h, scale) = (2560u32, 1800u32, 2.0f32);
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, format, &text);
    let mut scene = Scene::new(scale);
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench-target"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let bounds = Rect::new(0.0, 0.0, TREE_WIDTH, h as f32 / scale - STATUS);

    let t = Instant::now();
    view.tree.expand_all();
    view.report.push(format!(
        "expand all: {} rows in {:.1} ms",
        view.tree.row_count(),
        t.elapsed().as_secs_f32() * 1000.0
    ));

    let mut cpu = Vec::new();
    let mut total = Vec::new();
    // 50 px per frame = 6000 px/s at 120 Hz: every frame shapes new labels.
    for _ in 0..720 {
        let t = Instant::now();
        view.tree.scroll_by(50.0);
        scene.clear(scale);
        let mut pcx = PaintCx {
            scene: &mut scene,
            text: &mut text,
            size: (w as f32 / scale, h as f32 / scale),
            scale,
            redraw_at: None,
            full: true,
            damage: None,
            blits: Vec::new(),
        };
        view.tree.paint(&mut pcx, bounds);
        let stats = renderer.render(&gpu, &scene, &mut text, &target_view, (w, h), theme::BG);
        let _ = stats;
        cpu.push(t.elapsed().as_secs_f32() * 1000.0);
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        total.push(t.elapsed().as_secs_f32() * 1000.0);
    }
    let (c, g) = (Summary::of(&cpu[20..]), Summary::of(&total[20..]));
    view.report.push(format!(
        "scroll 700 frames (headless): cpu paint+encode p50 {:.2} p99 {:.2} max {:.2} ms | cpu+gpu p50 {:.2} p99 {:.2} max {:.2} ms",
        c.p50, c.p99, c.max, g.p50, g.p99, g.max
    ));
    view.bench_search();
    println!("== ui-spike headless bench ==");
    println!(
        "tree: {} nodes scanned in {:.0} ms | adapter {}",
        view.tree.tree.nodes.len(),
        view.scan_ms,
        gpu.adapter.get_info().name
    );
    for line in &view.report {
        println!("{line}");
    }
}

fn default_root() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let src = home.join(".cargo/registry/src");
    std::fs::read_dir(&src)
        .ok()
        .and_then(|mut d| d.find_map(|e| e.ok().map(|e| e.path())))
        .unwrap_or(src)
}

fn main() {
    let mut root = None;
    let mut bench = false;
    let mut snapshot = None;
    let mut expand_all = false;
    let mut search = None;
    let mut headless = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bench" => bench = true,
            "--bench-headless" => headless = true,
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            "--expand-all" => expand_all = true,
            "--search" => search = args.next(),
            _ => root = Some(PathBuf::from(a)),
        }
    }
    let root = root.unwrap_or_else(default_root);

    let t = Instant::now();
    let file_tree = FileTree::scan(&root).expect("scan project");
    let scan_ms = t.elapsed().as_secs_f32() * 1000.0;
    eprintln!(
        "scanned {} nodes from {} in {scan_ms:.0} ms",
        file_tree.nodes.len(),
        root.display()
    );

    let mut tree = TreeView::new(file_tree);
    tree.bounds = Rect::new(0.0, 0.0, TREE_WIDTH, 876.0);
    if expand_all {
        tree.expand_all();
    }
    if let Some(q) = search {
        let mut input = TextInput::default();
        input.insert(&q);
        tree.search = Some(input);
        tree.search_edited();
    }
    let mut view = ProjectView {
        tree,
        scan_ms,
        modifiers: ModifiersState::empty(),
        style: TextStyle {
            family: theme::UI_FONT.into(),
            size: theme::UI_FONT_SIZE,
            line_height: 1.3,
        },
        bench: None,
        bench_pending: bench,
        started: false,
        report: Vec::new(),
        ime_rect: Rect::default(),
    };

    if headless {
        headless_bench(&mut view);
        return;
    }
    oxide_ui::run(
        view,
        HostOptions {
            title: "OxIDE UI spike".into(),
            size: (1280.0, 900.0),
            background: theme::BG,
            snapshot,
        },
    );
}
