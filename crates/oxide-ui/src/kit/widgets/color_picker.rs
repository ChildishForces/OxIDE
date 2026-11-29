//! A colour picker (D-563) and the colour well that opens one.
//!
//! - **The picker** (`ColorPicker::build`): a square of saturation (across)
//!   and brightness (down) at the hue, the hue strip, the alpha strip over
//!   a checkerboard, then the colour written in a format chosen from a
//!   menu: HEX (with alpha, `#rrggbbaa`), RGB, HSL, OKLCH or Oklab, each
//!   number a number field (D-561) with alpha last. Dragging, stepping or
//!   typing anywhere updates the rest; `on_change` gets the colour.
//! - **The colour well** (`ColorWell`): a swatch showing a colour (over a
//!   checkerboard, for its alpha); a click opens the picker below it in a
//!   popup.
//!
//! The square and the strips are small images made on the CPU and shown as
//! surfaces (the renderer's own primitive for pictures), made again only
//! when what they show changes (the hue, or the colour for the alpha
//! strip).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::{Color, Frame, Quad, Rect, Surface};
use taffy::{Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style};

use crate::color::{Format, Rgba};
use crate::kit::widgets::{Label, Panel, PopUpButton, TextField};
use crate::kit::{
    AccessCx, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree,
};
use crate::theme;

/// Called with the colour as it changes.
pub type OnColor = Box<dyn FnMut(&mut EventCx, Rgba)>;

const WIDTH: f32 = 280.0;
const SQUARE_H: f32 = 150.0;
const STRIP_H: f32 = 12.0;

/// The picker's state, shared by its parts.
struct State {
    color: Rgba,
    /// Hue, saturation and value, kept: a grey's hue isn't lost.
    hsv: (f32, f32, f32),
    format: Format,
    /// Each format's row, and its fields in order.
    rows: Vec<(Format, WidgetId, Vec<WidgetId>)>,
    parts: Vec<WidgetId>,
    /// Repainted when the colour changes (a well showing it).
    also: Vec<WidgetId>,
    on_change: Option<OnColor>,
}

type Shared = Rc<RefCell<State>>;

/// The picker.
pub struct ColorPicker;

impl ColorPicker {
    /// The picker in `parent`, at `color`; returns its holder.
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        color: Rgba,
        on_change: impl FnMut(&mut EventCx, Rgba) + 'static,
    ) -> WidgetId {
        Self::build_shared(tree, parent, color, Some(Box::new(on_change)), Vec::new())
    }

    fn build_shared(
        tree: &mut WidgetTree,
        parent: WidgetId,
        color: Rgba,
        on_change: Option<OnColor>,
        also: Vec<WidgetId>,
    ) -> WidgetId {
        let pad = LengthPercentage::length;
        let state: Shared = Rc::new(RefCell::new(State {
            color: color.clamped(),
            hsv: color.to_hsv(),
            format: Format::Hex,
            rows: Vec::new(),
            parts: Vec::new(),
            also,
            on_change,
        }));
        let holder = tree.add_child(
            parent,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                gap: taffy::Size {
                    width: pad(0.0),
                    height: pad(8.0),
                },
                size: taffy::Size {
                    width: Dimension::length(WIDTH),
                    height: Dimension::auto(),
                },
                ..Default::default()
            })
            .labeled("Colour picker"),
        );
        let square = tree.add_child(holder, Square::new(state.clone()));
        let hue = tree.add_child(holder, Strip::new(state.clone(), StripKind::Hue));
        let alpha = tree.add_child(holder, Strip::new(state.clone(), StripKind::Alpha));
        state.borrow_mut().parts = vec![square, hue, alpha];
        // The format menu, then each format's fields (one row shown).
        let s = state.clone();
        tree.add_child(
            holder,
            PopUpButton::new(
                Format::ALL.iter().map(|f| f.title().to_string()).collect(),
                0,
            )
            .small()
            .width(96.0)
            .on_change(move |cx, i| {
                let mut st = s.borrow_mut();
                st.format = Format::ALL[i];
                for (f, row, _) in &st.rows {
                    cx.set_hidden(*row, *f != st.format);
                }
                drop(st);
                show_fields(cx.tree, &s, None);
                cx.set_needs_layout();
            }),
        );
        for format in Format::ALL {
            let row = tree.add_child(
                holder,
                Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    gap: taffy::Size {
                        width: pad(6.0),
                        height: pad(0.0),
                    },
                    ..Default::default()
                }),
            );
            let mut fields = Vec::new();
            for (i, part) in parts(format).iter().enumerate() {
                let column = tree.add_child(
                    row,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        gap: taffy::Size {
                            width: pad(0.0),
                            height: pad(2.0),
                        },
                        ..Default::default()
                    }),
                );
                let s = state.clone();
                let field = match part.kind {
                    Part::Hex => TextField::new("#rrggbbaa").small().width(130.0),
                    Part::Number {
                        step,
                        min,
                        max,
                        integer,
                    } => {
                        let mut f = TextField::number(0.0, step)
                            .small()
                            .width(if format == Format::Hex { 130.0 } else { 64.0 })
                            .range(min, max);
                        if integer {
                            f = f.integer();
                        } else if part.label == "H°" {
                            f = f.decimals(1);
                        }
                        f
                    }
                };
                let id = tree.add_child(
                    column,
                    field.on_change(move |cx, _| typed(cx, &s, format, i)),
                );
                tree.add_child(
                    column,
                    Label::new(part.label).color(theme::TEXT_MUTED).size(10.0),
                );
                fields.push(id);
            }
            tree.set_hidden(row, format != Format::Hex);
            state.borrow_mut().rows.push((format, row, fields));
        }
        show_fields(tree, &state, None);
        holder
    }
}

/// What a format's field holds.
#[derive(Clone, Copy)]
enum Part {
    Hex,
    Number {
        step: f32,
        min: f32,
        max: f32,
        integer: bool,
    },
}

struct Field {
    label: &'static str,
    kind: Part,
}

const fn num(label: &'static str, step: f32, min: f32, max: f32, integer: bool) -> Field {
    Field {
        label,
        kind: Part::Number {
            step,
            min,
            max,
            integer,
        },
    }
}

const ALPHA: Field = num("A", 0.01, 0.0, 1.0, false);

/// A format's fields, alpha last.
fn parts(format: Format) -> Vec<Field> {
    match format {
        Format::Hex => vec![Field {
            label: "HEX (with alpha)",
            kind: Part::Hex,
        }],
        Format::Rgb => vec![
            num("R", 1.0, 0.0, 255.0, true),
            num("G", 1.0, 0.0, 255.0, true),
            num("B", 1.0, 0.0, 255.0, true),
            ALPHA,
        ],
        Format::Hsl => vec![
            num("H°", 1.0, 0.0, 360.0, true),
            num("S %", 1.0, 0.0, 100.0, true),
            num("L %", 1.0, 0.0, 100.0, true),
            ALPHA,
        ],
        Format::Oklch => vec![
            num("L", 0.01, 0.0, 1.0, false),
            num("C", 0.005, 0.0, 0.4, false),
            num("H°", 1.0, 0.0, 360.0, false),
            ALPHA,
        ],
        Format::Oklab => vec![
            num("L", 0.01, 0.0, 1.0, false),
            num("a", 0.005, -0.4, 0.4, false),
            num("b", 0.005, -0.4, 0.4, false),
            ALPHA,
        ],
    }
}

/// A colour's numbers in a format (hex is its text instead).
fn numbers(c: Rgba, format: Format) -> Vec<f32> {
    match format {
        Format::Hex => Vec::new(),
        Format::Rgb => vec![c.r * 255.0, c.g * 255.0, c.b * 255.0, c.a],
        Format::Hsl => {
            let (h, s, l) = c.to_hsl();
            vec![h, s * 100.0, l * 100.0, c.a]
        }
        Format::Oklch => {
            let (l, ch, h) = c.to_oklch();
            vec![l, ch, h, c.a]
        }
        Format::Oklab => {
            let (l, a, b) = c.to_oklab();
            vec![l, a, b, c.a]
        }
    }
}

/// The colour a format's numbers name.
fn from_numbers(n: &[f32], format: Format) -> Option<Rgba> {
    let g = |i: usize| n.get(i).copied();
    Some(match format {
        Format::Hex => return None,
        Format::Rgb => Rgba::new(g(0)? / 255.0, g(1)? / 255.0, g(2)? / 255.0, g(3)?),
        Format::Hsl => Rgba::from_hsl(g(0)?, g(1)? / 100.0, g(2)? / 100.0, g(3)?),
        Format::Oklch => Rgba::from_oklch(g(0)?, g(1)?, g(2)?, g(3)?),
        Format::Oklab => Rgba::from_oklab(g(0)?, g(1)?, g(2)?, g(3)?),
    })
}

/// The shown format's fields set to the colour, but for `except` (the row
/// being typed in).
fn show_fields(tree: &mut WidgetTree, state: &Shared, except: Option<Format>) {
    let st = state.borrow();
    let Some((format, _, fields)) = st.rows.iter().find(|(f, _, _)| *f == st.format) else {
        return;
    };
    if except == Some(*format) {
        return;
    }
    let c = st.color;
    let fields = fields.clone();
    let format = *format;
    drop(st);
    if format == Format::Hex {
        if let Some(f) = tree.get_mut::<TextField>(fields[0])
            && Rgba::from_hex(f.text()) != Some(c)
        {
            f.set_text(c.to_hex());
        }
        return;
    }
    for (id, v) in fields.iter().zip(numbers(c, format)) {
        if let Some(f) = tree.get_mut::<TextField>(*id) {
            f.show_number(v);
        }
    }
}

/// A field of `format`'s row was typed in or stepped.
fn typed(cx: &mut EventCx, state: &Shared, format: Format, _index: usize) {
    let fields = state
        .borrow()
        .rows
        .iter()
        .find(|(f, _, _)| *f == format)
        .map(|(_, _, f)| f.clone())
        .unwrap_or_default();
    let color = if format == Format::Hex {
        fields
            .first()
            .and_then(|id| cx.tree.get_mut_quiet::<TextField>(*id))
            .and_then(|f| Rgba::from_hex(f.text()))
    } else {
        let mut n = Vec::new();
        for id in &fields {
            if let Some(f) = cx.tree.get_mut_quiet::<TextField>(*id) {
                n.push(f.number_value());
            }
        }
        from_numbers(&n, format)
    };
    if let Some(c) = color {
        set_color(cx, state, c, None, Some(format));
    }
}

/// The colour is `c` (with `hsv` if the square or hue strip set it): the
/// parts repainted, the fields shown (but the row typed in), `on_change`
/// told.
fn set_color(
    cx: &mut EventCx,
    state: &Shared,
    c: Rgba,
    hsv: Option<(f32, f32, f32)>,
    typed: Option<Format>,
) {
    let c = c.clamped();
    let repaint = {
        let mut st = state.borrow_mut();
        st.color = c;
        st.hsv = hsv.unwrap_or_else(|| {
            let (h, s, v) = c.to_hsv();
            // A grey keeps the hue it had.
            if s < 1e-4 {
                (st.hsv.0, s, v)
            } else {
                (h, s, v)
            }
        });
        st.parts
            .iter()
            .chain(st.also.iter())
            .copied()
            .collect::<Vec<_>>()
    };
    for id in repaint {
        let f = cx.tree.frame(id);
        cx.tree
            .invalidate(Rect::new(f.x - 4.0, f.y - 4.0, f.w + 8.0, f.h + 8.0));
    }
    show_fields(cx.tree, state, typed);
    let cb = state.borrow_mut().on_change.take();
    if let Some(mut cb) = cb {
        cb(cx, c);
        state.borrow_mut().on_change = Some(cb);
    }
}

/// A small image as a surface's frame: `w`×`h`, each pixel from `f`.
fn frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Frame {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&f(x, y));
        }
    }
    Frame {
        width: w,
        height: h,
        pixels: px.into(),
        dirty: None,
    }
}

fn bytes(c: Rgba) -> [u8; 4] {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [b(c.r), b(c.g), b(c.b), b(c.a)]
}

/// A round marker: a white ring with a dark edge, the colour inside.
fn marker(cx: &mut DrawCx, at: (f32, f32), size: f32, fill: Color) {
    let r = Rect::new(at.0 - size / 2.0, at.1 - size / 2.0, size, size);
    cx.scene
        .quad(Quad::fill(r, Color::rgba(0.0, 0.0, 0.0, 0.5)).rounded(size / 2.0));
    let i = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
    cx.scene.quad(
        Quad::fill(i, fill)
            .rounded(i.w / 2.0)
            .border(2.0, Color::rgba(1.0, 1.0, 1.0, 1.0)),
    );
}

/// The square: saturation across, brightness down, at the hue.
struct Square {
    state: Shared,
    surface: Surface,
    made: Option<f32>,
    dragging: bool,
}

impl Square {
    fn new(state: Shared) -> Self {
        Self {
            state,
            surface: Surface::new(),
            made: None,
            dragging: false,
        }
    }

    fn pick(&self, cx: &mut EventCx, pos: (f32, f32)) {
        let b = cx.bounds();
        let s = ((pos.0 - b.x) / b.w).clamp(0.0, 1.0);
        let v = 1.0 - ((pos.1 - b.y) / b.h).clamp(0.0, 1.0);
        let (h, a) = {
            let st = self.state.borrow();
            (st.hsv.0, st.color.a)
        };
        set_color(
            cx,
            &self.state,
            Rgba::from_hsv(h, s, v, a),
            Some((h, s, v)),
            None,
        );
    }
}

impl Widget for Square {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(SQUARE_H),
            },
            ..Default::default()
        }
    }

    fn overdraw(&self) -> f32 {
        7.0
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let (h, s, v) = self.state.borrow().hsv;
        if self.made != Some(h) {
            self.surface.set_frame(frame(64, 64, |x, y| {
                bytes(Rgba::from_hsv(
                    h,
                    x as f32 / 63.0,
                    1.0 - y as f32 / 63.0,
                    1.0,
                ))
            }));
            self.made = Some(h);
        }
        cx.scene.surface(self.surface.id(), b, 1.0, 4.0);
        // Its marker over it: a surface draws over its layer's quads.
        cx.scene.push_layer();
        let c = Rgba::from_hsv(h, s, v, 1.0);
        marker(
            cx,
            (b.x + s * b.w, b.y + (1.0 - v) * b.h),
            14.0,
            Color::rgba(c.r, c.g, c.b, 1.0),
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                self.dragging = true;
                self.pick(cx, *pos);
                true
            }
            Event::MouseDragged { pos } if self.dragging => {
                self.pick(cx, *pos);
                true
            }
            Event::MouseUp { .. } => {
                self.dragging = false;
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ColorWell);
        cx.node.set_label("Saturation and brightness");
        cx.node.set_value(self.state.borrow().color.to_hex());
    }

    crate::impl_as_any!();
}

#[derive(Clone, Copy, PartialEq)]
enum StripKind {
    Hue,
    Alpha,
}

/// The hue strip, or the alpha strip (the colour from clear to opaque over
/// a checkerboard).
struct Strip {
    state: Shared,
    kind: StripKind,
    surface: Surface,
    /// What it was made for: its size in device px and (alpha) the colour.
    made: Option<(u32, u32, [u8; 4])>,
    dragging: bool,
}

impl Strip {
    fn new(state: Shared, kind: StripKind) -> Self {
        Self {
            state,
            kind,
            surface: Surface::new(),
            made: None,
            dragging: false,
        }
    }

    fn pick(&self, cx: &mut EventCx, pos: (f32, f32)) {
        let b = cx.bounds();
        let t = ((pos.0 - b.x - STRIP_H / 2.0) / (b.w - STRIP_H)).clamp(0.0, 1.0);
        let (c, (h, s, v)) = {
            let st = self.state.borrow();
            (st.color, st.hsv)
        };
        match self.kind {
            StripKind::Hue => {
                let h = t * 360.0;
                set_color(
                    cx,
                    &self.state,
                    Rgba::from_hsv(h, s, v, c.a),
                    Some((h, s, v)),
                    None,
                );
            }
            StripKind::Alpha => {
                set_color(cx, &self.state, Rgba { a: t, ..c }, Some((h, s, v)), None);
            }
        }
    }
}

impl Widget for Strip {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(STRIP_H),
            },
            ..Default::default()
        }
    }

    fn overdraw(&self) -> f32 {
        3.0
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let (c, h) = {
            let st = self.state.borrow();
            (st.color, st.hsv.0)
        };
        let (w, hgt) = (
            (b.w * s).round().max(1.0) as u32,
            (b.h * s).round().max(1.0) as u32,
        );
        let key = (
            w,
            hgt,
            if self.kind == StripKind::Alpha {
                bytes(c)
            } else {
                [0; 4]
            },
        );
        if self.made != Some(key) {
            let f = match self.kind {
                StripKind::Hue => frame(w, 1, |x, _| {
                    bytes(Rgba::from_hsv(
                        x as f32 / (w - 1).max(1) as f32 * 360.0,
                        1.0,
                        1.0,
                        1.0,
                    ))
                }),
                StripKind::Alpha => {
                    let (light, dark) = (theme::CHECKER_LIGHT.get(), theme::CHECKER_DARK.get());
                    let cell = (4.0 * s).round().max(1.0) as u32;
                    frame(w, hgt, |x, y| {
                        let t = x as f32 / (w - 1).max(1) as f32;
                        let bg = if (x / cell + y / cell).is_multiple_of(2) {
                            light
                        } else {
                            dark
                        };
                        let mix = |a: f32, b: f32| a * t + b * (1.0 - t);
                        bytes(Rgba::new(
                            mix(c.r, bg.r),
                            mix(c.g, bg.g),
                            mix(c.b, bg.b),
                            1.0,
                        ))
                    })
                }
            };
            self.surface.set_frame(f);
            self.made = Some(key);
        }
        cx.scene.surface(self.surface.id(), b, 1.0, STRIP_H / 2.0);
        cx.scene.push_layer();
        let t = match self.kind {
            StripKind::Hue => h / 360.0,
            StripKind::Alpha => c.a,
        };
        let fill = match self.kind {
            StripKind::Hue => {
                let x = Rgba::from_hsv(h, 1.0, 1.0, 1.0);
                Color::rgba(x.r, x.g, x.b, 1.0)
            }
            StripKind::Alpha => Color::rgba(c.r, c.g, c.b, 1.0),
        };
        marker(
            cx,
            (b.x + STRIP_H / 2.0 + t * (b.w - STRIP_H), b.y + b.h / 2.0),
            STRIP_H + 4.0,
            fill,
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                self.dragging = true;
                self.pick(cx, *pos);
                true
            }
            Event::MouseDragged { pos } if self.dragging => {
                self.pick(cx, *pos);
                true
            }
            Event::MouseUp { .. } => {
                self.dragging = false;
                true
            }
            _ => false,
        }
    }

    fn theme_changed(&mut self) {
        self.made = None;
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        let st = self.state.borrow();
        cx.node.set_role(accesskit::Role::Slider);
        match self.kind {
            StripKind::Hue => {
                cx.node.set_label("Hue");
                cx.node.set_numeric_value(st.hsv.0 as f64);
                cx.node.set_max_numeric_value(360.0);
            }
            StripKind::Alpha => {
                cx.node.set_label("Opacity");
                cx.node.set_numeric_value(st.color.a as f64);
                cx.node.set_max_numeric_value(1.0);
            }
        }
        cx.node.set_min_numeric_value(0.0);
    }

    crate::impl_as_any!();
}

/// A swatch showing a colour; a click opens the picker below it.
pub struct ColorWell {
    color: Rc<Cell<Rgba>>,
    size: f32,
    label: String,
    on_change: Rc<RefCell<Option<OnColor>>>,
    open: Option<WidgetId>,
}

impl ColorWell {
    pub fn new(color: Rgba) -> Self {
        Self {
            color: Rc::new(Cell::new(color.clamped())),
            size: 20.0,
            label: "Colour".into(),
            on_change: Rc::default(),
            open: None,
        }
    }

    /// Its side (20 px by default).
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn on_change(self, f: impl FnMut(&mut EventCx, Rgba) + 'static) -> Self {
        *self.on_change.borrow_mut() = Some(Box::new(f));
        self
    }

    pub fn color(&self) -> Rgba {
        self.color.get()
    }

    /// Show `c` (through `tree.get_mut`), without calling `on_change`.
    pub fn set_color(&mut self, c: Rgba) {
        self.color.set(c.clamped());
    }
}

impl Widget for ColorWell {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::length(self.size),
                height: Dimension::length(self.size),
            },
            margin: taffy::Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(4.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let c = self.color.get();
        if c.a < 1.0 {
            // A checkerboard under it, in quarters.
            let (light, dark) = (theme::CHECKER_LIGHT.get(), theme::CHECKER_DARK.get());
            cx.scene.quad(Quad::fill(b, light).rounded(4.0));
            let (hw, hh) = (b.w / 2.0, b.h / 2.0);
            cx.scene
                .quad(Quad::fill(Rect::new(b.x + hw, b.y, hw, hh), dark));
            cx.scene
                .quad(Quad::fill(Rect::new(b.x, b.y + hh, hw, hh), dark));
        }
        cx.scene.quad(
            Quad::fill(b, Color::rgba(c.r, c.g, c.b, c.a))
                .rounded(4.0)
                .border(1.0, theme::BORDER.get()),
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                if let Some(open) = self.open.take()
                    && cx.is_overlay(open)
                {
                    cx.close_overlay(open);
                    return true;
                }
                let pad = LengthPercentage::length;
                let overlay = cx.show_overlay(
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        padding: taffy::Rect {
                            left: pad(12.0),
                            right: pad(12.0),
                            top: pad(12.0),
                            bottom: pad(12.0),
                        },
                        ..Default::default()
                    })
                    .background(theme::POPUP)
                    .border(1.0, theme::POPUP_BORDER)
                    .rounded(8.0)
                    .labeled(format!("{} picker", self.label)),
                    cx.bounds(),
                    OverlayOptions {
                        placement: Placement::Below,
                        gap: 4.0,
                        ..Default::default()
                    },
                );
                let (color, cb, me) = (self.color.clone(), self.on_change.clone(), cx.id());
                ColorPicker::build_shared(
                    cx.tree,
                    overlay,
                    self.color.get(),
                    Some(Box::new(move |cx, c| {
                        color.set(c);
                        if let Some(f) = cb.borrow_mut().as_mut() {
                            f(cx, c);
                        }
                    })),
                    vec![me],
                );
                self.open = Some(overlay);
                true
            }
            _ => false,
        }
    }

    fn overlay_closed(&mut self, overlay: WidgetId) {
        if self.open == Some(overlay) {
            self.open = None;
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ColorWell);
        cx.node.set_label(self.label.as_str());
        cx.node.set_value(self.color.get().to_hex());
        cx.node.add_action(accesskit::Action::Click);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree_with_picker(seen: Rc<Cell<Option<Rgba>>>) -> (WidgetTree, WidgetId) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let picker = ColorPicker::build(
            &mut tree,
            root,
            Rgba::new(1.0, 0.0, 0.0, 1.0),
            move |_, c| {
                seen.set(Some(c));
            },
        );
        tree.layout((400.0, 500.0), 1.0, &mut oxide_render::TextSystem::new());
        (tree, picker)
    }

    /// The square picks saturation and brightness at the hue; the hex
    /// field follows; typing a hex sets the colour.
    #[test]
    fn the_square_strips_and_fields_agree() {
        let seen = Rc::new(Cell::new(None));
        let (mut tree, picker) = tree_with_picker(seen.clone());
        let kids = tree.children(picker).to_vec();
        let (square, hue, alpha) = (kids[0], kids[1], kids[2]);
        // Bottom left of the square: black.
        let f = tree.frame(square);
        let at = (f.x + 0.1, f.y + f.h - 0.1);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        tree.mouse_up(at, winit::event::MouseButton::Left);
        let c = seen.get().unwrap();
        assert!(c.r < 0.01 && c.g < 0.01 && c.b < 0.01, "{c:?}");
        // Top right: the hue at full: red.
        let at = (f.x + f.w - 0.01, f.y + 0.01);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        tree.mouse_up(at, winit::event::MouseButton::Left);
        assert_eq!(seen.get().unwrap().to_hex(), "#ff0000");
        // The hue strip a third of the way: green.
        let f = tree.frame(hue);
        let x = f.x + STRIP_H / 2.0 + (f.w - STRIP_H) / 3.0;
        tree.mouse_down((x, f.y + 6.0), winit::event::MouseButton::Left, 1);
        tree.mouse_up((x, f.y + 6.0), winit::event::MouseButton::Left);
        assert_eq!(seen.get().unwrap().to_hex(), "#00ff00");
        // The alpha strip halfway.
        let f = tree.frame(alpha);
        let x = f.x + f.w / 2.0;
        tree.mouse_down((x, f.y + 6.0), winit::event::MouseButton::Left, 1);
        tree.mouse_up((x, f.y + 6.0), winit::event::MouseButton::Left);
        assert_eq!(seen.get().unwrap().to_hex(), "#00ff0080");
        // The hex field shows it.
        let hex_row = kids[4];
        let field = tree.children(tree.children(hex_row)[0])[0];
        assert_eq!(
            tree.get_mut_quiet::<TextField>(field).unwrap().text(),
            "#00ff0080"
        );
    }

    #[test]
    fn formats_round_trip_through_their_numbers() {
        let c = Rgba::from_hex("#3771e1cc").unwrap();
        for f in [Format::Rgb, Format::Hsl, Format::Oklch, Format::Oklab] {
            let back = from_numbers(&numbers(c, f), f).unwrap();
            assert_eq!(back.to_hex(), "#3771e1cc", "{f:?}");
        }
    }
}
