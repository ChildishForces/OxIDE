//! Phase 0 UI spike: a real-filesystem project tree (default: the cargo
//! registry, ~100k entries) with speed search, IME and accessibility, as a
//! `kit` widget in a `KitWindow` (ADR 0001, D-051).
//!
//! ```text
//! ui-spike [PATH] [--bench-headless | --verify-partial] [--snapshot out.png]
//!          [--expand-all] [--search QUERY]
//! ```
//!
//! Keys: arrows / PgUp / PgDn / Home / End navigate, Left/Right collapse and
//! expand, Enter toggles, typing starts speed search (Up/Down = prev/next
//! match, Esc closes), Cmd+= expands everything, Cmd+- collapses (IntelliJ's
//! keys), Cmd+Alt+Shift+F flashes repainted regions. Keys are actions (ADR 0002).

use std::path::PathBuf;
use std::time::Instant;

use oxide_render::Rect;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, split_view};
use oxide_ui::kit::{KitWindow, WidgetId, WidgetTree, WindowDelegate};
use oxide_ui::stats::Summary;
use oxide_ui::text_input::TextInput;
use oxide_ui::tree::{FileTree, TreeView};
use oxide_ui::{Cx, HostOptions, theme};

fn pad(h: f32, v: f32) -> oxide_ui::kit::taffy::Rect<LengthPercentage> {
    oxide_ui::kit::taffy::Rect {
        left: LengthPercentage::length(h),
        right: LengthPercentage::length(h),
        top: LengthPercentage::length(v),
        bottom: LengthPercentage::length(v),
    }
}

struct Ui {
    tree: WidgetTree,
    project: WidgetId,
    path_label: WidgetId,
    info_label: WidgetId,
}

fn build_ui(view: TreeView) -> Ui {
    let mut tree = WidgetTree::new();
    let root = tree.add(
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            ..Default::default()
        })
        .background(theme::BG),
    );
    tree.set_root(root);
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
    let project = tree.add(view);
    let detail = tree.add(
        Panel::new(Style {
            flex_grow: 1.0,
            flex_direction: FlexDirection::Column,
            padding: pad(20.0, 16.0),
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(8.0),
                height: LengthPercentage::length(8.0),
            },
            ..Default::default()
        })
        .background(theme::BG)
        .labeled("Details"),
    );
    let path_label = tree.add_child(detail, Label::new("").size(14.0));
    let info_label = tree.add_child(detail, Label::new("").color(theme::TEXT_MUTED).size(12.0));
    tree.add_child(
        detail,
        Label::new("Type to speed-search · ↑↓ next/prev match · Esc closes · ⌘= expand all · ⌘- collapse all · ⌘⌥⇧F flash repaints")
            .color(theme::TEXT_MUTED)
            .size(12.0),
    );
    split_view(&mut tree, content, project, detail, 340.0, 160.0);
    let status = tree.add_child(
        root,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(24.0),
            },
            padding: pad(10.0, 0.0),
            ..Default::default()
        })
        .background(theme::PANEL)
        .labeled("Status bar"),
    );
    tree.add_child(
        status,
        Label::new("OxIDE project tree · kit widget · dirty-rect redraw with blit scrolling")
            .color(theme::TEXT_MUTED)
            .size(12.0),
    );
    Ui {
        tree,
        project,
        path_label,
        info_label,
    }
}

/// Set a label's text, marking it dirty only if the text changed.
fn set_label(tree: &mut WidgetTree, id: WidgetId, text: String) {
    if tree
        .get_mut_quiet::<Label>(id)
        .is_some_and(|l| l.text() != text)
        && let Some(l) = tree.get_mut::<Label>(id)
    {
        l.set_text(text);
    }
}

struct Delegate {
    project: WidgetId,
    path_label: WidgetId,
    info_label: WidgetId,
    focused_once: bool,
}

impl WindowDelegate for Delegate {
    fn will_draw(&mut self, tree: &mut WidgetTree, _cx: &Cx) {
        if !self.focused_once {
            self.focused_once = true;
            tree.set_focus(Some(self.project));
        }
        let view = tree.get_mut_quiet::<TreeView>(self.project).unwrap();
        let node = view.selected_node();
        let path = format!("{}/{}", view.tree.root.display(), view.tree.path(node));
        let info = format!(
            "{} nodes, {} visible rows, row {} selected",
            view.tree.nodes.len(),
            view.row_count(),
            view.selected + 1
        );
        set_label(tree, self.path_label, path);
        set_label(tree, self.info_label, info);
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
    let mut snapshot = None;
    let mut expand_all = false;
    let mut search = None;
    let mut headless = false;
    let mut verify = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bench-headless" => headless = true,
            "--verify-partial" => {
                verify = true;
                // Focus borders change at once (D-276).
                oxide_ui::kit::focus::set_instant(true);
            }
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

    // Rows drag onto folders (D-248); dropping does nothing here.
    let mut view = TreeView::new(file_tree)
        .on_drop(|_, _, _| {})
        .multi_select();
    view.bounds = Rect::new(0.0, 0.0, 340.0, 876.0);
    if expand_all {
        view.expand_all();
    }
    if let Some(q) = search {
        let mut input = TextInput::default();
        input.insert(&q);
        view.search = Some(input);
        view.search_edited();
    }
    if headless {
        bench::run(view, scan_ms);
        return;
    }
    let ui = build_ui(view);
    if verify {
        let ok = verify::run(ui.tree, ui.project);
        std::process::exit(if ok { 0 } else { 1 });
    }
    let delegate = Delegate {
        project: ui.project,
        path_label: ui.path_label,
        info_label: ui.info_label,
        focused_once: false,
    };
    oxide_ui::run(
        KitWindow::new("OxIDE project tree", ui.tree, delegate),
        HostOptions {
            title: "OxIDE project tree".into(),
            size: (1280.0, 900.0),
            frame: None,
            background: theme::BG.into(),
            snapshot,
            transparent_titlebar: false,
        },
    );
}

/// Offscreen rendering shared by the bench and the verifier.
struct Offscreen {
    gpu: oxide_render::GpuContext,
    renderer: oxide_render::Renderer,
    text: oxide_render::TextSystem,
    scene: oxide_render::Scene,
}

impl Offscreen {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let gpu = pollster::block_on(oxide_render::GpuContext::new(instance, None));
        let text = oxide_render::TextSystem::new();
        let renderer = oxide_render::Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
        Self {
            gpu,
            renderer,
            text,
            scene: oxide_render::Scene::new(2.0),
        }
    }

    /// Paint the tree's damage into `target`, applying blits first, exactly
    /// as the host does. Returns the damage (None = full) and blit count.
    fn paint_into(
        &mut self,
        tree: &mut WidgetTree,
        logical: (f32, f32),
        target: &wgpu::Texture,
        view: &wgpu::TextureView,
        scratch: &wgpu::Texture,
    ) -> (Option<Vec<Rect>>, usize) {
        let s = 2.0f32;
        let px = (target.width(), target.height());
        tree.layout(logical, s, &mut self.text);
        self.scene.clear(s);
        let damage = tree.paint(&mut self.scene, &mut self.text);
        let blits = tree.take_blits();
        let to_px = |r: Rect, round: bool| {
            let f = |v: f32, up: bool| {
                if round {
                    (v * s).round()
                } else if up {
                    (v * s).ceil()
                } else {
                    (v * s).floor()
                }
            };
            let (x0, y0, x1, y1) = (
                f(r.x, false),
                f(r.y, false),
                f(r.x + r.w, true),
                f(r.y + r.h, true),
            );
            [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]
        };
        if damage.is_some() {
            for b in &blits {
                self.renderer.blit(
                    &self.gpu,
                    target,
                    scratch,
                    to_px(b.rect, true),
                    (b.dx * s).round() as i32,
                    (b.dy * s).round() as i32,
                );
            }
        }
        let scissors: Option<Vec<[u32; 4]>> = damage
            .as_ref()
            .map(|rects| rects.iter().map(|r| to_px(*r, false)).collect());
        self.renderer.render_region(
            &self.gpu,
            &self.scene,
            &mut self.text,
            view,
            None,
            px,
            damage.is_none().then_some(theme::BG.get()),
            scissors.as_deref(),
        );
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        (damage, blits.len())
    }
}

mod bench {
    use super::*;

    /// Headless: the tree alone at window height, scrolled 50 px per frame
    /// (blits) and speed-searched, timing CPU+GPU per frame.
    pub fn run(view: TreeView, scan_ms: f32) {
        let mut off = Offscreen::new();
        let mut tree = WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        tree.set_focus(Some(id));
        let logical = (340.0, 900.0);
        let (target, tview) = off.renderer.create_target(&off.gpu, (680, 1800));
        let (scratch, _) = off.renderer.create_target(&off.gpu, (680, 1800));

        let t = Instant::now();
        tree.get_mut::<TreeView>(id).unwrap().expand_all();
        let expand = t.elapsed().as_secs_f32() * 1000.0;
        off.paint_into(&mut tree, logical, &target, &tview, &scratch);

        let mut total = Vec::new();
        for _ in 0..720 {
            let t = Instant::now();
            tree.scroll((100.0, 400.0), 0.0, 50.0, true);
            off.paint_into(&mut tree, logical, &target, &tview, &scratch);
            total.push(t.elapsed().as_secs_f32() * 1000.0);
        }
        let g = Summary::of(&total[20..]);

        let mut per_key = Vec::new();
        for c in "mod.rs".chars() {
            let t = Instant::now();
            tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
                c.to_string(),
            )));
            per_key.push(t.elapsed().as_secs_f32() * 1000.0);
        }
        let k = Summary::of(&per_key);
        let rows = tree.get_mut_quiet::<TreeView>(id).unwrap().row_count();
        println!("== ui-spike headless bench ==");
        println!("tree: {rows} rows (scan {scan_ms:.0} ms) · expand all {expand:.1} ms");
        println!(
            "scroll 50 px/frame, 700 frames (blit + exposed strip): cpu+gpu p50 {:.2} p99 {:.2} max {:.2} ms",
            g.p50, g.p99, g.max
        );
        println!(
            "speed-search keystroke (with a match): mean {:.3} max {:.3} ms",
            k.mean, k.max
        );
    }
}

mod verify {
    use super::*;
    use oxide_ui::kit::Event;
    use oxide_ui::tree::{INDENT, ROW_HEIGHT};
    use winit::event::{Ime, MouseButton};

    /// Each interaction's partial repaint (with blits) must match a full
    /// repaint pixel for pixel.
    pub fn run(mut tree: WidgetTree, project: WidgetId) -> bool {
        let mut off = Offscreen::new();
        let logical = (1280.0, 900.0);
        let px = (2560, 1800);
        let (inc, inc_view) = off.renderer.create_target(&off.gpu, px);
        let (reference, ref_view) = off.renderer.create_target(&off.gpu, px);
        let (scratch, _) = off.renderer.create_target(&off.gpu, px);
        tree.set_focus(Some(project));
        off.paint_into(&mut tree, logical, &inc, &inc_view, &scratch);
        let pf = tree.frame(project);
        let row_y = move |row: f32| pf.y + (row + 0.5) * ROW_HEIGHT;
        let arrow_x = move |depth: f32| pf.x + 8.0 + depth * INDENT + 4.0;

        type Step = Box<dyn Fn(&mut WidgetTree)>;
        let click = |x: f32, y: f32, n: u8| -> Step {
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_down((x, y), MouseButton::Left, n);
                t.mouse_up((x, y), MouseButton::Left);
            })
        };
        let steps: Vec<(&str, Step)> = vec![
            ("select row 5", click(pf.x + 120.0, row_y(5.0), 1)),
            // Dragging a row (D-248): the folder under it outlined, moving
            // one row at a time, then dropped.
            (
                "drag: press row 5, move 2 px",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_down((pf.x + 120.0, row_y(5.0)), MouseButton::Left, 1);
                    t.mouse_moved((pf.x + 122.0, row_y(5.0)));
                }),
            ),
            (
                "drag: over row 2",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((pf.x + 120.0, row_y(2.0)));
                }),
            ),
            (
                "drag: over row 3",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((pf.x + 120.0, row_y(3.0)));
                }),
            ),
            (
                "drag: dropped on row 3",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_up((pf.x + 120.0, row_y(3.0)), MouseButton::Left);
                }),
            ),
            // Several rows selected (D-251), a row at a time.
            (
                "⇧↓ selects a row more",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_DOWN_SEL);
                }),
            ),
            (
                "⇧↓ another",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_DOWN_SEL);
                }),
            ),
            (
                "⇧↑ one less",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_UP_SEL);
                }),
            ),
            (
                "↓ back to one",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_DOWN);
                }),
            ),
            ("expand row 3 (arrow)", click(arrow_x(1.0), row_y(3.0), 1)),
            ("select row 9", click(pf.x + 160.0, row_y(9.0), 1)),
            (
                "scroll down 4.4 rows",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((pf.x + 100.0, row_y(10.0)), 0.0, 4.4 * ROW_HEIGHT, true);
                }),
            ),
            (
                "scroll up 1.7 rows",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((pf.x + 100.0, row_y(10.0)), 0.0, -1.7 * ROW_HEIGHT, true);
                }),
            ),
            (
                "scroll down 1 px",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((pf.x + 100.0, row_y(10.0)), 0.0, 1.0, true);
                }),
            ),
            // The scrollbar (D-187): a press below the thumb pages down,
            // then the thumb is dragged back up a little.
            (
                "a press on the scrollbar pages",
                click(pf.x + pf.w - 5.0, pf.y + pf.h - 20.0, 1),
            ),
            (
                "drag the scrollbar's thumb",
                Box::new(move |t: &mut WidgetTree| {
                    // After paging to the end, the thumb sits at the bottom.
                    let x = pf.x + pf.w - 5.0;
                    t.mouse_down((x, pf.y + pf.h - 10.0), MouseButton::Left, 1);
                    t.mouse_moved((x, pf.y + pf.h - 31.0));
                    t.mouse_up((x, pf.y + pf.h - 31.0), MouseButton::Left);
                }),
            ),
            (
                "collapse via double-click",
                click(pf.x + 160.0, row_y(1.0), 2),
            ),
            (
                "speed search \"car\"",
                Box::new(|t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Commit("car".into())));
                }),
            ),
            (
                "speed search \"cargo\"",
                Box::new(|t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Commit("go".into())));
                }),
            ),
            // The field's caret and selection repaint it (issue #37,
            // D-1797036962): one character each.
            (
                "speed search caret ←",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_LEFT);
                }),
            ),
            (
                "speed search ⇧← selects",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_LEFT_SEL);
                }),
            ),
        ];

        let mut ok = true;
        println!("== ui-spike partial-redraw verification ==");
        for (step_no, (name, step)) in steps.into_iter().enumerate() {
            step(&mut tree);
            let (damage, blits) = off.paint_into(&mut tree, logical, &inc, &inc_view, &scratch);
            tree.invalidate_all();
            off.paint_into(&mut tree, logical, &reference, &ref_view, &scratch);
            let a = off.renderer.read_texture(&off.gpu, &inc);
            let b = off.renderer.read_texture(&off.gpu, &reference);
            if let Ok(dir) = std::env::var("OXIDE_VERIFY_PNG_DIR") {
                // Debug: save each step's incremental frame.
                let path = format!("{dir}/ui-{step_no:02}.png");
                let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
                let mut enc = png::Encoder::new(file, px.0, px.1);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().unwrap().write_image_data(&a).unwrap();
            }
            let differing = a
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 1))
                .count();
            let area = match &damage {
                None => 100.0,
                Some(r) => {
                    r.iter().map(|r| r.w * r.h).sum::<f32>() / (logical.0 * logical.1) * 100.0
                }
            };
            println!(
                "{name:<28} repainted {area:>5.1}%{} · {differing} differing pixels",
                if blits > 0 {
                    format!(" + {blits} blit(s)")
                } else {
                    String::new()
                }
            );
            ok &= differing == 0;
        }
        ok
    }
}
