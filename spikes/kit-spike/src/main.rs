//! Phase 0 `kit` demo: an AppKit-style retained widget window with
//! dirty-rect redraw (ADR 0001, docs/ui-kit.md).
//!
//! ```text
//! kit-spike [--bench] [--snapshot out.png]
//! ```
//! - Left: a 100k-row virtualized list of the cargo registry's files.
//! - Right: a declarative Appearance section (ADR 0003), details, a filter
//!   field and buttons (Tab cycles focus), and a long scrolling form.
//! - Cmd+Alt+Shift+F flashes every repainted region: watch the caret blink
//!   repaint only the text field, and a selection change repaint two rows.
//! - `--bench` focuses the text field and idles for 10 s, then prints how
//!   many frames were drawn and how much of the window they covered.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::view::{
    Component, View, ViewCx, ViewExt, button, hosting, label, text_field, toggle,
};
use oxide_ui::kit::widgets::{Button, Label, ListView, Panel, TextField, scroll_view, split_view};
use oxide_ui::kit::{KitWindow, WidgetId, WidgetTree, WindowDelegate};
use oxide_ui::{Cx, HostOptions, theme};
use oxide_ui::{hstack, vstack};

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

/// A declarative section (ADR 0003): its body is a function of its state,
/// and a state change repaints only the widgets whose values changed.
#[derive(Clone, PartialEq)]
struct Appearance;

impl Component for Appearance {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let size = cx.state(|| 13u32);
        let wrap = cx.state(|| false);
        let whitespace = cx.state(|| true);
        let scheme = cx.state(|| String::from("Darcula"));
        let caption = |s: &str| label(s).secondary().frame(Some(110.0), None);
        vstack![
            label("Appearance (declarative)").size(15.0),
            hstack![
                caption("Font size"),
                button("−").on_click(move || size.update(|s| *s = (*s - 1).max(8))),
                label(format!("{} pt", size.get())),
                button("+").on_click(move || size.update(|s| *s = (*s + 1).min(32))),
            ],
            toggle("Soft-wrap editor lines", wrap),
            wrap.get()
                .then(|| label("Wraps at the right margin (120 columns)").secondary()),
            toggle("Show whitespace", whitespace),
            hstack![
                caption("Scheme"),
                text_field("Scheme name", scheme).width(240.0),
            ],
            label(format!(
                "Preview: {} at {} pt{}{}",
                scheme.get(),
                size.get(),
                if wrap.get() { ", wrapped" } else { "" },
                if whitespace.get() {
                    ", whitespace shown"
                } else {
                    ""
                },
            ))
            .secondary(),
        ]
        .spacing(10.0)
    }
}

struct Ids {
    field: WidgetId,
    appearance: WidgetId,
    list: WidgetId,
    detail_scroll: WidgetId,
    far_field: WidgetId,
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

    // The detail pane scrolls (NSScrollView): controls at the top, then a
    // long settings form.
    let detail_pane = tree.add(
        Panel::new(Style {
            flex_grow: 1.0,
            flex_direction: FlexDirection::Column,
            // Positioned, so the absolutely positioned header's insets
            // resolve against the pane, not the window (CSS rules).
            position: oxide_ui::kit::taffy::Position::Relative,
            min_size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        })
        .background(theme::BG)
        .labeled("Details"),
    );
    let (detail_scroll, detail) = scroll_view(
        &mut tree,
        detail_pane,
        Style {
            // Starts below the header, then scrolls under it.
            padding: oxide_ui::kit::taffy::Rect {
                top: oxide_ui::kit::taffy::LengthPercentage::length(HEADER + 16.0),
                ..pad(20.0)
            },
            gap: gap(12.0),
            ..Default::default()
        },
    );
    // A header over the top of the scroll view with a progressive backdrop
    // blur (D-138): the form scrolls under it, blurring toward the top.
    let header = tree.add_child(
        detail_pane,
        Panel::new(Style {
            position: oxide_ui::kit::taffy::Position::Absolute,
            inset: oxide_ui::kit::taffy::Rect {
                left: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                right: oxide_ui::kit::taffy::LengthPercentageAuto::length(10.0),
                top: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                bottom: oxide_ui::kit::taffy::LengthPercentageAuto::auto(),
            },
            size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::Dimension::auto(),
                height: oxide_ui::kit::taffy::Dimension::length(HEADER),
            },
            align_items: AlignItems::CENTER,
            padding: pad(20.0),
            ..Default::default()
        })
        .backdrop_blur(16.0, theme::Paint::Faded(theme::BG, 0.6))
        // A slight gradient over it: the panel colour at 0.25 to nothing.
        .backdrop_overlay(theme::Paint::Faded(theme::BG, 0.25))
        .labeled("Settings header"),
    );
    tree.add_child(header, Label::new("Settings").size(15.0));
    let appearance = hosting(&mut tree, detail, Appearance);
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

    // A long settings form below, to scroll through.
    tree.add_child(detail, Label::new("Settings").size(15.0));
    let mut far_field = field;
    for i in 1..=40 {
        let row = tree.add_child(
            detail,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                flex_shrink: 0.0,
                gap: gap(12.0),
                ..Default::default()
            }),
        );
        tree.add_child(
            row,
            Label::new(format!("Setting {i}"))
                .color(theme::TEXT_MUTED)
                .with_style(Style {
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::length(110.0),
                        height: Dimension::auto(),
                    },
                    ..Default::default()
                }),
        );
        far_field = tree.add_child(row, TextField::new(format!("Value {i}")).width(240.0));
    }

    // The list in an island (D-108), so its scroll blits meet rounded
    // corners: the verifier checks they're repainted, never carried.
    let list_island = tree.add(
        Panel::new(Style {
            flex_grow: 1.0,
            flex_direction: FlexDirection::Column,
            min_size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        })
        .background(oxide_ui::theme::PANEL)
        .island(oxide_ui::theme::ISLAND_RADIUS, oxide_ui::theme::SHELL),
    );
    tree.append(list_island, list);
    split_view(&mut tree, content, list_island, detail_pane, 380.0, 160.0);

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

    (
        tree,
        Ids {
            field,
            appearance,
            list,
            detail_scroll,
            far_field,
        },
    )
}

/// The blurred header's height over the detail pane (D-138).
const HEADER: f32 = 44.0;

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
            frame: None,
            background: theme::BG.into(),
            snapshot,
            transparent_titlebar: false,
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
    // Focus borders change at once: a step's partial frame and the full
    // one it's compared with mustn't depend on the clock (D-276).
    oxide_ui::kit::focus::set_instant(true);
    use oxide_render::{GpuContext, Renderer, Scene, TextSystem};
    use oxide_ui::kit::Event;
    use oxide_ui::kit::widgets::{ROW_HEIGHT, ScrollView};
    use winit::event::{Ime, MouseButton};

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let gpu = pollster::block_on(GpuContext::new(instance, None));
    let mut text = TextSystem::new();
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
    let mut scene = Scene::new(2.0);
    let (logical, scale) = ((1200.0, 760.0), 2.0f32);
    let px = (2400, 1520);
    let (incremental, inc_view) = renderer.create_target(&gpu, px);
    let (reference, ref_view) = renderer.create_target(&gpu, px);
    let (scratch, _) = renderer.create_target(&gpu, px);

    // First frame, in full.
    tree.layout(logical, scale, &mut text);
    scene.clear(scale);
    assert_eq!(tree.paint(&mut scene, &mut text), None);
    renderer.render_region(
        &gpu,
        &scene,
        &mut text,
        &inc_view,
        Some(&incremental),
        px,
        Some(theme::BG.get()),
        None,
    );

    let lf = tree.frame(ids.list);
    let sf = tree.frame(ids.detail_scroll);
    let (field, far_field, detail_scroll) = (ids.field, ids.far_field, ids.detail_scroll);
    let appearance = ids.appearance;
    // Widgets the declarative section built, found by type and title.
    fn find<T: oxide_ui::kit::Widget>(
        t: &mut WidgetTree,
        under: WidgetId,
        pred: impl Fn(&mut T) -> bool,
    ) -> WidgetId {
        let mut stack = vec![under];
        while let Some(id) = stack.pop() {
            if t.get_mut_quiet::<T>(id).is_some_and(&pred) {
                return id;
            }
            stack.extend(t.children(id).iter().rev());
        }
        panic!("not found")
    }
    fn click(t: &mut WidgetTree, id: WidgetId) {
        let f = t.frame(id);
        let p = (f.x + 6.0, f.y + f.h / 2.0);
        t.mouse_down(p, MouseButton::Left, 1);
        t.mouse_up(p, MouseButton::Left);
    }
    use oxide_ui::kit::widgets::Toggle;
    type Step = Box<dyn Fn(&mut WidgetTree)>;
    let steps: Vec<(&str, Step)> = vec![
        (
            "select, hover, type",
            Box::new(move |t: &mut WidgetTree| {
                let row_pos = (lf.x + 40.0, lf.y + 3.5 * ROW_HEIGHT);
                t.mouse_down(row_pos, MouseButton::Left, 1);
                t.mouse_up(row_pos, MouseButton::Left);
                t.mouse_moved((lf.x + 40.0, lf.y + 6.5 * ROW_HEIGHT));
                t.set_focus(Some(field));
                t.key_event(&Event::Ime(Ime::Commit("mod.rs".into())));
            }),
        ),
        (
            "list scroll 5.3 rows",
            Box::new(move |t: &mut WidgetTree| {
                t.scroll((lf.x + 40.0, lf.y + 100.0), 0.0, 5.3 * ROW_HEIGHT, true);
            }),
        ),
        (
            "scroll view: scroll 230.3 px",
            Box::new(move |t: &mut WidgetTree| {
                assert!(t.scroll((sf.x + 200.0, sf.y + 200.0), 0.0, 230.3, true));
            }),
        ),
        // Under the blurred header (D-138): the smallest moves too, so a
        // blit that drags blurred pixels or leaves stale ones shows.
        (
            "scroll view: 1 px under the blurred header",
            Box::new(move |t: &mut WidgetTree| {
                assert!(t.scroll((sf.x + 200.0, sf.y + 200.0), 0.0, 1.0, true));
            }),
        ),
        (
            "scroll view: 7 px under the blurred header",
            Box::new(move |t: &mut WidgetTree| {
                assert!(t.scroll((sf.x + 200.0, sf.y + 200.0), 0.0, 7.0, true));
            }),
        ),
        (
            "scroll view: 3 px back up",
            Box::new(move |t: &mut WidgetTree| {
                assert!(t.scroll((sf.x + 200.0, sf.y + 200.0), 0.0, -3.0, true));
            }),
        ),
        (
            "focus far field (reveal)",
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(Some(far_field));
                let f = t.frame(far_field);
                assert!(f.y >= sf.y && f.y + f.h <= sf.y + sf.h, "revealed: {f:?}");
            }),
        ),
        (
            "type in revealed field",
            Box::new(|t: &mut WidgetTree| {
                t.key_event(&Event::Ime(Ime::Commit("42".into())));
            }),
        ),
        (
            "scroll view: back to top",
            Box::new(move |t: &mut WidgetTree| {
                t.scroll((sf.x + 200.0, sf.y + 200.0), 0.0, -100_000.0, true);
                assert_eq!(
                    t.get_mut_quiet::<ScrollView>(detail_scroll)
                        .unwrap()
                        .offset()
                        .1,
                    0.0
                );
            }),
        ),
        (
            "declarative: toggle inserts a row",
            Box::new(move |t: &mut WidgetTree| {
                let wrap = find::<Toggle>(t, appearance, |w| !w.is_on());
                click(t, wrap);
            }),
        ),
        (
            "declarative: font size +",
            Box::new(move |t: &mut WidgetTree| {
                let plus = find::<Button>(t, appearance, |b| b.title() == "+");
                click(t, plus);
            }),
        ),
        (
            "declarative: type into binding",
            Box::new(move |t: &mut WidgetTree| {
                let f = find::<TextField>(t, appearance, |_| true);
                t.set_focus(Some(f));
                t.key_event(&Event::Ime(Ime::Commit(" Dark".into())));
            }),
        ),
        (
            "declarative: toggle removes it",
            Box::new(move |t: &mut WidgetTree| {
                let wrap = find::<Toggle>(t, appearance, |w| w.is_on());
                click(t, wrap);
            }),
        ),
        // Focus rings draw outside the frame, at a container's edge: they
        // must neither be clipped nor leave stale pixels.
        (
            "focus ring: toggle",
            Box::new(move |t: &mut WidgetTree| {
                // "Show whitespace" (the other toggle was focused by its click).
                let ws = find::<Toggle>(t, appearance, |w| w.is_on());
                t.set_focus(Some(ws));
            }),
        ),
        (
            "focus ring: button",
            Box::new(move |t: &mut WidgetTree| {
                let minus = find::<Button>(t, appearance, |b| b.title() == "−");
                t.set_focus(Some(minus));
            }),
        ),
    ];
    // Search Everywhere's popup (D-081): results, single-row moves,
    // scrolling by keys and wheel, typing, tabs, closing.
    let mut steps = steps;
    // Glass buttons: one fixed over the scrolling form, one at its foot by
    // the scroll bar (as a dialog's are), two beside each other in it. Each reads 20 px past its frame, so what moves or changes
    // near one, or near its neighbour, must repaint it.
    {
        use oxide_ui::kit::taffy::{LengthPercentageAuto, Position};
        use std::cell::Cell;
        use std::rc::Rc;
        let ids: Rc<Cell<Option<[WidgetId; 4]>>> = Rc::default();
        let id = ids.clone();
        steps.push((
            "glass: added",
            Box::new(move |t: &mut WidgetTree| {
                let doc = t.children(detail_scroll)[0];
                let row = t.add_child(
                    doc,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        flex_shrink: 0.0,
                        gap: gap(12.0),
                        ..Default::default()
                    }),
                );
                t.detach(row);
                t.insert_at(doc, 0, row);
                let a = t.add_child(row, Button::new("Glass").capsule());
                let b = t.add_child(row, Button::new("Glass 2").default_button());
                let pane = t.parent(detail_scroll).unwrap();
                let mut fixed = |left, top, right, bottom, title: &str| {
                    let at = |v: Option<f32>| {
                        v.map_or(LengthPercentageAuto::auto(), LengthPercentageAuto::length)
                    };
                    let holder = t.add_child(
                        pane,
                        Panel::new(Style {
                            position: Position::Absolute,
                            inset: oxide_ui::kit::taffy::Rect {
                                left: at(left),
                                right: at(right),
                                top: at(top),
                                bottom: at(bottom),
                            },
                            ..Default::default()
                        }),
                    );
                    t.add_child(holder, Button::new(title).capsule())
                };
                let over = fixed(Some(150.0), Some(260.0), None, None, "Over it");
                let foot = fixed(None, None, Some(4.0), Some(4.0), "At its foot");
                id.set(Some([a, b, over, foot]));
            }),
        ));
        for (name, dy) in [
            ("glass: scroll 1 px", 1.0),
            ("glass: scroll 7 px", 7.0),
            ("glass: scroll 3 px back", -3.0),
            ("glass: scroll 24.5 px", 24.5),
            ("glass: scroll 120 px", 120.0),
            ("glass: scroll back up", -10_000.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((sf.x + 300.0, sf.y + 400.0), 0.0, dy, true);
                }),
            ));
        }
        for (name, k, press) in [
            ("glass: hover the first", 0, false),
            ("glass: hover its neighbour", 1, false),
            ("glass: press the one over the form", 2, true),
        ] {
            let ids = ids.clone();
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let f = t.frame(ids.get().unwrap()[k]);
                    let p = (f.x + 20.0, f.y + 10.0);
                    t.mouse_moved(p);
                    if press {
                        t.mouse_down(p, MouseButton::Left, 1);
                    }
                }),
            ));
        }
        let id = ids.clone();
        steps.push((
            "glass: focus, by the keyboard",
            Box::new(move |t: &mut WidgetTree| {
                let [a, _, over, _] = id.get().unwrap();
                let f = t.frame(over);
                t.mouse_up((f.x + 20.0, f.y + 10.0), MouseButton::Left);
                t.set_focus(Some(a));
            }),
        ));
        steps.push((
            "glass: removed",
            Box::new(move |t: &mut WidgetTree| {
                let [a, _, over, foot] = ids.get().unwrap();
                for id in [a, over, foot] {
                    let holder = t.parent(id).unwrap();
                    t.remove(holder);
                }
            }),
        ));
    }
    {
        use oxide_ui::kit::actions;
        use oxide_ui::kit::widgets::search_popup::{self, ROW, SearchPopup};
        use oxide_ui::kit::widgets::{SearchItem, SearchOutbox, SearchScope, SearchSection};
        use std::cell::Cell;
        use std::rc::Rc;
        let popup: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let outbox = SearchOutbox::default();
        let sections = |query: &str, n: usize| {
            let item = |id: u64, title: String, detail: &str, hint: &str, badge: char| SearchItem {
                id,
                matches: if query.is_empty() {
                    vec![]
                } else {
                    std::iter::once(0..query.len().min(title.len())).collect()
                },
                title,
                detail: detail.into(),
                hint: hint.into(),
                badge: Some((badge, theme::syntax_fg("type"))),
                enabled: true,
                tint: None,
                action: None,
            };
            vec![
                SearchSection {
                    title: "Classes".into(),
                    items: (0..3)
                        .map(|i| {
                            item(
                                i,
                                format!("{query}Model{i}"),
                                "models",
                                "src/models.rs:12",
                                'C',
                            )
                        })
                        .collect(),
                },
                SearchSection {
                    title: "Files".into(),
                    items: (0..n)
                        .map(|i| {
                            item(
                                100 + i as u64,
                                format!("{query}file_{i}.rs"),
                                "src/routes",
                                "",
                                'R',
                            )
                        })
                        .collect(),
                },
                SearchSection {
                    title: "Actions".into(),
                    items: vec![item(900, format!("{query}Save All"), "", "⌘S", 'A')],
                },
            ]
        };
        let deliver = {
            let popup = popup.clone();
            move |t: &mut WidgetTree, query: &str, n: usize| {
                let id = popup.get().unwrap();
                let p = t.get_mut_quiet::<SearchPopup>(id).unwrap();
                let generation = p.generation();
                if let Some(r) = p.set_results(generation, sections(query, n)) {
                    t.invalidate(r);
                }
            }
        };
        let pressed = |a: oxide_ui::kit::Action, times: usize| -> Step {
            Box::new(move |t: &mut WidgetTree| {
                for _ in 0..times {
                    t.perform_action(&a);
                }
            })
        };
        let (p1, o1) = (popup.clone(), outbox.clone());
        steps.push((
            "search: open",
            Box::new(move |t: &mut WidgetTree| {
                let tabs = SearchScope::ALL
                    .iter()
                    .map(|s| s.title().to_string())
                    .collect();
                p1.set(Some(search_popup::open(
                    t,
                    tabs,
                    0,
                    o1.clone(),
                    1200.0,
                    None,
                )));
            }),
        ));
        let d = deliver.clone();
        steps.push((
            "search: results arrive",
            Box::new(move |t: &mut WidgetTree| d(t, "", 30)),
        ));
        steps.push(("search: down one row", pressed(actions::MOVE_DOWN, 1)));
        steps.push((
            "search: down to the last visible",
            pressed(actions::MOVE_DOWN, 10),
        ));
        steps.push((
            "search: down one more (scrolls a row)",
            pressed(actions::MOVE_DOWN, 1),
        ));
        let p2 = popup.clone();
        steps.push((
            "search: wheel down one row",
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(p2.get().unwrap());
                t.scroll((f.x + 200.0, f.y + 200.0), 0.0, ROW, true);
            }),
        ));
        let p3 = popup.clone();
        steps.push((
            "search: wheel up two rows",
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(p3.get().unwrap());
                t.scroll((f.x + 200.0, f.y + 200.0), 0.0, -2.0 * ROW, true);
            }),
        ));
        steps.push((
            "search: type one character",
            Box::new(|t: &mut WidgetTree| {
                t.key_event(&Event::Ime(Ime::Commit("m".into())));
            }),
        ));
        let d = deliver.clone();
        steps.push((
            "search: results for the query",
            Box::new(move |t: &mut WidgetTree| d(t, "m", 5)),
        ));
        steps.push(("search: Tab to Classes", pressed(actions::INSERT_TAB, 1)));
        let d = deliver.clone();
        steps.push((
            "search: Classes results",
            Box::new(move |t: &mut WidgetTree| d(t, "m", 2)),
        ));
        steps.push(("search: up wraps to the last", pressed(actions::MOVE_UP, 1)));
        steps.push(("search: Escape closes", pressed(actions::CANCEL, 1)));
    }
    // Documentation popup (D-085): wrapped Markdown, code blocks, a
    // scroll by one pixel and by more, a wide example scrolled sideways,
    // Escape.
    {
        use oxide_ui::kit::Placement;
        use oxide_ui::kit::actions;
        use oxide_ui::kit::widgets::doc_popup;
        use std::cell::Cell;
        use std::rc::Rc;
        let popup: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let p = popup.clone();
        steps.push((
            "docs: show",
            Box::new(move |t: &mut WidgetTree| {
                let md = "```rust\npub struct Router<S = ()> {\n    inner: Arc<RouterInner<S>>, // shared by every clone of the router, so cloning is cheap and the routes stay in one place\n}\n```\n\n---\n\nThe router type for composing **handlers** and *services*, with `inline code` and a [link](x).\n\n- one\n- two\n\n".repeat(4);
                let anchor = oxide_render::Rect::new(320.0, 140.0, 8.0, 18.0);
                p.set(Some(doc_popup::show(t, &md, None, None, anchor, Placement::Below)));
            }),
        ));
        for (name, cmd) in [
            ("docs: ⌘ over an identifier", true),
            ("docs: ⌘ released", false),
        ] {
            let p = popup.clone();
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let f = t.frame(p.get().unwrap());
                    t.set_modifiers(if cmd {
                        winit::keyboard::ModifiersState::SUPER
                    } else {
                        winit::keyboard::ModifiersState::empty()
                    });
                    // `struct` in the first code line.
                    t.mouse_moved((f.x + 10.0 + 6.0 + 50.0, f.y + 10.0 + 6.0 + 8.0));
                    t.set_modifiers(winit::keyboard::ModifiersState::empty());
                }),
            ));
        }
        for (name, dy) in [
            ("docs: scroll 1 px", 1.0),
            ("docs: scroll 37 px", 37.0),
            ("docs: scroll back", -1000.0),
        ] {
            let p = popup.clone();
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let f = t.frame(p.get().unwrap());
                    t.scroll((f.x + 40.0, f.y + 40.0), 0.0, dy, true);
                }),
            ));
        }
        for (name, dx) in [
            ("docs: example sideways 1 px", 1.0),
            ("docs: example sideways 45 px", 45.0),
            ("docs: example sideways to the end", 5000.0),
            ("docs: example sideways back", -5000.0),
        ] {
            let p = popup.clone();
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let f = t.frame(p.get().unwrap());
                    // Over the first code block.
                    let at = (f.x + 60.0, f.y + 30.0);
                    t.mouse_moved(at);
                    t.scroll(at, dx, 0.0, true);
                }),
            ));
        }
        steps.push((
            "docs: Escape closes",
            Box::new(|t: &mut WidgetTree| {
                t.perform_action(&actions::CANCEL);
            }),
        ));
    }
    // A row fading in (D-266): drawn into a texture of its own and
    // composited half-faded and 2 px low, then three quarters, then
    // scrolled a pixel with the view under it (a blit carrying the
    // composite), then in place.
    {
        use oxide_ui::kit::widgets::FadeIn;
        use std::cell::Cell;
        use std::rc::Rc;
        let fade: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let (f1, f2, f3) = (fade.clone(), fade.clone(), fade.clone());
        steps.push((
            "fade: a row half faded in",
            Box::new(move |t: &mut WidgetTree| {
                let doc = t.children(detail_scroll)[0];
                let mut w = FadeIn::new(Style::default());
                w.hold(0.5);
                let id = t.add_child(doc, w);
                t.detach(id);
                t.insert_at(doc, 0, id);
                let card = t.add_child(
                    id,
                    Panel::new(Style::default())
                        .background(theme::CHECKED)
                        .rounded(6.0),
                );
                t.add_child(card, Label::new("Fading in, as one image"));
                f1.set(Some(id));
            }),
        ));
        steps.push((
            "fade: three quarters",
            Box::new(move |t: &mut WidgetTree| {
                let id = f2.get().unwrap();
                t.get_mut::<FadeIn>(id).unwrap().hold(0.75);
            }),
        ));
        steps.push((
            "fade: scroll 1 px with it",
            Box::new(move |t: &mut WidgetTree| {
                assert!(t.scroll((sf.x + 200.0, sf.y + 200.0), 0.0, -1.0, true));
            }),
        ));
        steps.push((
            "fade: in place",
            Box::new(move |t: &mut WidgetTree| {
                let id = f3.get().unwrap();
                t.get_mut::<FadeIn>(id).unwrap().hold(1.0);
            }),
        ));
    }

    // A surface (D-333): a view of a live frame added in the scroll
    // view's content, then one pixel of its frame changed (just its view
    // redrawn), then dimmed.
    {
        use oxide_ui::kit::widgets::SurfaceView;
        use std::cell::Cell;
        use std::rc::Rc;
        let surface = Rc::new(oxide_render::Surface::new());
        let frame = |hot: bool| {
            let (w, h) = (120u32, 48u32);
            let mut p = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    p.extend_from_slice(&[(x * 2) as u8, (y * 5) as u8, 140, 255]);
                }
            }
            if hot {
                let i = ((10 * w + 30) * 4) as usize;
                p[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
            oxide_render::Frame {
                width: w,
                height: h,
                pixels: p.into(),
                dirty: hot.then_some([30, 10, 1, 1]),
            }
        };
        let view: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let (v1, v2, v3) = (view.clone(), view.clone(), view.clone());
        let (s1, s2) = (surface.clone(), surface.clone());
        steps.push((
            "surface: added",
            Box::new(move |t: &mut WidgetTree| {
                s1.set_frame(frame(false));
                let doc = t.children(detail_scroll)[0];
                let mut sv = SurfaceView::new();
                sv.set_surface(Some(s1.id()));
                sv.frame_arrived(120, 48, 2.0);
                let holder = t.add_child(
                    doc,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::length(200.0),
                            height: oxide_ui::kit::taffy::Dimension::length(60.0),
                        },
                        ..Default::default()
                    }),
                );
                t.detach(holder);
                t.insert_at(doc, 0, holder);
                v1.set(Some(t.add_child(holder, sv)));
            }),
        ));
        steps.push((
            "surface: one pixel",
            Box::new(move |t: &mut WidgetTree| {
                s2.set_frame(frame(true));
                t.get_mut::<SurfaceView>(v2.get().unwrap())
                    .unwrap()
                    .frame_arrived(120, 48, 2.0);
            }),
        ));
        steps.push((
            "surface: dimmed",
            Box::new(move |t: &mut WidgetTree| {
                t.get_mut::<SurfaceView>(v3.get().unwrap())
                    .unwrap()
                    .set_dimmed(true);
            }),
        ));
        // Kept alive to the end (the closures hold it).
        drop(surface);
    }

    // The editable table (D-386): scrolling moves its cells under a fixed
    // header and row numbers, by the smallest steps and bigger ones;
    // selection, typing and sorting repaint their cells.
    {
        use oxide_ui::kit::widgets::{MemoryTable, TableView};
        use oxide_ui::kit::{Event, actions};
        use std::cell::Cell;
        use std::rc::Rc;
        use winit::event::MouseButton;
        let table: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let pressed = |a: oxide_ui::kit::Action, _times: usize| {
            let tb = table.clone();
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(tb.get());
                t.perform_action(&a);
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        let tb = table.clone();
        steps.push((
            "table: added",
            Box::new(move |t: &mut WidgetTree| {
                let rows = (0..300)
                    .map(|r| (0..9).map(|c| format!("r{r} c{c} value")).collect())
                    .collect();
                let headers = (0..9).map(|c| format!("column {c}")).collect();
                let doc = t.children(detail_scroll)[0];
                let holder = t.add_child(
                    doc,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::length(420.0),
                            height: oxide_ui::kit::taffy::Dimension::length(220.0),
                        },
                        ..Default::default()
                    }),
                );
                t.detach(holder);
                t.insert_at(doc, 0, holder);
                let id = t.add_child(
                    holder,
                    TableView::new(MemoryTable::new(headers, rows).shared()),
                );
                tb.set(Some(id));
            }),
        ));
        let scroll = |dx: f32, dy: f32| {
            let tb = table.clone();
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(tb.get().unwrap());
                // As a mouse wheel's: steps this quick would be one
                // trackpad gesture, held to one axis (D-364).
                t.scroll((f.x + 200.0, f.y + 120.0), dx, dy, false);
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        steps.push(("table: down 1 px", scroll(0.0, 1.0)));
        steps.push(("table: right 1 px", scroll(1.0, 0.0)));
        steps.push(("table: right 4 px", scroll(4.0, 0.0)));
        steps.push(("table: left 3 px", scroll(-3.0, 0.0)));
        steps.push(("table: down 37 px", scroll(0.0, 37.0)));
        steps.push(("table: right 53 px", scroll(53.0, 0.0)));
        steps.push(("table: diagonal 17 px", scroll(17.0, 23.0)));
        steps.push(("table: back up 9 px", scroll(0.0, -9.0)));
        let click = |dx: f32, dy: f32, shift: bool| {
            let tb = table.clone();
            Box::new(move |t: &mut WidgetTree| {
                let id = tb.get().unwrap();
                let f = t.frame(id);
                t.set_focus(Some(id));
                let p = (f.x + 120.0 + dx, f.y + 60.0 + dy);
                if shift {
                    t.perform_action(&actions::MOVE_DOWN_SEL);
                } else {
                    t.mouse_down(p, MouseButton::Left, 1);
                    t.mouse_up(p, MouseButton::Left);
                }
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        steps.push(("table: a cell selected", click(0.0, 0.0, false)));
        steps.push(("table: down one row", pressed(actions::MOVE_DOWN, 1)));
        steps.push(("table: selection extended", click(0.0, 0.0, true)));
        steps.push(("table: right one cell", pressed(actions::MOVE_RIGHT, 1)));
        let tb = table.clone();
        steps.push((
            "table: typed into a cell",
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(tb.get());
                t.key_event(&Event::Ime(winit::event::Ime::Commit("x".into())));
            }),
        ));
        steps.push(("table: committed", pressed(actions::INSERT_NEWLINE, 1)));
        let tb = table.clone();
        steps.push((
            "table: sorted by a header",
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(tb.get().unwrap());
                let p = (f.x + 120.0, f.y + 10.0);
                t.mouse_down(p, MouseButton::Left, 1);
                t.mouse_up(p, MouseButton::Left);
            }),
        ));
    }
    // The outline table: rows opened and closed, scrolled by the smallest
    // steps, edited, refused, added and removed.
    {
        use oxide_ui::kit::widgets::{MemoryOutline, OutlineTable};
        use oxide_ui::kit::{Event, actions};
        use std::cell::Cell;
        use std::rc::Rc;
        let outline: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let id = outline.clone();
        steps.push((
            "outline: added",
            Box::new(move |t: &mut WidgetTree| {
                let mut rows = vec![(0, ["Root", "Group", ""].map(String::from))];
                for g in 0..30 {
                    rows.push((1, [format!("Group {g}"), "Group".into(), String::new()]));
                    for i in 0..5 {
                        rows.push((2, [format!("Item {i}"), "Number".into(), format!("{i}")]));
                    }
                }
                let model = MemoryOutline {
                    headers: ["Key", "Type", "Value"].map(String::from),
                    kinds: ["Group", "Number"].map(String::from).to_vec(),
                    group: "Group".into(),
                    rows,
                    check: |_, v| match v.parse::<f64>() {
                        Ok(_) => Ok(()),
                        Err(_) => Err("That isn't a number".into()),
                    },
                    version: 1,
                };
                let doc = t.children(detail_scroll)[0];
                let holder = t.add_child(
                    doc,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::length(300.0),
                            height: oxide_ui::kit::taffy::Dimension::length(220.0),
                        },
                        ..Default::default()
                    }),
                );
                t.detach(holder);
                t.insert_at(doc, 0, holder);
                id.set(Some(t.add_child(holder, OutlineTable::new(model.shared()))));
            }),
        ));
        let act = |a: oxide_ui::kit::Action| {
            let id = outline.clone();
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(id.get());
                t.perform_action(&a);
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        let scroll = |dx: f32, dy: f32| {
            let id = outline.clone();
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(id.get().unwrap());
                t.scroll((f.x + 100.0, f.y + 120.0), dx, dy, false);
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        let typed = |s: &'static str| {
            let id = outline.clone();
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(id.get());
                t.key_event(&Event::Ime(winit::event::Ime::Commit(s.into())));
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        steps.push(("outline: down one row", act(actions::MOVE_DOWN)));
        steps.push(("outline: a row opened", act(actions::MOVE_RIGHT)));
        steps.push(("outline: into it", act(actions::MOVE_DOWN)));
        steps.push(("outline: right one cell", act(actions::MOVE_RIGHT)));
        steps.push(("outline: down 1 px", scroll(0.0, 1.0)));
        steps.push(("outline: right 1 px", scroll(1.0, 0.0)));
        steps.push(("outline: down 37 px", scroll(0.0, 37.0)));
        steps.push(("outline: right 23 px", scroll(23.0, 0.0)));
        steps.push(("outline: back left 3 px", scroll(-3.0, 0.0)));
        steps.push(("outline: diagonal 2 px", scroll(2.0, 3.0)));
        steps.push(("outline: back up 9 px", scroll(0.0, -9.0)));
        steps.push(("outline: to the value", act(actions::MOVE_TO_END_OF_LINE)));
        steps.push(("outline: typed into it", typed("x")));
        steps.push(("outline: one more letter", typed("y")));
        steps.push(("outline: refused", act(actions::INSERT_NEWLINE)));
        steps.push(("outline: scrolled, refused", scroll(0.0, 5.0)));
        steps.push(("outline: typed again", typed("z")));
        steps.push(("outline: canceled", act(actions::CANCEL)));
        steps.push(("outline: a page down", act(actions::PAGE_DOWN)));
        steps.push(("outline: a row added", act(actions::START_NEW_LINE)));
        steps.push(("outline: kept", act(actions::INSERT_NEWLINE)));
        steps.push(("outline: moved down", act(actions::MOVE_LINE_DOWN)));
        steps.push(("outline: removed", act(actions::DELETE_BACKWARD)));
        steps.push(("outline: all opened", act(actions::EXPAND_ALL_REGIONS)));
        steps.push(("outline: to its end", act(actions::MOVE_TO_END_OF_DOCUMENT)));
        steps.push(("outline: all closed", act(actions::COLLAPSE_ALL_REGIONS)));
    }
    // Two-line rows (IDE Internal Errors): selected, hovered, scrolled by a
    // pixel and by rows, focused and not (the second line's color changes).
    for cards in [false, true] {
        use oxide_ui::kit::actions;
        use oxide_ui::kit::widgets::{CardRow, Lead, Tag};
        use std::cell::Cell;
        let named = |lines, card| if cards { card } else { lines };
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let l = list.clone();
        steps.push((
            named("two-line list: added", "cards: added"),
            Box::new(move |t: &mut WidgetTree| {
                let doc = t.children(detail_scroll)[0];
                let holder = t.add_child(
                    doc,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::length(260.0),
                            height: oxide_ui::kit::taffy::Dimension::length(200.0),
                        },
                        ..Default::default()
                    }),
                );
                t.detach(holder);
                t.insert_at(doc, 0, holder);
                let title = |i: usize| format!("Error {i}: longer than its row has room");
                let detail = |i: usize| format!("file.rs:{i} · {i} times");
                let rows = match cards {
                    false => ListView::new(40, title).details(detail),
                    true => ListView::cards(40, move |i| CardRow {
                        lead: Lead::Dot {
                            color: theme::GRAPH_1.into(),
                            ring: i % 5 == 0,
                            above: true,
                            below: true,
                        },
                        title: title(i),
                        tags: vec![Tag::new("main", theme::GRAPH_2)],
                        detail: detail(i),
                        check: Some(i % 2 == 0),
                        ..Default::default()
                    }),
                };
                l.set(Some(t.add_child(holder, rows)));
            }),
        ));
        let act = |a: oxide_ui::kit::Action| {
            let l = list.clone();
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(l.get());
                t.perform_action(&a);
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        let scroll = |dy: f32| {
            let l = list.clone();
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(l.get().unwrap());
                t.scroll((f.x + 40.0, f.y + 60.0), 0.0, dy, true);
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        steps.push((
            named("two-line list: down a row", "cards: down a row"),
            act(actions::MOVE_DOWN),
        ));
        steps.push((
            named("two-line list: down another", "cards: down another"),
            act(actions::MOVE_DOWN),
        ));
        let l = list.clone();
        steps.push((
            named("two-line list: hover", "cards: hover"),
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(l.get().unwrap());
                t.mouse_moved((f.x + 40.0, f.y + 10.0));
            }),
        ));
        steps.push((
            named("two-line list: scroll 1 px", "cards: scroll 1 px"),
            scroll(1.0),
        ));
        steps.push((
            named("two-line list: scroll 100.3 px", "cards: scroll 100.3 px"),
            scroll(100.3),
        ));
        steps.push((
            named("two-line list: not focused", "cards: not focused"),
            Box::new(|t: &mut WidgetTree| t.set_focus(None)),
        ));
        let l = list.clone();
        steps.push((
            named("two-line list: removed", "cards: removed"),
            Box::new(move |t: &mut WidgetTree| {
                let doc = t.children(detail_scroll)[0];
                let holder = t.children(doc)[0];
                assert!(t.is_descendant_or_self(l.get().unwrap(), holder));
                t.remove(holder);
            }),
        ));
    }
    // A list editor (D-782): selection, hover, rows added, removed and
    // edited (the list growing and shrinking under the table).
    {
        use oxide_ui::kit::actions;
        use oxide_ui::kit::widgets::{ListEditor, ListItems};
        use std::cell::Cell;
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let le = list.clone();
        steps.push((
            "list editor: added",
            Box::new(move |t: &mut WidgetTree| {
                let doc = t.children(detail_scroll)[0];
                let holder = t.add_child(
                    doc,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::length(360.0),
                            height: oxide_ui::kit::taffy::Dimension::auto(),
                        },
                        ..Default::default()
                    }),
                );
                t.detach(holder);
                t.insert_at(doc, 0, holder);
                let rows = ["~/Development", "~/work", "/opt/projects", "~/src"];
                let id = t.add_child(
                    holder,
                    ListEditor::new(rows.map(String::from).to_vec(), ListItems::Folders)
                        .min_rows(3),
                );
                le.set(Some(id));
            }),
        ));
        let at = |row: Option<usize>, x: f32, shift: bool| {
            let le = list.clone();
            Box::new(move |t: &mut WidgetTree| {
                let id = le.get().unwrap();
                let f = t.frame(id);
                // Rows start under the 28 px toolbar and its line.
                let y = match row {
                    Some(r) => f.y + 30.0 + 24.0 * r as f32 + 12.0,
                    None => f.y + 14.0,
                };
                t.set_modifiers(if shift {
                    winit::keyboard::ModifiersState::SHIFT
                } else {
                    winit::keyboard::ModifiersState::empty()
                });
                t.mouse_down((f.x + x, y), MouseButton::Left, 1);
                t.mouse_up((f.x + x, y), MouseButton::Left);
                t.set_modifiers(winit::keyboard::ModifiersState::empty());
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        let act = |a: oxide_ui::kit::Action| {
            let le = list.clone();
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(le.get());
                t.perform_action(&a);
            }) as Box<dyn Fn(&mut WidgetTree)>
        };
        steps.push(("list editor: a row clicked", at(Some(1), 60.0, false)));
        steps.push(("list editor: down one row", act(actions::MOVE_DOWN)));
        steps.push(("list editor: range", at(Some(0), 60.0, true)));
        let le = list.clone();
        steps.push((
            "list editor: hover over +",
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(le.get().unwrap());
                t.mouse_moved((f.x + 12.0, f.y + 14.0));
            }),
        ));
        let le = list.clone();
        steps.push((
            "list editor: hover over a row",
            Box::new(move |t: &mut WidgetTree| {
                let f = t.frame(le.get().unwrap());
                t.mouse_moved((f.x + 60.0, f.y + 30.0 + 24.0 * 3.0 + 12.0));
            }),
        ));
        steps.push((
            "list editor: removed by −",
            at(None, 4.0 + 24.0 + 6.0, false),
        ));
        let le = list.clone();
        steps.push((
            "list editor: a folder added",
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(le.get());
                oxide_ui::kit::answer_next_folder_choice(Some("/opt/new".into()));
                t.perform_action(&actions::GENERATE);
                t.update(0.0);
            }),
        ));
        steps.push(("list editor: editing", act(actions::INSERT_NEWLINE)));
        steps.push((
            "list editor: typed",
            Box::new(move |t: &mut WidgetTree| {
                t.key_event(&Event::Ime(winit::event::Ime::Commit(
                    "/opt/renamed".into(),
                )));
            }),
        ));
        let le = list.clone();
        steps.push((
            "list editor: edit kept",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&actions::INSERT_NEWLINE);
                t.update(0.0);
                let _ = le.get();
            }),
        ));
        steps.push(("list editor: all removed", act(actions::SELECT_ALL)));
        steps.push(("list editor: empty", act(actions::DELETE_BACKWARD)));
        steps.push((
            "list editor: focus lost",
            Box::new(move |t: &mut WidgetTree| t.set_focus(Some(field))),
        ));
    }

    let to_px = |r: oxide_render::Rect, round: bool| {
        let f = |v: f32, up: bool| {
            if round {
                (v * scale).round()
            } else if up {
                (v * scale).ceil()
            } else {
                (v * scale).floor()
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
    let mut ok = true;
    println!("== kit-spike partial-redraw verification ==");
    for (step_no, (name, step)) in steps.into_iter().enumerate() {
        step(tree);
        // As KitWindow does after each event.
        oxide_ui::kit::view::flush(tree);
        tree.layout(logical, scale, &mut text);
        scene.clear(scale);
        let damage = tree.paint(&mut scene, &mut text);
        let blits = tree.take_blits();
        if damage.is_some() {
            for b in &blits {
                renderer.blit(
                    &gpu,
                    &incremental,
                    &scratch,
                    to_px(b.rect, true),
                    (b.dx * scale).round() as i32,
                    (b.dy * scale).round() as i32,
                );
            }
        }
        let scissors: Option<Vec<[u32; 4]>> = damage
            .as_ref()
            .map(|rects| rects.iter().map(|r| to_px(*r, false)).collect());
        renderer.render_region(
            &gpu,
            &scene,
            &mut text,
            &inc_view,
            Some(&incremental),
            px,
            damage.is_none().then_some(theme::BG.get()),
            scissors.as_deref(),
        );
        tree.invalidate_all();
        scene.clear(scale);
        tree.paint(&mut scene, &mut text);
        renderer.render_region(
            &gpu,
            &scene,
            &mut text,
            &ref_view,
            Some(&reference),
            px,
            Some(theme::BG.get()),
            None,
        );

        let a = renderer.read_texture(&gpu, &incremental);
        if let Ok(dir) = std::env::var("OXIDE_VERIFY_PNG_DIR") {
            // Debug: save each step's incremental frame.
            let path = format!("{dir}/kit-{:02}.png", step_no);
            let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
            let mut enc = png::Encoder::new(file, px.0, px.1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&a).unwrap();
        }
        let b = renderer.read_texture(&gpu, &reference);
        if let Ok(dir) = std::env::var("OXIDE_VERIFY_PNG_DIR") {
            // And the full redraw it's compared with.
            let path = format!("{dir}/kit-{:02}-ref.png", step_no);
            let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
            let mut enc = png::Encoder::new(file, px.0, px.1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&b).unwrap();
        }
        let mut differing = 0;
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for (i, (p, q)) in a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .enumerate()
        {
            if p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 1) {
                differing += 1;
                let (x, y) = (i as u32 % px.0, i as u32 / px.0);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
        if differing > 0 {
            println!(
                "    differing within logical ({:.0},{:.0})–({:.0},{:.0}); damage {:?}",
                x0 as f32 / scale,
                y0 as f32 / scale,
                x1 as f32 / scale,
                y1 as f32 / scale,
                damage
            );
        }
        if std::env::var_os("OXIDE_VERIFY_DAMAGE").is_some() {
            println!("    damage {damage:?}");
        }
        let area = match &damage {
            None => 100.0,
            // (+ 0.0: an empty f32 sum is -0.0.)
            Some(r) => {
                r.iter().map(|r| r.w * r.h).sum::<f32>() / (logical.0 * logical.1) * 100.0 + 0.0
            }
        };
        println!(
            "{name:<30} repainted {area:>5.1}%{} · {differing} differing pixels",
            if blits.is_empty() {
                String::new()
            } else {
                format!(" + {} blit(s)", blits.len())
            }
        );
        ok &= differing == 0;
    }
    ok
}
