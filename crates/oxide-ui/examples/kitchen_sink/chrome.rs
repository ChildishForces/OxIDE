//! The style guide's own chrome: layout helpers, and the few widgets only
//! the guide needs (wrapping prose, the sidebar's items, the playground's
//! dotted stage). They draw with theme tokens like any other widget, so
//! a theme switch reaches them.

use std::ops::Range;

use oxide_render::{Color, Icon, Quad, Rect as Area, ShapedLine, SpanStyle};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, FlexWrap, JustifyContent, LengthPercentage,
    LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Label, Panel, ui_style};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme::{self, Paint};
use winit::window::CursorIcon;

// ── Layout helpers ─────────────────────────────────────────────────────

pub fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

pub fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Rect<LengthPercentage> {
    Rect {
        left: px(left),
        right: px(right),
        top: px(top),
        bottom: px(bottom),
    }
}

pub fn gap(v: f32) -> Size<LengthPercentage> {
    Size {
        width: px(v),
        height: px(v),
    }
}

/// No least size: lets a flex child shrink below its content.
pub fn shrinkable() -> Size<LengthPercentageAuto> {
    Size {
        width: LengthPercentageAuto::length(0.0),
        height: LengthPercentageAuto::length(0.0),
    }
}

pub fn column(g: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: gap(g),
        ..Default::default()
    }
}

/// A wrapping row, its items centred across it.
pub fn row(g: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        flex_wrap: FlexWrap::Wrap,
        align_items: AlignItems::CENTER,
        gap: gap(g),
        ..Default::default()
    }
}

pub fn sized(w: f32, h: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::length(h),
        },
        ..Default::default()
    }
}

/// A wrapping row of cards, each as tall as the tallest in its line.
pub fn grid(g: f32) -> Style {
    Style {
        align_items: AlignItems::STRETCH,
        ..row(g)
    }
}

/// A fixed width, as tall as its content.
pub fn wide(w: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

/// A 1 px rule across its parent (a panel, so it follows the theme).
pub fn rule(tree: &mut WidgetTree, parent: WidgetId) {
    tree.add_child(
        parent,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::auto(),
                height: Dimension::length(1.0),
            },
            ..Default::default()
        })
        .background(theme::SEPARATOR),
    );
}

/// A card: the guide's container for an example or a note.
pub fn card(style: Style) -> Panel {
    Panel::new(style)
        .background(theme::CARD)
        .border(1.0, theme::BORDER_STRONG)
        .rounded(10.0)
}

/// A section of a page: a heading, an optional line under it, and a body
/// (a column) for what follows.
pub fn heading(
    tree: &mut WidgetTree,
    parent: WidgetId,
    title: &str,
    note: Option<&str>,
) -> WidgetId {
    let s = tree.add_child(parent, Panel::new(column(14.0)));
    let head = tree.add_child(s, Panel::new(column(4.0)));
    tree.add_child(head, Label::new(title).size(17.0).bold());
    if let Some(note) = note {
        tree.add_child(
            head,
            Prose::new(note).size(13.0).color(theme::UI_TEXT_SECONDARY),
        );
    }
    s
}

/// A small caps-like caption: a group's name over its items.
pub fn eyebrow(text: &str) -> Label {
    Label::new(text.to_uppercase())
        .size(10.5)
        .bold()
        .color(theme::UI_TEXT_MUTED)
}

/// A chip: short text on a raised fill (a type's path, a decision).
pub fn chip(tree: &mut WidgetTree, parent: WidgetId, text: &str, mono: bool) -> WidgetId {
    let mut s = row(0.0);
    s.flex_shrink = 0.0;
    s.padding = pad(3.0, 8.0, 3.0, 8.0);
    let c = tree.add_child(parent, Panel::new(s).background(theme::FILL).rounded(5.0));
    let mut label = Label::new(text).size(11.5).color(theme::UI_TEXT_LABEL);
    if mono {
        let mut st = ui_style(11.5);
        st.family = theme::MONO_FONT.into();
        label = label.text_style(st);
    }
    tree.add_child(c, label);
    c
}

// ── Prose: text that wraps ─────────────────────────────────────────────

/// A paragraph that wraps to the width it's given (up to `max`), with
/// `code` in backticks set in the monospace font.
pub struct Prose {
    text: String,
    spans: Vec<(Range<usize>, bool)>,
    size: f32,
    weight: f32,
    color: Paint,
    max: f32,
    /// Shaped at a width, a scale and a colour.
    shaped: Option<(f32, f32, Color, ShapedLine)>,
}

impl Prose {
    pub fn new(text: &str) -> Self {
        // Backticks mark code: drop them, remember the ranges.
        let mut plain = String::with_capacity(text.len());
        let mut spans = Vec::new();
        let mut code = false;
        let mut start = 0;
        for part in text.split('`') {
            if !part.is_empty() {
                start = plain.len();
                plain.push_str(part);
                spans.push((start..plain.len(), code));
            }
            code = !code;
        }
        let _ = start;
        Self {
            text: plain,
            spans,
            size: 13.0,
            weight: 400.0,
            color: theme::UI_TEXT.into(),
            max: f32::INFINITY,
            shaped: None,
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, c: impl Into<Paint>) -> Self {
        self.color = c.into();
        self
    }

    /// The widest it wraps at, however much room it has (a readable
    /// measure for long text).
    pub fn max_width(mut self, w: f32) -> Self {
        self.max = w;
        self
    }

    fn shape(
        &mut self,
        text: &mut oxide_render::TextSystem,
        width: f32,
        scale: f32,
    ) -> &ShapedLine {
        let color = self.color.get();
        let stale = self
            .shaped
            .as_ref()
            .is_none_or(|(w, s, c, _)| *w != width || *s != scale || *c != color);
        if stale {
            let mut style = ui_style(self.size);
            style.weight = self.weight;
            style.line_height = 1.45;
            let code = theme::LINK_BRIGHT.get();
            let spans: Vec<(Range<usize>, SpanStyle)> = self
                .spans
                .iter()
                .map(|(r, is_code)| {
                    (
                        r.clone(),
                        if *is_code {
                            SpanStyle {
                                color: code,
                                family: Some(theme::MONO_FONT),
                                ..Default::default()
                            }
                        } else {
                            color.into()
                        },
                    )
                })
                .collect();
            let line = text.shape_block(&self.text, &spans, color, &style, scale, width);
            self.shaped = Some((width, scale, color, line));
        }
        &self.shaped.as_ref().unwrap().3
    }
}

impl Widget for Prose {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 1.0,
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let w = width.unwrap_or(self.max).min(self.max).max(40.0);
        let s = cx.scale;
        let line = self.shape(cx.text, w, s);
        ((line.width / s).ceil().min(w), line.height / s)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        // Wrapped at the width laid out (a hair over, so a measured line
        // that just fitted still does).
        let w = (b.w + 0.5).min(self.max);
        let s = cx.scale;
        let line = self.shape(cx.text, w, s).clone();
        cx.text
            .paint_line(cx.scene, &line, (b.x, (b.y * s).round() / s));
    }

    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Paragraph);
        cx.node.set_value(self.text.as_str());
    }

    oxide_ui::impl_as_any!();
}

// ── The sidebar's items ────────────────────────────────────────────────

type Click = Box<dyn FnMut(&mut EventCx)>;

pub const NAV_ROW: f32 = 28.0;

/// A page in the sidebar: an icon and a title; a fill when hovered and a
/// stronger one when it's the page shown.
pub struct NavItem {
    title: String,
    icon: &'static Icon,
    selected: bool,
    hover: bool,
    on_click: Click,
    shaped: Option<(f32, Color, ShapedLine)>,
}

impl NavItem {
    pub fn new(
        title: &str,
        icon: &'static Icon,
        on_click: impl FnMut(&mut EventCx) + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            icon,
            selected: false,
            hover: false,
            on_click: Box::new(on_click),
            shaped: None,
        }
    }

    pub fn set_selected(&mut self, on: bool) -> bool {
        let changed = self.selected != on;
        self.selected = on;
        changed
    }
}

impl Widget for NavItem {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::auto(),
                height: Dimension::length(NAV_ROW),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, NAV_ROW)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.selected {
            cx.scene
                .quad(Quad::fill(b, theme::LIST_SELECTION.get()).rounded(6.0));
        } else if self.hover {
            cx.scene
                .quad(Quad::fill(b, theme::HOVER_STRONG.get()).rounded(6.0));
        }
        cx.text.paint_icon(
            cx.scene,
            self.icon,
            (b.x + 8.0, b.y + (b.h - 16.0) / 2.0),
            16.0,
            1.0,
        );
        let color = theme::UI_TEXT.get();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(sc, c, _)| *sc != s || *c != color)
        {
            let mut st = ui_style(13.0);
            if self.selected {
                st.weight = 500.0;
            }
            let line = cx.text.shape_line(&self.title, &[], color, &st, s);
            self.shaped = Some((s, color, line));
        }
        let line = &self.shaped.as_ref().unwrap().2;
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        let line = line.clone();
        cx.text.paint_line(cx.scene, &line, (b.x + 32.0, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                if !self.hover {
                    self.hover = true;
                    cx.set_needs_display();
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Pointer);
                }
                true
            }
            Event::MouseExited => {
                self.hover = false;
                cx.set_needs_display();
                if let Some(w) = cx.window() {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            Event::MouseDown { .. } => {
                (self.on_click)(cx);
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Link);
        cx.node.set_label(self.title.as_str());
        if self.selected {
            cx.node.set_selected(true);
        }
        cx.node.add_action(accesskit::Action::Click);
    }

    oxide_ui::impl_as_any!();
}

/// The selected look changes the title's weight: shape it again.
pub fn select_nav(tree: &mut WidgetTree, id: WidgetId, on: bool) {
    if let Some(n) = tree.get_mut::<NavItem>(id)
        && n.set_selected(on)
    {
        n.shaped = None;
    }
}

// ── The playground's stage ─────────────────────────────────────────────

const DOT_STEP: f32 = 16.0;

/// Where a playground's preview sits: a recessed, rounded surface with a
/// faint dot grid, its content centred.
pub struct Stage {
    min_height: f32,
}

impl Stage {
    pub fn new(min_height: f32) -> Self {
        Self { min_height }
    }
}

impl Widget for Stage {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            flex_grow: 1.0,
            gap: gap(12.0),
            padding: pad(32.0, 32.0, 32.0, 32.0),
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(self.min_height),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(
            Quad::fill(b, theme::CODE_BLOCK.get())
                .rounded(8.0)
                .border(1.0, theme::SEPARATOR.get()),
        );
        // The dots: whole device pixels, kept clear of the corners.
        let s = cx.scale;
        // Faint: texture, not a pattern to read.
        let dot = theme::LINE.with_alpha(0.45);
        let size = (1.5 * s).round().max(1.0) / s;
        let mut y = b.y + DOT_STEP;
        while y < b.y + b.h - 8.0 {
            let strip = Area::new(b.x, y, b.w, size);
            if cx.scene.shows(strip) {
                let mut x = b.x + DOT_STEP;
                while x < b.x + b.w - 8.0 {
                    let at = Area::new((x * s).round() / s, (y * s).round() / s, size, size);
                    cx.scene.quad(Quad::fill(at, dot).rounded(size / 2.0));
                    x += DOT_STEP;
                }
            }
            y += DOT_STEP;
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label("Preview");
    }

    oxide_ui::impl_as_any!();
}

/// A colour as `#rrggbb`, with its opacity when it has one.
pub fn hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c.a >= 0.999 {
        format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
    } else {
        format!(
            "#{:02x}{:02x}{:02x} · {}%",
            b(c.r),
            b(c.g),
            b(c.b),
            (c.a * 100.0).round()
        )
    }
}
