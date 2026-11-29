//! A shader's live preview beside its editor (D-555,
//! `docs/shader-preview-plan.md`): the Editor and Preview pane's third
//! kind, after Markup and Table.
//!
//! - **The toolbar:** Square (the plane at 1:1, as large as fits,
//!   centred; the default), Fill (the plane filling the picture) or Sphere
//!   (D-559), then Pause (Play) and Restart.
//! - **The picture:** the shader drawn by `oxide_render::shader_preview` on
//!   its own device and thread, shown as a surface. The mouse over it is
//!   the shader's `mouse`; dragging turns the sphere.
//! - **The Uniforms panel,** at the bottom of a vertical split: a row per
//!   uniform the shader reads that the preview doesn't fill in itself.
//!   Each number has a field to type in and a handle to drag (Shift for
//!   finer steps); a colour (`color`, `colour`, `tint`, `albedo`) shows a
//!   swatch. Values are kept by name while the file's open, through
//!   recompiles.
//! - **Compiling** happens 300 ms after typing stops. The last program
//!   that compiled keeps drawing while the text has errors; the errors go
//!   to the editor and the Problems window, and the first is shown over
//!   the picture.
//! - **Frames only when needed:** one when something it's drawn with
//!   changes; every frame, paced by their arrival, only while a shader that
//!   reads `time` plays. A still shader costs nothing once drawn.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_render::shader_preview::{
    CompileError, FieldKind, Mesh, PreviewEvent, Program, Scalar, ShaderPreview, View,
    default_value,
};
use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Axis, IconBar, Label, Panel, SegmentedControl, Side, SplitOptions, SurfaceInput, SurfaceView,
    TextField,
};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::language::ShaderPreviewContribution;

/// Called from the preview's thread when it has something.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// How long typing rests before the shader compiles again (a debounce).
const PAUSE: Duration = Duration::from_millis(300);

/// What the pane's widgets asked for, read each frame.
#[derive(Default)]
struct Input {
    /// The mesh asked for, and whether the plane is square.
    mesh: Option<(Mesh, bool)>,
    toggle_play: bool,
    restart: bool,
    reset: bool,
    /// The user's uniforms by name.
    values: HashMap<String, Vec<f32>>,
    changed: bool,
    /// The pointer over the picture (its points), a button down.
    mouse: (f32, f32, bool),
    /// A drag: where it started and the turn then.
    drag: Option<(f32, f32, f32, f32)>,
    yaw: f32,
    pitch: f32,
    sphere: bool,
}

pub struct ShaderPane {
    prepare: crate::language::ShaderPreviewContribution,
    preview: Option<ShaderPreview>,
    canvas: WidgetId,
    status: WidgetId,
    rows: WidgetId,
    play: WidgetId,
    input: Rc<RefCell<Input>>,
    mesh: Mesh,
    /// The plane at 1:1 in the middle of the picture (D-559).
    square: bool,
    playing: bool,
    /// Seconds played before `since`, and since when it's been playing.
    played: f32,
    since: Option<Instant>,
    frame: u32,
    /// The text's version seen, and when it changed (compiled `PAUSE`
    /// later).
    seen: Option<u64>,
    edited: Option<Instant>,
    /// Sent to compile; then the one drawing.
    pending: Option<Program>,
    program: Option<Program>,
    /// The rows built, for these fields.
    fields: Vec<(String, FieldKind)>,
    in_flight: bool,
    last: Option<View>,
    errors: Vec<CompileError>,
}

impl ShaderPane {
    /// The pane's widgets, in `pane`.
    pub fn build(
        tree: &mut WidgetTree,
        pane: WidgetId,
        prepare: ShaderPreviewContribution,
    ) -> Self {
        let pad = LengthPercentage::length;
        let input: Rc<RefCell<Input>> = Rc::new(RefCell::new(Input {
            yaw: 0.6,
            pitch: 0.35,
            ..Default::default()
        }));
        // The toolbar.
        let bar = tree.add_child(
            pane,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: AlignItems::CENTER,
                gap: oxide_ui::kit::taffy::Size {
                    width: pad(8.0),
                    height: pad(0.0),
                },
                // Clear of the view menu at the tab's top right.
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(10.0),
                    right: pad(190.0),
                    top: pad(5.0),
                    bottom: pad(5.0),
                },
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::auto(),
                    height: LengthPercentageAuto::length(36.0),
                },
                ..Default::default()
            }),
        );
        // The segmented control fills its holder: 150 px of it.
        let seg = tree.add_child(
            bar,
            Panel::new(Style {
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(210.0),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }),
        );
        let i = input.clone();
        tree.add_child(
            seg,
            SegmentedControl::new(vec!["Square".into(), "Fill".into(), "Sphere".into()], 0)
                .on_change(move |_, n| {
                    i.borrow_mut().mesh = Some(match n {
                        0 => (Mesh::Plane, true),
                        1 => (Mesh::Plane, false),
                        _ => (Mesh::Sphere, false),
                    });
                }),
        );
        let i = input.clone();
        let play = tree.add_child(
            bar,
            IconBar::new(vec![
                (oxide_ui::icons::run_pause().clone(), "Pause".into()),
                (oxide_ui::icons::run_rerun().clone(), "Restart".into()),
            ])
            .small_hover()
            .on_click(move |_, n| {
                let mut i = i.borrow_mut();
                if n == 0 {
                    i.toggle_play = true;
                } else {
                    i.restart = true;
                }
            }),
        );
        tree.add_child(pane, hairline());
        // The picture over the Uniforms panel.
        let body = tree.add_child(pane, Panel::new(grow_column()));
        let top = tree.add(Panel::new(grow_column()));
        let status = tree.add_child(
            top,
            Label::new("").color(theme::ERROR_TEXT).with_style(Style {
                flex_shrink: 0.0,
                margin: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(12.0),
                    right: LengthPercentageAuto::length(12.0),
                    top: LengthPercentageAuto::length(8.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        tree.set_hidden(status, true);
        let i = input.clone();
        let canvas = tree.add_child(
            top,
            SurfaceView::new()
                .label("Shader preview")
                .on_input(move |e| pointer(&mut i.borrow_mut(), e)),
        );
        let bottom = tree.add(Panel::new(grow_column()).background(theme::BG));
        let head = tree.add_child(
            bottom,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: AlignItems::CENTER,
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(12.0),
                    right: pad(10.0),
                    top: pad(6.0),
                    bottom: pad(4.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(
            head,
            Label::new("Uniforms")
                .color(theme::TEXT_MUTED)
                .with_style(Style {
                    flex_grow: 1.0,
                    ..Default::default()
                }),
        );
        let i = input.clone();
        tree.add_child(
            head,
            oxide_ui::kit::widgets::Button::new("Reset")
                .size(oxide_ui::kit::widgets::ButtonSize::Compact)
                .not_focusable()
                .on_click(move |_| i.borrow_mut().reset = true),
        );
        let (_, rows) = oxide_ui::kit::widgets::scroll_view(
            tree,
            bottom,
            Style {
                flex_direction: FlexDirection::Column,
                gap: oxide_ui::kit::taffy::Size {
                    width: pad(0.0),
                    height: pad(4.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(12.0),
                    right: pad(12.0),
                    top: pad(2.0),
                    bottom: pad(10.0),
                },
                ..Default::default()
            },
        );
        oxide_ui::kit::widgets::split(
            tree,
            body,
            top,
            bottom,
            SplitOptions {
                min: 60.0,
                line: theme::SHELL.into(),
                ..SplitOptions::new(Axis::Vertical, Side::Trailing, 200.0)
            },
        );
        Self {
            prepare,
            preview: None,
            canvas,
            status,
            rows,
            play,
            input,
            mesh: Mesh::Plane,
            square: true,
            playing: true,
            played: 0.0,
            since: Some(Instant::now()),
            frame: 0,
            seen: None,
            edited: None,
            pending: None,
            program: None,
            fields: Vec::new(),
            in_flight: false,
            last: None,
            errors: Vec::new(),
        }
    }

    /// Woken (the preview's thread has news, a frame most often): the
    /// picture damaged, so a frame is drawn now and `sync` takes the news
    /// and asks for the next one. Without this an animation waited for
    /// whatever redrew next (the caret's blink, D-558).
    pub fn woken(&self, tree: &mut WidgetTree) {
        if self.preview.as_ref().is_some_and(ShaderPreview::has_events) {
            let f = tree.frame(self.canvas);
            tree.invalidate(Rect::new(f.x, f.y, f.w.min(1.0), f.h.min(1.0)));
        }
    }

    /// Seconds played.
    fn time(&self) -> f32 {
        self.played + self.since.map_or(0.0, |s| s.elapsed().as_secs_f32())
    }

    /// Each frame: compile after a pause in typing, take the preview's
    /// events, follow the widgets, and ask for a frame when one's due.
    /// Returns the errors when they changed (for the editor and Problems).
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        path: &Path,
        shown: bool,
        wake: Option<&Wake>,
        scale: f32,
    ) -> Option<Vec<CompileError>> {
        let mut errors_changed = false;
        // The text, compiled a pause after it changes (at once at first).
        let now = Instant::now();
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            let version = e.buffer.version();
            if self.seen != Some(version) {
                self.edited = Some(if self.seen.is_none() {
                    now - PAUSE
                } else {
                    now
                });
                self.seen = Some(version);
            }
        }
        if !shown {
            return None;
        }
        let wake = wake?;
        if self.preview.is_none() {
            let p = ShaderPreview::new(wake.clone());
            if let Some(c) = tree.get_mut_quiet::<SurfaceView>(self.canvas) {
                c.set_surface(Some(p.surface()));
            }
            self.preview = Some(p);
        }
        if let Some(at) = self.edited {
            if now >= at + PAUSE {
                self.edited = None;
                let text = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .map(|e| e.buffer.text())
                    .unwrap_or_default();
                match (self.prepare.prepare)(path, &text) {
                    Ok(p) => {
                        if let Some(preview) = &self.preview {
                            preview.set_program(p.clone());
                        }
                        self.pending = Some(p);
                    }
                    Err(errs) => {
                        self.errors = errs;
                        errors_changed = true;
                    }
                }
            } else {
                tree.invalidate_at(Rect::new(0.0, 0.0, 1.0, 1.0), at + PAUSE);
            }
        }
        // What the preview did.
        let events = self
            .preview
            .as_ref()
            .map(|p| p.take_events())
            .unwrap_or_default();
        for e in events {
            match e {
                PreviewEvent::Compiled(Ok(())) => {
                    if let Some(p) = self.pending.take() {
                        self.program = Some(p);
                    }
                    if !self.errors.is_empty() {
                        self.errors.clear();
                        errors_changed = true;
                    }
                    self.last = None;
                    self.rebuild_rows(tree);
                }
                PreviewEvent::Compiled(Err(errors)) => {
                    self.pending = None;
                    self.errors = errors;
                    errors_changed = true;
                }
                PreviewEvent::Frame { width, height } => {
                    self.in_flight = false;
                    if let Some(c) = tree.get_mut::<SurfaceView>(self.canvas) {
                        c.frame_arrived(width, height, scale);
                    }
                }
            }
        }
        if errors_changed {
            self.show_status(tree);
        }
        self.follow_widgets(tree);
        // A frame, when one's due.
        let Some(program) = &self.program else {
            return errors_changed.then(|| self.errors.clone());
        };
        let animated = program.animated() && self.playing;
        let area = tree.frame(self.canvas);
        let margin = oxide_ui::kit::widgets::SURFACE_MARGIN;
        let mut size = (
            ((area.w - 2.0 * margin) * scale).floor().max(1.0) as u32,
            ((area.h - 2.0 * margin) * scale).floor().max(1.0) as u32,
        );
        // Square: as large as fits; the view centres it.
        if self.square && self.mesh == Mesh::Plane {
            let side = size.0.min(size.1);
            size = (side, side);
        }
        if !self.in_flight && area.w > 2.0 * margin && area.h > 2.0 * margin {
            let i = self.input.borrow();
            let bg = theme::BG.get();
            let view = View {
                mesh: self.mesh,
                size,
                time: self.time(),
                frame: self.frame,
                mouse: [
                    i.mouse.0 * scale,
                    i.mouse.1 * scale,
                    if i.mouse.2 { 1.0 } else { 0.0 },
                ],
                yaw: i.yaw,
                pitch: i.pitch,
                background: [bg.r, bg.g, bg.b, 1.0],
                values: i.values.clone(),
            };
            drop(i);
            if self.last.as_ref() != Some(&view) {
                if let Some(p) = &self.preview {
                    p.render(view.clone());
                }
                self.in_flight = true;
                self.last = Some(view);
                if animated {
                    self.frame = self.frame.wrapping_add(1);
                }
            }
        }
        errors_changed.then(|| self.errors.clone())
    }

    /// The first error over the picture (dimmed), or nothing.
    fn show_status(&mut self, tree: &mut WidgetTree) {
        let text = self.errors.first().map(|e| {
            if e.line == 0 && e.column == 0 && e.length == 0 {
                e.message.clone()
            } else {
                format!("Line {}: {}", e.line + 1, e.message)
            }
        });
        if let Some(l) = tree.get_mut::<Label>(self.status) {
            l.set_text(text.clone().unwrap_or_default());
        }
        tree.set_hidden(self.status, text.is_none());
        if let Some(c) = tree.get_mut::<SurfaceView>(self.canvas) {
            c.set_dimmed(text.is_some());
        }
        tree.set_needs_layout();
    }

    /// The toolbar's and the panel's asks.
    fn follow_widgets(&mut self, tree: &mut WidgetTree) {
        let mut i = self.input.borrow_mut();
        if let Some((mesh, square)) = i.mesh.take() {
            self.mesh = mesh;
            self.square = square;
            i.sphere = mesh == Mesh::Sphere;
        }
        if std::mem::take(&mut i.toggle_play) {
            if self.playing {
                self.played = self.time();
                self.since = None;
            } else {
                self.since = Some(Instant::now());
            }
            self.playing = !self.playing;
            let (icon, name) = if self.playing {
                (oxide_ui::icons::run_pause(), "Pause")
            } else {
                (oxide_ui::icons::run_resume(), "Play")
            };
            if let Some(bar) = tree.get_mut::<IconBar>(self.play) {
                bar.set_icon(0, icon.clone(), name);
            }
        }
        if std::mem::take(&mut i.restart) {
            self.played = 0.0;
            self.frame = 0;
            self.since = self.playing.then(Instant::now);
            self.last = None;
        }
        let reset = std::mem::take(&mut i.reset);
        if reset {
            i.values.clear();
            i.yaw = 0.6;
            i.pitch = 0.35;
        }
        drop(i);
        if reset {
            self.fields.clear();
            self.rebuild_rows(tree);
        }
    }

    /// A row per user uniform, when the program's set of them changed.
    fn rebuild_rows(&mut self, tree: &mut WidgetTree) {
        let Some(program) = &self.program else {
            return;
        };
        let fields: Vec<(String, FieldKind)> = program
            .user_fields()
            .map(|(_, f)| (f.name.clone(), f.kind))
            .collect();
        if fields == self.fields {
            return;
        }
        self.fields = fields.clone();
        for c in tree.children(self.rows).to_vec() {
            tree.remove(c);
        }
        if fields.is_empty() {
            tree.add_child(
                self.rows,
                Label::new(
                    "Only uniforms the preview fills in (time, resolution, mouse, matrices).",
                )
                .color(theme::TEXT_MUTED),
            );
        }
        for (name, kind) in fields {
            row(tree, self.rows, &self.input, &name, kind);
        }
        tree.set_needs_layout();
    }
}

fn grow_column() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

fn hairline() -> Panel {
    Panel::new(Style {
        flex_shrink: 0.0,
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::length(1.0),
        },
        ..Default::default()
    })
    .background(theme::SHELL)
}

/// The pointer over the picture: the shader's `mouse`; a drag turns the
/// sphere.
fn pointer(i: &mut Input, e: &SurfaceInput) {
    match *e {
        SurfaceInput::MouseMoved { x, y } => {
            i.mouse = (x, y, false);
        }
        SurfaceInput::MouseDown { x, y, .. } => {
            i.mouse = (x, y, true);
            i.drag = Some((x, y, i.yaw, i.pitch));
        }
        SurfaceInput::MouseDragged { x, y } => {
            i.mouse = (x, y, true);
            if i.sphere
                && let Some((x0, y0, yaw, pitch)) = i.drag
            {
                i.yaw = yaw + (x - x0) * 0.01;
                i.pitch = (pitch + (y - y0) * 0.01).clamp(-1.5, 1.5);
            }
        }
        SurfaceInput::MouseUp { x, y, .. } => {
            i.mouse = (x, y, false);
            i.drag = None;
        }
        _ => {}
    }
}

/// Whether a field is a colour, by its name.
fn is_colour(name: &str, kind: FieldKind) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(kind, FieldKind::Vector(3 | 4, Scalar::F32))
        && ["color", "colour", "tint", "albedo"]
            .iter()
            .any(|c| n.contains(c))
}

/// A number as it's shown in its field.
fn format(v: f32, kind: FieldKind) -> String {
    match kind {
        FieldKind::Scalar(Scalar::I32 | Scalar::U32)
        | FieldKind::Vector(_, Scalar::I32 | Scalar::U32) => {
            format!("{}", v.round() as i64)
        }
        _ => {
            let s = format!("{v:.3}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if matches!(s, "" | "-" | "-0") {
                "0".into()
            } else {
                s.into()
            }
        }
    }
}

/// A uniform's row: its name, a swatch for a colour, and a field and a
/// drag handle per number (a matrix: its name and "the identity").
fn row(
    tree: &mut WidgetTree,
    rows: WidgetId,
    input: &Rc<RefCell<Input>>,
    name: &str,
    kind: FieldKind,
) {
    let pad = LengthPercentage::length;
    let r = tree.add_child(
        rows,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(4.0),
                height: pad(0.0),
            },
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::auto(),
                height: LengthPercentageAuto::length(28.0),
            },
            ..Default::default()
        })
        .labeled(name),
    );
    tree.add_child(
        r,
        Label::new(name).with_style(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(130.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }),
    );
    if let FieldKind::Matrix { .. } = kind {
        tree.add_child(
            r,
            Label::new("a matrix: the identity").color(theme::TEXT_MUTED),
        );
        return;
    }
    let values = input
        .borrow_mut()
        .values
        .entry(name.to_string())
        .or_insert_with(|| default_value(kind))
        .clone();
    let swatch = is_colour(name, kind).then(|| {
        tree.add_child(
            r,
            Swatch {
                input: input.clone(),
                name: name.to_string(),
            },
        )
    });
    for (c, v) in values.iter().enumerate().take(kind.components()) {
        let handle = tree.add_child(
            r,
            Scrub {
                input: input.clone(),
                name: name.to_string(),
                component: c,
                kind,
                field: None,
                swatch,
                from: None,
            },
        );
        let i = input.clone();
        let n = name.to_string();
        let field = tree.add_child(
            r,
            TextField::new("0")
                .small()
                .width(64.0)
                .on_change(move |cx, text| {
                    if let Ok(v) = text.trim().parse::<f32>() {
                        let mut i = i.borrow_mut();
                        if let Some(vs) = i.values.get_mut(&n)
                            && let Some(x) = vs.get_mut(c)
                        {
                            *x = v;
                        }
                        i.changed = true;
                        drop(i);
                        if let Some(s) = swatch {
                            cx.widget_mut::<Swatch>(s);
                        }
                    }
                }),
        );
        if let Some(f) = tree.get_mut_quiet::<TextField>(field) {
            f.set_text(format(*v, kind));
        }
        if let Some(h) = tree.get_mut_quiet::<Scrub>(handle) {
            h.field = Some(field);
        }
    }
}

/// A colour uniform's swatch.
struct Swatch {
    input: Rc<RefCell<Input>>,
    name: String,
}

impl Widget for Swatch {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(20.0),
                height: Dimension::length(20.0),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(4.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let v = self
            .input
            .borrow()
            .values
            .get(&self.name)
            .cloned()
            .unwrap_or_default();
        let c = |i: usize| v.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        cx.scene.quad(
            Quad::fill(
                cx.bounds(),
                oxide_render::Color::rgba(c(0), c(1), c(2), 1.0),
            )
            .rounded(4.0)
            .border(1.0, theme::BORDER.get()),
        );
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ColorWell);
        cx.node.set_label(format!("{} colour", self.name));
    }

    oxide_ui::impl_as_any!();
}

/// A number's drag handle: dragging sideways changes the number (a
/// hundredth a pixel, a tenth with an integer; Shift for a tenth of that),
/// and its field shows it.
struct Scrub {
    input: Rc<RefCell<Input>>,
    name: String,
    component: usize,
    kind: FieldKind,
    field: Option<WidgetId>,
    swatch: Option<WidgetId>,
    /// The drag: where it started, and the number then.
    from: Option<(f32, f32)>,
}

impl Scrub {
    fn value(&self) -> f32 {
        self.input
            .borrow()
            .values
            .get(&self.name)
            .and_then(|v| v.get(self.component).copied())
            .unwrap_or(1.0)
    }
}

impl Widget for Scrub {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(14.0),
                height: Dimension::length(22.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        // Two small arrows, left and right.
        let b = cx.bounds();
        let c = if cx.is_hovered() || self.from.is_some() {
            theme::TEXT.get()
        } else {
            theme::TEXT_MUTED.get()
        };
        let (mx, my) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
        for (x, dir) in [(mx - 3.5, -1.0), (mx + 3.5, 1.0)] {
            for k in 0..3 {
                let k = k as f32;
                let h = 5.0 - 2.0 * k;
                cx.scene.quad(Quad::fill(
                    Rect::new(x + dir * k - 0.5, my - h / 2.0, 1.0, h),
                    c,
                ));
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::EwResize);
                }
                cx.set_needs_display();
                false
            }
            Event::MouseExited => {
                if self.from.is_none()
                    && let Some(w) = cx.window()
                {
                    w.set_cursor(winit::window::CursorIcon::Default);
                }
                cx.set_needs_display();
                false
            }
            Event::MouseDown { pos, .. } => {
                self.from = Some((pos.0, self.value()));
                true
            }
            Event::MouseDragged { pos } => {
                let Some((x0, v0)) = self.from else {
                    return false;
                };
                let integer = matches!(
                    self.kind,
                    FieldKind::Scalar(Scalar::I32 | Scalar::U32)
                        | FieldKind::Vector(_, Scalar::I32 | Scalar::U32)
                );
                let mut step = if integer { 0.1 } else { 0.01 };
                if cx.modifiers().shift_key() {
                    step *= 0.1;
                }
                let mut v = v0 + (pos.0 - x0) * step;
                if integer {
                    v = v.round();
                }
                if matches!(
                    self.kind,
                    FieldKind::Scalar(Scalar::U32) | FieldKind::Vector(_, Scalar::U32)
                ) {
                    v = v.max(0.0);
                }
                {
                    let mut i = self.input.borrow_mut();
                    if let Some(x) = i
                        .values
                        .get_mut(&self.name)
                        .and_then(|vs| vs.get_mut(self.component))
                    {
                        *x = v;
                    }
                    i.changed = true;
                }
                if let Some(f) = self.field
                    && let Some(t) = cx.widget_mut::<TextField>(f)
                {
                    t.set_text(format(v, self.kind));
                }
                if let Some(s) = self.swatch {
                    cx.widget_mut::<Swatch>(s);
                }
                true
            }
            Event::MouseUp { .. } => {
                self.from = None;
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Slider);
        cx.node
            .set_label(format!("{} {}", self.name, self.component + 1));
        cx.node.set_numeric_value(self.value() as f64);
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_colours() {
        let f = FieldKind::Scalar(Scalar::F32);
        assert_eq!(format(1.0, f), "1");
        assert_eq!(format(0.25, f), "0.25");
        assert_eq!(format(-0.0004, f), "0");
        assert_eq!(format(2.6, FieldKind::Scalar(Scalar::I32)), "3");
        assert!(is_colour("tint", FieldKind::Vector(3, Scalar::F32)));
        assert!(is_colour("baseColor", FieldKind::Vector(4, Scalar::F32)));
        assert!(!is_colour("light", FieldKind::Vector(3, Scalar::F32)));
        assert!(!is_colour("tint", FieldKind::Scalar(Scalar::F32)));
    }

    /// Dragging a handle changes its number, shown in its field.
    #[test]
    fn a_handle_scrubs_its_number() {
        let mut tree = WidgetTree::new();
        let rows = tree.add(Panel::new(Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(600.0),
                height: Dimension::length(200.0),
            },
            ..Default::default()
        }));
        tree.set_root(rows);
        let input: Rc<RefCell<Input>> = Rc::default();
        row(
            &mut tree,
            rows,
            &input,
            "speed",
            FieldKind::Scalar(Scalar::F32),
        );
        tree.layout((600.0, 200.0), 1.0, &mut oxide_render::TextSystem::new());
        let r = tree.children(rows)[0];
        let handle = tree.children(r)[1];
        let field = tree.children(r)[2];
        let f = tree.frame(handle);
        let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        tree.mouse_down((x, y), winit::event::MouseButton::Left, 1);
        tree.mouse_moved((x + 50.0, y));
        tree.mouse_up((x + 50.0, y), winit::event::MouseButton::Left);
        let v = input.borrow().values["speed"][0];
        assert!((v - 1.5).abs() < 1e-4, "{v}");
        assert_eq!(
            tree.get_mut_quiet::<TextField>(field).unwrap().text(),
            "1.5"
        );
    }

    /// A drag on the sphere turns it; on the plane it only moves the
    /// mouse.
    #[test]
    fn dragging_turns_the_sphere() {
        let mut i = Input {
            sphere: true,
            ..Default::default()
        };
        pointer(
            &mut i,
            &SurfaceInput::MouseDown {
                x: 10.0,
                y: 10.0,
                button: 0,
                clicks: 1,
            },
        );
        pointer(&mut i, &SurfaceInput::MouseDragged { x: 110.0, y: 10.0 });
        assert!((i.yaw - 1.0).abs() < 1e-5);
        assert_eq!(i.mouse, (110.0, 10.0, true));
        i.sphere = false;
        pointer(&mut i, &SurfaceInput::MouseDragged { x: 210.0, y: 10.0 });
        assert!((i.yaw - 1.0).abs() < 1e-5, "the plane doesn't turn");
    }
}
