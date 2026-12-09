//! A shader's live preview beside its editor (D-552, D-555): the Editor
//! and Preview pane's third kind, after Markup and Table.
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
//!   swatch. A texture's row names its picture (the preview's sample
//!   until one's chosen) and has Choose Image…; a switch the shader tests
//!   (`#ifdef FINAL`) has a checkbox, and turning it on compiles the
//!   shader again with it defined (D-1121). Values, pictures and switches
//!   are kept by name while the file's open, through recompiles.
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
use oxide_render::Rect;
use oxide_render::shader_preview::{
    CompileError, FieldKind, Image, Mesh, PreviewEvent, Program, Scalar, ShaderPreview, View,
    default_value,
};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Axis, Button, ButtonSize, ColorWell, IconBar, Label, Panel, SegmentedControl, Side,
    SplitOptions, SurfaceInput, SurfaceView, TextField, Toggle,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::language::ShaderPreviewContribution;

/// Called from the preview's thread when it has something.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// How long typing rests before the shader compiles again (a debounce).
const PAUSE: Duration = Duration::from_millis(300);
/// The toolbar's right end kept clear of the view menu until its width
/// is known (D-1080).
const RESERVED: f32 = 190.0;
/// A chosen picture's longest side, at most (a larger one is scaled down).
const MAX_IMAGE: u32 = 4096;
/// The pictures a texture can take.
const IMAGE_TYPES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// A picture read for a texture, off the UI thread: the texture's name,
/// and the picture with its file's name, or why it couldn't be read.
type Decoded = (String, Result<(Image, String), String>);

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
    /// The switches turned on, and whether that changed (compile again).
    defines: Vec<String>,
    defines_changed: bool,
    /// A texture whose picture is to be chosen.
    choose: Option<String>,
    /// Each texture's chosen picture: its file's name, or why it couldn't
    /// be read (none: the sample).
    images: HashMap<String, Result<String, String>>,
}

pub struct ShaderPane {
    prepare: crate::language::ShaderPreviewContribution,
    /// The toolbar, and what its right end keeps clear (D-1080).
    bar: WidgetId,
    reserved: f32,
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
    /// The rows built, for these.
    rows_key: Option<RowsKey>,
    /// Pictures read on a thread, waiting to go to the preview.
    decoded: Arc<std::sync::Mutex<Vec<Decoded>>>,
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
        // The toolbar: a weighted row (D-1080), whose controls are shown
        // whole or dropped, the mesh's first, never under the view menu
        // floating at the tab's top right; its padding keeps the menu's
        // width clear (`reserve_right`).
        let mut row = Panel::weighted_row(8.0);
        row.style.flex_grow = 0.0;
        row.style.flex_shrink = 0.0;
        row.style.padding = oxide_ui::kit::taffy::Rect {
            left: pad(10.0),
            right: pad(RESERVED),
            top: pad(5.0),
            bottom: pad(5.0),
        };
        row.style.min_size.height = LengthPercentageAuto::length(36.0);
        let bar = tree.add_child(pane, row);
        // The segmented control fills its holder: 210 px of it.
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
        tree.set_drop_weight(seg, Some(1));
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
        tree.set_drop_weight(play, Some(2));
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
            Button::new("Reset")
                .size(ButtonSize::Compact)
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
            bar,
            reserved: RESERVED,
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
            rows_key: None,
            decoded: Arc::default(),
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
        if self.preview.as_ref().is_some_and(ShaderPreview::has_events)
            || !self.decoded.lock().unwrap().is_empty()
        {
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
    /// Keep the toolbar's right `px` clear: the view menu floating over
    /// it (D-1080). Its controls past that are dropped, never overlapped.
    pub fn reserve_right(&mut self, tree: &mut WidgetTree, px: f32) {
        let px = px.ceil();
        if px == self.reserved {
            return;
        }
        if let Some(p) = tree.get_mut_quiet::<Panel>(self.bar) {
            p.style.padding.right = LengthPercentage::length(px);
            self.reserved = px;
            tree.set_needs_layout();
        }
    }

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
                let defines = self.input.borrow().defines.clone();
                match (self.prepare.prepare)(path, &text, &defines) {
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
        if std::mem::take(&mut self.input.borrow_mut().defines_changed) {
            self.edited = Some(now - PAUSE);
            tree.invalidate(Rect::new(0.0, 0.0, 1.0, 1.0));
        }
        self.choose_image(tree, wake);
        // Pictures read: to the preview, and their rows.
        let decoded = std::mem::take(&mut *self.decoded.lock().unwrap());
        if !decoded.is_empty() {
            for (name, result) in decoded {
                let shown = match result {
                    Ok((image, file)) => {
                        if let Some(p) = &self.preview {
                            p.set_image(name.clone(), Some(image));
                        }
                        Ok(file)
                    }
                    Err(e) => Err(e),
                };
                self.input.borrow_mut().images.insert(name, shown);
            }
            self.last = None;
            self.rebuild_rows(tree);
        }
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
                scale,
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
            if let Some(p) = &self.preview {
                for name in i.images.keys() {
                    p.set_image(name.clone(), None);
                }
            }
            i.images.clear();
            if !i.defines.is_empty() {
                i.defines.clear();
                i.defines_changed = true;
            }
        }
        drop(i);
        if reset {
            self.rows_key = None;
            self.last = None;
            self.rebuild_rows(tree);
        }
    }

    /// Choose Image… asked for: the system's open panel, its picture read
    /// on a thread (scaled to `MAX_IMAGE` at most), then handed over by
    /// `decoded` and a wake.
    fn choose_image(&mut self, tree: &mut WidgetTree, wake: &Wake) {
        let Some(name) = self.input.borrow_mut().choose.take() else {
            return;
        };
        let Some(window) = tree.native_window() else {
            return;
        };
        let decoded = self.decoded.clone();
        let wake = wake.clone();
        oxide_ui::choose_files(window, "Choose", &IMAGE_TYPES, move |files| {
            let Some(path) = files.into_iter().next() else {
                return;
            };
            std::thread::spawn(move || {
                let result = read_image(&path);
                decoded.lock().unwrap().push((name, result));
                wake();
            });
        });
    }

    /// A row per user uniform, texture and switch, when they (or the
    /// pictures chosen) changed.
    fn rebuild_rows(&mut self, tree: &mut WidgetTree) {
        let Some(program) = &self.program else {
            return;
        };
        let mut textures: Vec<String> = Vec::new();
        // (A nameless one fills a slot the shader skips: no row.)
        for t in &program.textures {
            if !t.name.is_empty() && !textures.contains(&t.name) {
                textures.push(t.name.clone());
            }
        }
        let i = self.input.borrow();
        let key = RowsKey {
            fields: program
                .user_fields()
                .map(|(_, f)| (f.name.clone(), f.kind))
                .collect(),
            textures,
            defines: program.defines.clone(),
            images: i.images.clone().into_iter().collect(),
            on: i.defines.clone(),
        };
        drop(i);
        if self.rows_key.as_ref() == Some(&key) {
            return;
        }
        for c in tree.children(self.rows).to_vec() {
            tree.remove(c);
        }
        if key.fields.is_empty() && key.textures.is_empty() && key.defines.is_empty() {
            tree.add_child(
                self.rows,
                Label::new(
                    "Only uniforms the preview fills in (time, resolution, mouse, matrices).",
                )
                .color(theme::TEXT_MUTED),
            );
        }
        for (name, kind) in &key.fields {
            row(tree, self.rows, &self.input, name, *kind);
        }
        for name in &key.textures {
            let shown = self.input.borrow().images.get(name).cloned();
            texture_row(tree, self.rows, &self.input, name, shown);
        }
        for name in &key.defines {
            let on = key.on.contains(name);
            switch_row(tree, self.rows, &self.input, name, on);
        }
        self.rows_key = Some(key);
        tree.set_needs_layout();
    }
}

/// What the Uniforms panel's rows show: built again when it changes.
#[derive(Clone, Debug, PartialEq)]
struct RowsKey {
    fields: Vec<(String, FieldKind)>,
    textures: Vec<String>,
    defines: Vec<String>,
    images: std::collections::BTreeMap<String, Result<String, String>>,
    on: Vec<String>,
}

/// A picture file as a texture's image: straight RGBA, its longest side
/// `MAX_IMAGE` at most; and its file's name.
fn read_image(path: &Path) -> Result<(Image, String), String> {
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let img = image::open(path).map_err(|e| format!("{file}: {e}"))?;
    let img = if img.width().max(img.height()) > MAX_IMAGE {
        img.thumbnail(MAX_IMAGE, MAX_IMAGE)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Ok((
        Image {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw().into(),
        },
        file,
    ))
}

/// A row's frame: a row of its parts, at least a field's height.
fn row_panel(tree: &mut WidgetTree, rows: WidgetId, name: &str) -> WidgetId {
    let pad = LengthPercentage::length;
    tree.add_child(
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
    )
}

/// The name at a row's start, in its column.
fn name_label(name: &str) -> Label {
    Label::new(name).with_style(Style {
        flex_shrink: 0.0,
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::length(130.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    })
}

/// A texture's row: its name, its picture's (the sample until one's
/// chosen, or why the chosen one couldn't be read), and Choose Image….
fn texture_row(
    tree: &mut WidgetTree,
    rows: WidgetId,
    input: &Rc<RefCell<Input>>,
    name: &str,
    shown: Option<Result<String, String>>,
) {
    let r = row_panel(tree, rows, name);
    tree.add_child(r, name_label(name));
    let (text, colour) = match shown {
        None => ("Sample picture".to_string(), theme::TEXT_MUTED),
        Some(Ok(file)) => (file, theme::UI_TEXT),
        Some(Err(e)) => (e, theme::ERROR_TEXT),
    };
    tree.add_child(
        r,
        Label::new(text).color(colour).with_style(Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }),
    );
    let i = input.clone();
    let n = name.to_string();
    tree.add_child(
        r,
        Button::new("Choose Image…")
            .size(ButtonSize::Compact)
            .on_click(move |_| i.borrow_mut().choose = Some(n.clone())),
    );
}

/// A switch's row: a checkbox that defines it (`#define NAME 1`) and
/// compiles the shader again.
fn switch_row(
    tree: &mut WidgetTree,
    rows: WidgetId,
    input: &Rc<RefCell<Input>>,
    name: &str,
    on: bool,
) {
    let r = row_panel(tree, rows, name);
    tree.add_child(r, name_label(name));
    let i = input.clone();
    let n = name.to_string();
    tree.add_child(
        r,
        Toggle::new(format!("#define {name}"), on).on_change(move |_, on| {
            let mut i = i.borrow_mut();
            i.defines.retain(|d| *d != n);
            if on {
                i.defines.push(n.clone());
            }
            i.defines_changed = true;
        }),
    );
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

/// A uniform's row: its name, a swatch for a colour, and a field and a
/// drag handle per number (a matrix: its name and "the identity").
fn row(
    tree: &mut WidgetTree,
    rows: WidgetId,
    input: &Rc<RefCell<Input>>,
    name: &str,
    kind: FieldKind,
) {
    let r = row_panel(tree, rows, name);
    tree.add_child(r, name_label(name));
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
    // A colour: a well that opens the colour picker (D-563); it and the
    // numbers keep each other in step.
    let fields: Rc<RefCell<Vec<WidgetId>>> = Rc::default();
    let swatch = is_colour(name, kind).then(|| {
        let i = input.clone();
        let n = name.to_string();
        let f = fields.clone();
        let c = |k: usize| values.get(k).copied().unwrap_or(1.0);
        let start = oxide_ui::color::Rgba::new(c(0), c(1), c(2), c(3));
        tree.add_child(
            r,
            ColorWell::new(start)
                .labeled(name)
                .on_change(move |cx, col| {
                    let numbers = [col.r, col.g, col.b, col.a];
                    {
                        let mut i = i.borrow_mut();
                        if let Some(vs) = i.values.get_mut(&n) {
                            for (x, v) in vs.iter_mut().zip(numbers) {
                                *x = v;
                            }
                        }
                        i.changed = true;
                    }
                    for (id, v) in f.borrow().iter().zip(numbers) {
                        if let Some(t) = cx.widget_mut::<TextField>(*id) {
                            t.show_number(v);
                        }
                    }
                }),
        )
    });
    let integer = matches!(
        kind,
        FieldKind::Scalar(Scalar::I32 | Scalar::U32)
            | FieldKind::Vector(_, Scalar::I32 | Scalar::U32)
    );
    let unsigned = matches!(
        kind,
        FieldKind::Scalar(Scalar::U32) | FieldKind::Vector(_, Scalar::U32)
    );
    for (c, v) in values.iter().enumerate().take(kind.components()) {
        let i = input.clone();
        let n = name.to_string();
        // A number field (D-561): type, click its stepper, or drag it.
        let mut field = TextField::number(*v, if integer { 1.0 } else { 0.1 })
            .small()
            .width(76.0);
        if integer {
            field = field.integer();
        }
        if unsigned {
            field = field.range(0.0, f32::INFINITY);
        }
        if is_colour(name, kind) {
            field = field.range(0.0, 1.0);
        }
        let id = tree.add_child(
            r,
            field.on_change(move |cx, text| {
                if let Ok(v) = text.trim().parse::<f32>() {
                    let mut i = i.borrow_mut();
                    if let Some(vs) = i.values.get_mut(&n)
                        && let Some(x) = vs.get_mut(c)
                    {
                        *x = v;
                    }
                    i.changed = true;
                    let now = i.values.get(&n).cloned().unwrap_or_default();
                    drop(i);
                    if let Some(s) = swatch
                        && let Some(w) = cx.widget_mut::<ColorWell>(s)
                    {
                        let g = |k: usize| now.get(k).copied().unwrap_or(1.0);
                        w.set_color(oxide_ui::color::Rgba::new(g(0), g(1), g(2), g(3)));
                    }
                }
            }),
        );
        fields.borrow_mut().push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_colours() {
        assert!(is_colour("tint", FieldKind::Vector(3, Scalar::F32)));
        assert!(is_colour("baseColor", FieldKind::Vector(4, Scalar::F32)));
        assert!(!is_colour("light", FieldKind::Vector(3, Scalar::F32)));
        assert!(!is_colour("tint", FieldKind::Scalar(Scalar::F32)));
    }

    /// A number field's stepper changes its uniform (D-561).
    #[test]
    fn a_number_field_sets_its_uniform() {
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
        let field = tree.children(r)[1];
        let f = tree.frame(field);
        let up = (f.x + f.w - 9.0, f.y + 4.0);
        tree.mouse_down(up, winit::event::MouseButton::Left, 1);
        tree.mouse_up(up, winit::event::MouseButton::Left);
        let v = input.borrow().values["speed"][0];
        assert!((v - 1.1).abs() < 1e-4, "{v}");
        assert_eq!(
            tree.get_mut_quiet::<TextField>(field).unwrap().text(),
            "1.1"
        );
    }

    /// A chosen picture is read as straight RGBA with its file's name; a
    /// large one is scaled to `MAX_IMAGE`; one that isn't a picture says
    /// why.
    #[test]
    fn pictures_are_read_for_textures() {
        let dir = std::env::temp_dir().join(format!("oxide-shader-pic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let small = dir.join("small.png");
        image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]))
            .save(&small)
            .unwrap();
        let (img, name) = read_image(&small).unwrap();
        assert_eq!((img.width, img.height, name.as_str()), (3, 2, "small.png"));
        assert_eq!(&img.rgba[..4], &[10, 20, 30, 255]);
        let big = dir.join("big.png");
        image::RgbaImage::new(MAX_IMAGE * 2, 4).save(&big).unwrap();
        let (img, _) = read_image(&big).unwrap();
        assert_eq!(img.width, MAX_IMAGE);
        let bad = dir.join("bad.png");
        std::fs::write(&bad, b"not a picture").unwrap();
        assert!(read_image(&bad).unwrap_err().starts_with("bad.png: "));
        std::fs::remove_dir_all(&dir).ok();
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
