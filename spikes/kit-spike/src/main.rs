//! Phase 0 `kit` demo: an AppKit-style retained widget window with
//! dirty-rect redraw (ADR 0001, docs/ui-kit.md).
//!
//! ```text
//! kit-spike [--bench] [--snapshot out.png]
//! ```
//! - Left: a 100k-row virtualized list of the cargo registry's files.
//! - Right: details, a filter field and buttons (Tab cycles focus).
//! - Cmd+Alt+Shift+F flashes every repainted region: watch the caret blink
//!   repaint only the text field, and a selection change repaint two rows.
//! - `--bench` focuses the text field and idles for 10 s, then prints how
//!   many frames were drawn and how much of the window they covered.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Button, Label, ListView, Panel, TextField, split_view};
use oxide_ui::kit::{KitWindow, WidgetId, WidgetTree, WindowDelegate};
use oxide_ui::{Cx, HostOptions, theme};

fn files() -> Vec<String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let src = home.join(".cargo/registry/src");
    let root = std::fs::read_dir(&src)
        .ok()
        .and_then(|mut d| d.find_map(|e| e.ok().map(|e| e.path())))
        .unwrap_or(src);
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(&root) {
                out.push(rel.display().to_string());
            }
        }
    }
    out.sort();
    out
}

fn pad(v: f32) -> oxide_ui::kit::taffy::Rect<LengthPercentage> {
    oxide_ui::kit::taffy::Rect {
        left: LengthPercentage::length(v),
        right: LengthPercentage::length(v),
        top: LengthPercentage::length(v),
        bottom: LengthPercentage::length(v),
    }
}

fn gap(v: f32) -> oxide_ui::kit::taffy::Size<LengthPercentage> {
    oxide_ui::kit::taffy::Size {
        width: LengthPercentage::length(v),
        height: LengthPercentage::length(v),
    }
}

struct Delegate {
    bench: Option<Instant>,
    /// `--resize-test`: resize our own window continuously for 3 s.
    resize_test: Option<Instant>,
    field: WidgetId,
    focused_once: bool,
    frames: usize,
    area: f32,
}

impl WindowDelegate for Delegate {
    fn will_draw(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        if !self.focused_once {
            self.focused_once = true;
            tree.set_focus(Some(self.field));
        }
        if let Some(start) = self.resize_test {
            let t = start.elapsed().as_secs_f32();
            if t > 3.0 {
                println!(
                    "resize test: {} frames drawn during 3 s of continuous resizing",
                    self.frames
                );
                std::process::exit(0);
            }
            let w = 1200.0 + 300.0 * (t * 4.0).sin() as f64;
            let h = 760.0 + 150.0 * (t * 3.0).cos() as f64;
            let _ = cx
                .window
                .request_inner_size(winit::dpi::LogicalSize::new(w, h));
            // Keep frames coming while the test runs.
            let root = tree.root().unwrap();
            let f = tree.frame(root);
            tree.invalidate_at(
                oxide_render::Rect::new(0.0, 0.0, f.w.min(1.0), 1.0),
                Instant::now() + std::time::Duration::from_millis(8),
            );
        }
        let Some(start) = self.bench else { return };
        let _ = cx;
        if start.elapsed().as_secs_f32() > 10.0 {
            println!("== kit-spike idle bench (text field focused, caret blinking) ==");
            println!(
                "10 s: {} repaints, average repainted area {:.2}% of the window",
                self.frames,
                self.area / self.frames.max(1) as f32 * 100.0
            );
            std::process::exit(0);
        }
    }
}

struct Ids {
    field: WidgetId,
    list: WidgetId,
}

fn build_ui(all: Rc<Vec<String>>) -> (WidgetTree, Ids) {
    let visible: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new((0..all.len()).collect()));

    let mut tree = WidgetTree::new();
    let root = tree.add(
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            ..Default::default()
        })
        .background(theme::BG),
    );
    tree.set_root(root);

    // Content area (split view fills it).
    let content = tree.add_child(
        root,
        Panel::new(Style {
            flex_grow: 1.0,
            flex_direction: FlexDirection::Row,
            min_size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }),
    );

    let (all2, vis2) = (all.clone(), visible.clone());
    let list = tree.add(
        ListView::new(all.len(), move |row| {
            vis2.borrow()
                .get(row)
                .map(|&i| all2[i].clone())
                .unwrap_or_default()
        })
        .labeled("Files"),
    );

    let detail = tree.add(
        Panel::new(Style {
            flex_grow: 1.0,
            flex_direction: FlexDirection::Column,
            padding: pad(20.0),
            gap: gap(12.0),
            ..Default::default()
        })
        .background(theme::BG)
        .labeled("Details"),
    );
    tree.add_child(
        detail,
        Label::new("Selected file")
            .color(theme::TEXT_MUTED)
            .size(12.0),
    );
    let path_label = tree.add_child(detail, Label::new("Nothing selected").size(15.0));
    let count_label = tree.add_child(
        detail,
        Label::new(format!("{} files", all.len()))
            .color(theme::TEXT_MUTED)
            .size(12.0),
    );

    let row = tree.add_child(
        detail,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: gap(8.0),
            ..Default::default()
        }),
    );
    let field = tree.add_child(row, TextField::new("Filter files…").width(280.0));
    let apply = {
        let (all, visible) = (all.clone(), visible.clone());
        move |cx: &mut oxide_ui::kit::EventCx| {
            let query = cx
                .widget_mut::<TextField>(field)
                .map(|f| f.text().to_lowercase())
                .unwrap_or_default();
            let t = Instant::now();
            *visible.borrow_mut() = (0..all.len())
                .filter(|&i| all[i].to_lowercase().contains(&query))
                .collect();
            let n = visible.borrow().len();
            if let Some(l) = cx.widget_mut::<ListView>(list) {
                l.set_rows(n);
            }
            if let Some(l) = cx.widget_mut::<Label>(count_label) {
                l.set_text(format!(
                    "{n} of {} files match \"{query}\" ({:.1} ms)",
                    all.len(),
                    t.elapsed().as_secs_f32() * 1000.0
                ));
            }
        }
    };
    tree.add_child(row, Button::new("Filter").default_button().on_click(apply));
    let clear = {
        let (all, visible) = (all.clone(), visible.clone());
        move |cx: &mut oxide_ui::kit::EventCx| {
            if let Some(f) = cx.widget_mut::<TextField>(field) {
                f.input.clear();
            }
            *visible.borrow_mut() = (0..all.len()).collect();
            if let Some(l) = cx.widget_mut::<ListView>(list) {
                l.set_rows(all.len());
            }
            if let Some(l) = cx.widget_mut::<Label>(count_label) {
                l.set_text(format!("{} files", all.len()));
            }
        }
    };
    tree.add_child(row, Button::new("Clear").on_click(clear));
    tree.add_child(
        detail,
        Label::new(
            "Tab cycles focus · ⌘⌥⇧F flashes repainted regions · arrows/PgUp/PgDn in the list",
        )
        .color(theme::TEXT_MUTED)
        .size(12.0),
    );

    // Selecting a row updates the path label (target/action).
    {
        let (all, visible) = (all.clone(), visible.clone());
        tree.get_mut::<ListView>(list)
            .unwrap()
            .set_on_select(move |cx, row| {
                let text = visible
                    .borrow()
                    .get(row)
                    .map(|&i| all[i].clone())
                    .unwrap_or_default();
                if let Some(l) = cx.widget_mut::<Label>(path_label) {
                    l.set_text(text);
                }
            });
    }

    split_view(&mut tree, content, list, detail, 380.0, 160.0);

    // Status bar.
    let status = tree.add_child(
        root,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(26.0),
            },
            padding: pad(10.0),
            ..Default::default()
        })
        .background(theme::PANEL)
        .labeled("Status bar"),
    );
    tree.add_child(
        status,
        Label::new("OxIDE kit · AppKit-style retained widgets · dirty-rect redraw")
            .color(theme::TEXT_MUTED)
            .size(12.0),
    );

    (tree, Ids { field, list })
}

fn main() {
    let mut bench = false;
    let mut resize_test = false;
    let mut verify = false;
    let mut snapshot = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bench" => bench = true,
            "--verify-partial" => verify = true,
            "--resize-test" => resize_test = true,
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            _ => {}
        }
    }

    let all = Rc::new(files());
    eprintln!("{} files", all.len());
    let (mut tree, ids) = build_ui(all);
    if verify {
        let ok = verify_partial(&mut tree, &ids);
        std::process::exit(if ok { 0 } else { 1 });
    }
    let delegate = Delegate {
        bench: bench.then(Instant::now),
        resize_test: resize_test.then(Instant::now),
        field: ids.field,
        focused_once: false,
        frames: 0,
        area: 0.0,
    };
    let window = BenchWindow {
        inner: KitWindow::new("OxIDE kit demo", tree, delegate),
    };
    oxide_ui::run(
        window,
        HostOptions {
            title: "OxIDE kit demo".into(),
            size: (1200.0, 760.0),
            background: theme::BG,
            snapshot,
        },
    );
}

/// Wraps the window to count repainted area for `--bench`.
struct BenchWindow {
    inner: KitWindow<Delegate>,
}

impl oxide_ui::View for BenchWindow {
    fn retained_backbuffer(&self) -> bool {
        true
    }
    fn update(&mut self, cx: &mut Cx, dt: f32) -> bool {
        self.inner.update(cx, dt)
    }
    fn paint(&mut self, cx: &mut oxide_ui::PaintCx, ui: &Cx) {
        self.inner.paint(cx, ui);
        let window = cx.size.0 * cx.size.1;
        let area = match &cx.damage {
            None => 1.0,
            Some(rects) => rects.iter().map(|r| r.w * r.h).sum::<f32>() / window,
        };
        if area > 0.0 {
            self.inner.delegate.frames += 1;
            self.inner.delegate.area += area;
        }
    }
    fn event(&mut self, cx: &mut Cx, event: &winit::event::WindowEvent) {
        self.inner.event(cx, event)
    }
    fn accessibility(&mut self, cx: &Cx) -> accesskit::TreeUpdate {
        self.inner.accessibility(cx)
    }
    fn accessibility_action(&mut self, cx: &mut Cx, request: accesskit::ActionRequest) {
        self.inner.accessibility_action(cx, request)
    }
    fn wake(&mut self, cx: &mut Cx) {
        self.inner.wake(cx)
    }
}

/// Headless correctness check for dirty-rect rendering: render a full frame,
/// interact (select a row, type into the field), re-render only the damaged
/// region on top of the old frame, and compare with a from-scratch full
/// render. They must match pixel for pixel.
fn verify_partial(tree: &mut WidgetTree, ids: &Ids) -> bool {
    use oxide_render::{GpuContext, Renderer, Scene, TextSystem};
    use oxide_ui::kit::Event;
    use oxide_ui::kit::widgets::ROW_HEIGHT;
    use winit::event::{Ime, MouseButton};

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
    let mut scene = Scene::new(2.0);
    let (logical, scale) = ((1200.0, 760.0), 2.0);
    let px = (2400, 1520);

    let paint = |tree: &mut WidgetTree, scene: &mut Scene, text: &mut TextSystem| {
        tree.layout(logical, scale, text);
        scene.clear(scale);
        tree.paint(scene, text)
    };

    // 1. Full frame.
    let (incremental, inc_view) = renderer.create_target(&gpu, px);
    let (scratch, _) = renderer.create_target(&gpu, px);
    assert_eq!(paint(tree, &mut scene, &mut text), None);
    renderer.render_region(
        &gpu,
        &scene,
        &mut text,
        &inc_view,
        px,
        Some(theme::BG),
        None,
    );

    // 2. Interact through the real event paths.
    let lf = tree.frame(ids.list);
    let row_pos = (lf.x + 40.0, lf.y + 3.5 * ROW_HEIGHT);
    tree.mouse_down(row_pos, MouseButton::Left, 1);
    tree.mouse_up(row_pos, MouseButton::Left);
    tree.mouse_moved((lf.x + 40.0, lf.y + 6.5 * ROW_HEIGHT));
    tree.set_focus(Some(ids.field));
    tree.key_event(&Event::Ime(Ime::Commit("mod.rs".into())));

    // Scroll the list by a non-integral amount (snapped to device pixels).
    tree.scroll((lf.x + 40.0, lf.y + 100.0), 0.0, 5.3 * ROW_HEIGHT, true);

    // 3. Partial re-render of just the damage, over the old frame.
    let damage = paint(tree, &mut scene, &mut text).expect("partial damage");
    let blits = tree.take_blits();
    for b in &blits {
        let r = b.rect;
        let (x0, y0) = ((r.x * scale).round() as u32, (r.y * scale).round() as u32);
        let (x1, y1) = (
            ((r.x + r.w) * scale).round() as u32,
            ((r.y + r.h) * scale).round() as u32,
        );
        renderer.blit(
            &gpu,
            &incremental,
            &scratch,
            [x0, y0, x1 - x0, y1 - y0],
            (b.dx * scale).round() as i32,
            (b.dy * scale).round() as i32,
        );
    }
    let s = scale;
    let scissors: Vec<[u32; 4]> = damage
        .iter()
        .map(|r| {
            let (x0, y0) = ((r.x * s).floor() as u32, (r.y * s).floor() as u32);
            let (x1, y1) = (
                ((r.x + r.w) * s).ceil() as u32,
                ((r.y + r.h) * s).ceil() as u32,
            );
            [x0, y0, x1 - x0, y1 - y0]
        })
        .collect();
    renderer.render_region(
        &gpu,
        &scene,
        &mut text,
        &inc_view,
        px,
        None,
        Some(&scissors),
    );

    // 4. Reference: everything from scratch.
    tree.invalidate_all();
    let (reference, ref_view) = renderer.create_target(&gpu, px);
    assert_eq!(paint(tree, &mut scene, &mut text), None);
    renderer.render_region(
        &gpu,
        &scene,
        &mut text,
        &ref_view,
        px,
        Some(theme::BG),
        None,
    );

    let a = renderer.read_texture(&gpu, &incremental);
    let b = renderer.read_texture(&gpu, &reference);
    let differing = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 1))
        .count();
    let area: f32 = damage.iter().map(|r| r.w * r.h).sum::<f32>() / (logical.0 * logical.1) * 100.0;
    println!("== kit-spike partial-redraw verification ==");
    println!(
        "damage after select + hover + typing + scroll: {} rects + {} blit(s), {area:.1}% of the window",
        damage.len(),
        blits.len()
    );
    for r in &damage {
        println!("    {:.0}x{:.0} at ({:.0},{:.0})", r.w, r.h, r.x, r.y);
    }
    println!(
        "incremental vs full render: {differing} differing pixels of {}",
        px.0 * px.1
    );
    differing == 0
}
