//! Panel, Label and Button.

use std::borrow::Cow;

use oxide_render::{Color, Quad, Rect, ShapedLine, TextBlock, TextStyle};
use taffy::{Dimension, Style};

use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme::{self, Paint};

pub fn ui_style(size: f32) -> TextStyle {
    TextStyle {
        family: Cow::Borrowed(theme::ui_font()),
        size,
        line_height: 1.3,
        cell_grid: false,
        weight: 400.0,
        ligatures: true,
    }
}

/// A container with an optional background and border (`NSView` / `NSBox`).
pub struct Panel {
    pub style: Style,
    pub background: Option<Paint>,
    pub border: Option<(f32, Paint)>,
    pub radius: f32,
    pub label: Option<String>,
    /// Clip children to the frame. Off by default, as for `NSView`
    /// (`clipsToBounds`), so children's focus rings aren't cut off.
    pub clips: bool,
    /// An island (D-108): rounded corners drawn over the children in this
    /// colour (what's around the island), so content is clipped to the
    /// rounded shape.
    pub island: Option<Paint>,
    /// A progressive backdrop blur instead of a background (D-138): the
    /// radius at the top edge, the tint (its alpha at the top), and a
    /// colour gradient over it (its alpha at the top, linear to none).
    pub backdrop: Option<(f32, Paint, Paint)>,
    /// The backdrop is upside down: strongest at the bottom edge (D-223).
    pub backdrop_from_bottom: bool,
    /// Start a new scene layer before drawing (D-227): a panel laid over
    /// other widgets' content, whose text would otherwise draw over its
    /// background (a layer draws all its quads, then all its glyphs).
    pub layer: bool,
    /// A frame around a field: its border shows the field's focus as a
    /// control's does (D-276), set by the owner (`set_focus_shown`).
    pub focus: Option<crate::kit::focus::FocusBorder>,
    /// Dragged by its background or anything in it that doesn't take the
    /// mouse (a tool window's header, D-395): told of each move past
    /// `DRAG_START` and of the drop.
    on_drag: Option<PanelDragCallback>,
    /// Where the mouse went down, and whether it's dragging yet.
    pressed: Option<((f32, f32), bool)>,
    /// Drops its lowest-weight children when they don't fit (D-422).
    drops: bool,
    /// The mouse goes through it, but not its children, to what's under
    /// it: a row of buttons laid over a scrolling log (D-468).
    passes: bool,
}

/// A panel's drag (window px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelDrag {
    Move((f32, f32)),
    Drop((f32, f32)),
}

pub type PanelDragCallback = Box<dyn FnMut(PanelDrag)>;

/// How far the mouse moves, pressed, before it's a drag.
const DRAG_START: f32 = 4.0;

impl Panel {
    pub fn new(style: Style) -> Self {
        Self {
            style,
            background: None,
            border: None,
            radius: 0.0,
            label: None,
            clips: false,
            island: None,
            backdrop: None,
            backdrop_from_bottom: false,
            layer: false,
            focus: None,
            on_drag: None,
            pressed: None,
            drops: false,
            passes: false,
        }
    }

    /// A row that drops its lowest-weight children when they don't fit
    /// (D-422), `gap` px apart, centred across; it takes its width from
    /// its parent (stretched, or `flex_grow`), never from its children.
    /// Weigh each child with `tree.set_drop_weight(child, Some(w))`; one
    /// with none always stays.
    pub fn weighted_row(gap: f32) -> Self {
        Self::weighted(taffy::FlexDirection::Row, gap)
    }

    /// A column that drops its lowest-weight children when they don't
    /// fit (D-422); see `weighted_row`.
    pub fn weighted_column(gap: f32) -> Self {
        Self::weighted(taffy::FlexDirection::Column, gap)
    }

    fn weighted(direction: taffy::FlexDirection, gap: f32) -> Self {
        let row = direction == taffy::FlexDirection::Row;
        let zero = taffy::LengthPercentageAuto::length(0.0);
        let auto = taffy::LengthPercentageAuto::auto();
        Self::new(Style {
            flex_direction: direction,
            align_items: taffy::AlignItems::CENTER,
            gap: taffy::Size {
                width: taffy::LengthPercentage::length(gap),
                height: taffy::LengthPercentage::length(gap),
            },
            flex_grow: 1.0,
            // Its children's lengths mustn't widen it, or nothing would
            // ever need dropping.
            min_size: taffy::Size {
                width: if row { zero } else { auto },
                height: if row { auto } else { zero },
            },
            overflow: taffy::Point {
                x: taffy::Overflow::Hidden,
                y: taffy::Overflow::Hidden,
            },
            ..Default::default()
        })
        .drops_by_weight()
    }

    /// Drop the lowest-weight children when they don't fit along its
    /// direction (D-422): `tree.set_drop_weight`. They're shown whole or
    /// not at all (they don't shrink). Give it a size that doesn't come
    /// from its children (`weighted_row` does).
    /// The mouse goes through where it has no children, to what's under
    /// it (D-468): controls laid over content that scrolls.
    pub fn pass_through(mut self) -> Self {
        self.passes = true;
        self
    }

    pub fn drops_by_weight(mut self) -> Self {
        self.drops = true;
        self
    }

    /// Dragged as a handle (D-395): `f` hears each move once the mouse
    /// has gone `DRAG_START` px pressed, then the drop. A press that
    /// doesn't move that far is just taken.
    pub fn on_drag(mut self, f: impl FnMut(PanelDrag) + 'static) -> Self {
        self.on_drag = Some(Box::new(f));
        self
    }

    /// A frame around a field (a prompt's box): its border is a focusable
    /// control's (1 px grey, 2 px blue focused, eased between; D-276), shown
    /// focused while its owner says (`set_focus_shown`).
    pub fn focus_frame(mut self) -> Self {
        self.focus = Some(crate::kit::focus::FocusBorder::new());
        self
    }

    /// Show the focus frame focused or not; whether it changed (repaint it).
    pub fn set_focus_shown(&mut self, focused: bool) -> bool {
        self.focus.as_mut().is_some_and(|f| f.set(focused))
    }

    /// An island (IntelliJ's New UI "Islands"): rounded by `radius`, its
    /// children clipped to that shape, on a background of `outside`. Its
    /// border, if it has one, is drawn over the children (a card whose
    /// header strip fills its top edge keeps its outline and corners).
    pub fn island(mut self, radius: f32, outside: impl Into<Paint>) -> Self {
        self.radius = radius;
        self.island = Some(outside.into());
        self.clips = true;
        self
    }

    /// Blur what's under it instead of drawing a background (opt-in,
    /// D-138), as macOS 26's scroll edge effect: `radius` logical px at the
    /// top edge, none at the bottom, tinted toward `tint` (its alpha at the
    /// top). Its children draw sharply over the blur. Lay it over content
    /// (e.g. absolutely positioned at the top of a scroll view).
    pub fn backdrop_blur(mut self, radius: f32, tint: impl Into<Paint>) -> Self {
        self.backdrop = Some((radius, tint.into(), Paint::Fixed(Color::TRANSPARENT)));
        self
    }

    /// Turn the backdrop blur upside down (D-223): strongest at the bottom
    /// edge, none at the top, for a panel's foot over content that runs on
    /// below it (the overlay too).
    pub fn backdrop_from_bottom(mut self) -> Self {
        self.backdrop_from_bottom = true;
        self
    }

    /// A plain colour gradient over the backdrop blur: `color` at its
    /// alpha at the top edge, fading linearly to transparent at the bottom
    /// (e.g. the panel colour at 0.25).
    pub fn backdrop_overlay(mut self, color: impl Into<Paint>) -> Self {
        if let Some(b) = &mut self.backdrop {
            b.2 = color.into();
        }
        self
    }

    /// Draw on a new layer, over everything drawn before it, text
    /// included (D-227): for an opaque panel laid over content.
    pub fn over_content(mut self) -> Self {
        self.layer = true;
        self
    }

    /// Clip children to the frame (and cull the subtree with it).
    pub fn clipping(mut self) -> Self {
        self.clips = true;
        self
    }

    pub fn background(mut self, c: impl Into<Paint>) -> Self {
        self.background = Some(c.into());
        self
    }

    /// A new background (S25: a preview's from custom CSS), or none.
    pub fn set_background(&mut self, c: Option<Paint>) {
        self.background = c;
    }

    pub fn border(mut self, width: f32, c: impl Into<Paint>) -> Self {
        self.border = Some((width, c.into()));
        self
    }

    pub fn rounded(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }

    /// Its accessibility label, changed.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = Some(label.into());
    }

    /// Accessibility label (panels are otherwise anonymous groups).
    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl Widget for Panel {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn drops_by_weight(&self) -> bool {
        self.drops
    }

    fn hit_testable(&self) -> bool {
        !self.passes
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        if self.layer && self.backdrop.is_none() {
            cx.scene.push_layer();
        }
        if let Some((radius, tint, overlay)) = self.backdrop {
            cx.scene.backdrop(oxide_render::Backdrop {
                bounds: b,
                clip: oxide_render::Rect::UNCLIPPED,
                radius,
                tint: tint.get(),
                overlay: overlay.get(),
                from_bottom: self.backdrop_from_bottom,
                strength: 1.0,
                glass: None,
            });
            return;
        }
        if let Some(focus) = &mut self.focus {
            if let Some(bg) = self.background {
                cx.scene.quad(Quad::fill(b, bg.get()).rounded(self.radius));
            }
            let rest = self
                .border
                .map_or(theme::CONTROL_BORDER.get(), |b| b.1.get());
            focus.draw(cx, b, self.radius, rest);
            return;
        }
        // An island's border goes over its children (`draw_over`).
        let border = self.border.filter(|_| self.island.is_none());
        if let Some(bg) = self.background {
            let mut q = Quad::fill(b, bg.get()).rounded(self.radius);
            if let Some((w, c)) = border {
                q = q.border(w, c.get());
            }
            cx.scene.quad(q);
        } else if let Some((w, c)) = border {
            cx.scene.quad(
                Quad::fill(b, Color::TRANSPARENT)
                    .rounded(self.radius)
                    .border(w, c.get()),
            );
        }
    }

    fn clips_to_bounds(&self) -> bool {
        self.clips
    }

    fn backdrop(&self) -> bool {
        self.backdrop.is_some()
    }

    fn draw_over(&mut self, cx: &mut DrawCx) {
        // An island's corners, over its children: a ring of the outside
        // colour whose inner edge is the island's rounded outline (the
        // panel's clip keeps it inside the frame).
        if let Some(outside) = self.island {
            let r = self.radius;
            let b = cx.bounds();
            cx.scene.quad(
                Quad::fill(
                    Rect::new(b.x - r, b.y - r, b.w + 2.0 * r, b.h + 2.0 * r),
                    Color::TRANSPARENT,
                )
                .rounded(2.0 * r)
                .border(r, outside.get()),
            );
            if let Some((w, c)) = self.border {
                cx.scene.quad(
                    Quad::fill(b, Color::TRANSPARENT)
                        .rounded(r)
                        .border(w, c.get()),
                );
            }
        }
    }

    fn island_radius(&self) -> f32 {
        if self.island.is_some() {
            self.radius
        } else {
            0.0
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        if let Some(l) = &self.label {
            cx.node.set_role(accesskit::Role::Group);
            cx.node.set_label(l.as_str());
        }
    }

    fn event(&mut self, _cx: &mut EventCx, event: &Event) -> bool {
        let Some(f) = &mut self.on_drag else {
            return false;
        };
        match event {
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Left,
                ..
            } => {
                self.pressed = Some((*pos, false));
                true
            }
            Event::MouseDragged { pos } => {
                let Some((start, dragging)) = &mut self.pressed else {
                    return false;
                };
                if !*dragging
                    && ((pos.0 - start.0).powi(2) + (pos.1 - start.1).powi(2)).sqrt() >= DRAG_START
                {
                    *dragging = true;
                }
                if *dragging {
                    f(PanelDrag::Move(*pos));
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                if let Some((_, true)) = self.pressed.take() {
                    f(PanelDrag::Drop(*pos));
                }
                true
            }
            _ => false,
        }
    }

    crate::impl_as_any!();
}

/// Text wrapped to a width, for `Label::wrap` and `Toggle`'s title: shaped
/// once for a scale and a color, broken into lines again when the width
/// changes. A word too long for a line of its own (a path) breaks.
#[derive(Default)]
pub(crate) struct Wrapped {
    block: Option<(f32, Color, TextBlock)>,
    line: Option<(f32, ShapedLine)>,
}

impl Wrapped {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn lines(
        &mut self,
        text: &mut oxide_render::TextSystem,
        value: &str,
        color: Color,
        style: &TextStyle,
        scale: f32,
        width: f32,
    ) -> &ShapedLine {
        if self
            .block
            .as_ref()
            .is_none_or(|(s, c, _)| *s != scale || *c != color)
        {
            let block = text.prepare_block_breaking_words(value, &[], color, style, scale);
            self.block = Some((scale, color, block));
            self.line = None;
        }
        if self.line.as_ref().is_none_or(|(w, _)| *w != width) {
            let block = &mut self.block.as_mut().unwrap().2;
            self.line = Some((width, text.wrap_block(block, width)));
        }
        &self.line.as_ref().unwrap().1
    }
}

/// The width to measure wrapping text at, given `room`: whole pixels, as
/// layout rounds a frame's edges and may leave it up to a pixel less than
/// its room, and text drawn narrower than measured would need more lines.
pub(crate) fn wrap_room(room: f32) -> f32 {
    room.floor().max(1.0)
}

/// Static text (`NSTextField` as a label).
pub struct Label {
    text: String,
    pub color: Paint,
    pub text_style: TextStyle,
    pub style: Style,
    /// Shaped at a scale, in a colour (a theme switch reshapes it).
    shaped: Option<(f32, Color, ShapedLine)>,
    /// Cut with "…" where it's narrower than its text (`elide`, D-295),
    /// and the cut line for the width and scale it was cut at.
    elide: bool,
    elided: Option<(f32, f32, Color, ShapedLine)>,
    /// Wrapped where it's wider than its room, or than this (`wrap`).
    wrap: Option<f32>,
    wrapped: Wrapped,
    /// Shown when the mouse rests on it (S24: a diff side's commit).
    tooltip: Option<String>,
}

impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: crate::i18n::tr_owned(text.into()),
            color: theme::TEXT.into(),
            text_style: ui_style(theme::UI_FONT_SIZE),
            style: Style::default(),
            shaped: None,
            elide: false,
            elided: None,
            wrap: None,
            wrapped: Wrapped::default(),
            tooltip: None,
        }
    }

    /// What shows when the mouse rests on it (none: nothing).
    pub fn set_tooltip(&mut self, tip: Option<String>) {
        self.tooltip = tip;
    }

    pub fn tooltip_text(&self) -> Option<&str> {
        self.tooltip.as_deref()
    }

    /// Cut with "…" when the layout gives it less room than its text
    /// needs (D-295), and only then. It may shrink to nothing: its least
    /// width is 0, not its text's.
    pub fn elide(mut self) -> Self {
        self.elide = true;
        self.style.flex_shrink = 1.0;
        self.style.min_size.width = taffy::LengthPercentageAuto::length(0.0);
        self
    }

    /// Wrap onto more lines when the text is wider than the layout gives
    /// it, or than `max` (`f32::INFINITY`: as wide as there's room for):
    /// a dialog's message, an error, a sentence with a path in it. A word
    /// too long for a line breaks. It may shrink to nothing, as with
    /// [`elide`](Self::elide); call it after `with_style`.
    pub fn wrap(mut self, max: f32) -> Self {
        self.wrap = Some(max);
        self.style.flex_shrink = 1.0;
        self.style.min_size.width = taffy::LengthPercentageAuto::length(0.0);
        self
    }

    pub fn color(mut self, c: impl Into<Paint>) -> Self {
        self.color = c.into();
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.text_style.size = size;
        self
    }

    /// Bold (weight 600, as the declarative `label(..).bold()`).
    pub fn bold(mut self) -> Self {
        self.text_style.weight = 600.0;
        self
    }

    pub fn with_style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    pub fn text_style(mut self, style: TextStyle) -> Self {
        self.text_style = style;
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Change the text. Through `tree.get_mut` / `cx.widget_mut` the widget
    /// is marked dirty automatically.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text != self.text {
            self.text = text;
            self.shaped = None;
            self.elided = None;
            self.wrapped.clear();
        }
    }

    pub fn set_color(&mut self, c: impl Into<Paint>) {
        let c = c.into();
        if c != self.color {
            self.color = c;
            self.shaped = None;
        }
    }

    /// The text's font (family, weight…), e.g. bold or monospace.
    pub fn set_text_style(&mut self, style: TextStyle) {
        let t = &self.text_style;
        if (
            &style.family,
            style.size,
            style.weight,
            style.line_height,
            style.cell_grid,
        ) != (&t.family, t.size, t.weight, t.line_height, t.cell_grid)
        {
            self.text_style = style;
            self.shaped = None;
            self.wrapped.clear();
        }
    }

    pub fn set_size(&mut self, size: f32) {
        if size != self.text_style.size {
            self.text_style.size = size;
            self.shaped = None;
            self.wrapped.clear();
        }
    }

    fn shaped(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> &ShapedLine {
        let color = self.color.get();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(s, c, _)| *s != scale || *c != color)
        {
            let line = text.shape_line(&self.text, &[], color, &self.text_style, scale);
            self.shaped = Some((scale, color, line));
        }
        &self.shaped.as_ref().unwrap().2
    }
}

impl Widget for Label {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        self.tooltip.clone()
    }

    /// The UI font may have changed (D-591): shaped again in it.
    fn theme_changed(&mut self) {
        if theme::is_ui_font(&self.text_style.family) {
            self.text_style.family = theme::ui_font().into();
        }
        self.shaped = None;
        self.elided = None;
        self.wrapped.clear();
    }

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let scale = cx.scale;
        if let Some(max) = self.wrap {
            let one = self.shaped(cx.text, scale);
            let (w, h) = ((one.width / scale).ceil(), one.height / scale);
            let room = wrap_room(width.unwrap_or(max).min(max));
            if w <= room {
                return (w, h);
            }
            let color = self.color.get();
            let lines =
                self.wrapped
                    .lines(cx.text, &self.text, color, &self.text_style, scale, room);
            return ((lines.width / scale).ceil().min(room), lines.height / scale);
        }
        let elide = self.elide;
        let line = self.shaped(cx.text, scale);
        // An eliding label asks for whole pixels: layout rounds each edge,
        // which could leave it a fraction short of its text, cut for
        // nothing (a shorter path cut while a longer one wasn't).
        let w = line.width / scale;
        (if elide { w.ceil() } else { w }, line.height / scale)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let scale = cx.scale;
        let mut line = self.shaped(cx.text, scale).clone();
        // Narrower than its text: cut with "…" to fit (D-295).
        if self.elide && line.width / scale > b.w + 0.5 {
            let color = self.color.get();
            let stale = self
                .elided
                .as_ref()
                .is_none_or(|(w, s, c, _)| *w != b.w || *s != scale || *c != color);
            if stale {
                let cut = super::popup::elide(
                    cx.text,
                    &self.text,
                    b.w,
                    color,
                    false,
                    &self.text_style,
                    scale,
                );
                self.elided = Some((b.w, scale, color, cut));
            }
            line = self.elided.as_ref().unwrap().3.clone();
        }
        // Wider than its room, in one line: wrapped, as it was measured.
        if let Some(max) = self.wrap
            && (line.width / scale).ceil() > b.w.min(max)
        {
            let color = self.color.get();
            line = self
                .wrapped
                .lines(
                    cx.text,
                    &self.text,
                    color,
                    &self.text_style,
                    scale,
                    b.w.min(max),
                )
                .clone();
        }
        let y = b.y + (b.h - line.height / scale) / 2.0;
        cx.text.paint_line(cx.scene, &line, (b.x, y));
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_value(self.text.as_str());
    }

    crate::impl_as_any!();
}

/// A line one device pixel tall along the top of its 1 px row, full width,
/// in its colour (the chat header's divider, D-276; under the window's
/// header, D-301). A theme colour (`Hairline(theme::SHELL.into())`), so
/// a theme switch reaches it.
pub struct Hairline(pub Paint);

impl Widget for Hairline {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(1.0),
            },
            ..Default::default()
        }
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let h = 1.0 / cx.scale;
        cx.scene
            .quad(Quad::fill(Rect::new(b.x, b.y, b.w, h), self.0.get()));
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Splitter);
    }
    crate::impl_as_any!();
}

/// A widget callback (target/action), e.g. a button's click handler.
pub type Callback = Box<dyn FnMut(&mut EventCx)>;

/// The spinner on its own (D-355, D-404): 12 px, a Material-style arc
/// turning while it's shown (timed redraws of just itself), nothing while
/// hidden.
pub struct Spinner {
    epoch: std::time::Instant,
}

impl Default for Spinner {
    fn default() -> Self {
        Self {
            epoch: std::time::Instant::now(),
        }
    }
}

impl Spinner {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Widget for Spinner {
    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::length(12.0),
                height: Dimension::length(12.0),
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let r = cx.bounds();
        super::tabs::draw_spinner(cx, r, self.epoch);
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ProgressIndicator);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;
    use crate::kit::widgets::Button;

    /// An eliding label (D-295) in a row with a fixed sibling takes what
    /// the sibling leaves and draws its text cut with "…" to fit; with
    /// room enough it draws it whole.
    /// A weighted row of fixed-size boxes in a window `width` wide: which
    /// were dropped. Each box is 100 px; the row's gap 10.
    fn dropped_in(width: f32, weights: &[Option<u32>], column: bool) -> Vec<bool> {
        dropped_with(width, weights, column, 0.0)
    }

    /// As `dropped_in`, the unweighted boxes shrinking by `shrink` (to
    /// nothing, if need be).
    fn dropped_with(width: f32, weights: &[Option<u32>], column: bool, shrink: f32) -> Vec<bool> {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(root);
        let row = tree.add_child(
            root,
            if column {
                Panel::weighted_column(10.0)
            } else {
                Panel::weighted_row(10.0)
            },
        );
        let kids: Vec<_> = weights
            .iter()
            .map(|w| {
                let k = tree.add_child(
                    row,
                    Panel::new(Style {
                        size: taffy::Size {
                            width: Dimension::length(100.0),
                            height: Dimension::length(100.0),
                        },
                        flex_shrink: if w.is_none() { shrink } else { 0.0 },
                        ..Default::default()
                    }),
                );
                tree.set_drop_weight(k, *w);
                k
            })
            .collect();
        let mut ts = oxide_render::TextSystem::new();
        let size = if column {
            (100.0, width)
        } else {
            (width, 100.0)
        };
        tree.layout(size, 1.0, &mut ts);
        // Shown ones sit side by side, gap apart, inside the row.
        let shown: Vec<_> = kids.iter().filter(|&&k| !tree.is_dropped(k)).collect();
        for pair in shown.windows(2) {
            let (a, b) = (tree.frame(*pair[0]), tree.frame(*pair[1]));
            let (end, start) = if column {
                (a.y + a.h, b.y)
            } else {
                (a.x + a.w, b.x)
            };
            assert_eq!(start - end, 10.0, "gap apart");
        }
        kids.iter().map(|&k| tree.is_dropped(k)).collect()
    }

    /// Lowest weight first, the last first among equals, until the rest
    /// fit; unweighted children always stay; a column drops the same way.
    #[test]
    fn a_weighted_row_drops_its_lowest_weights_until_the_rest_fit() {
        let w = [Some(3), Some(1), None, Some(2)];
        assert_eq!(dropped_in(430.0, &w, false), [false; 4], "430: all fit");
        assert_eq!(dropped_in(429.0, &w, false), [false, true, false, false]);
        assert_eq!(dropped_in(320.0, &w, false), [false, true, false, false]);
        assert_eq!(dropped_in(319.0, &w, false), [false, true, false, true]);
        assert_eq!(
            dropped_in(50.0, &w, false),
            [true, true, false, true],
            "unweighted stays"
        );
        let ties = [Some(1), Some(1), Some(1)];
        assert_eq!(
            dropped_in(250.0, &ties, false),
            [false, false, true],
            "the last first"
        );
        assert_eq!(dropped_in(209.0, &ties, false), [false, true, true]);
        // An unweighted box that can shrink gives up its 100 px first
        // (D-423): nothing goes until it's at nothing.
        assert_eq!(dropped_with(330.0, &w, false, 1.0), [false; 4]);
        assert_eq!(
            dropped_with(329.0, &w, false, 1.0),
            [false, true, false, false]
        );
        assert_eq!(
            dropped_in(319.0, &w, true),
            [false, true, false, true],
            "a column too"
        );
    }

    /// Narrowed, it drops; widened again, the dropped come back; a focused
    /// child that's dropped gives up focus.
    #[test]
    fn dropped_children_come_back_when_there_is_room() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let row = tree.add_child(root, Panel::weighted_row(0.0));
        let keep = tree.add_child(row, Button::new("Keep"));
        let drop = tree.add_child(row, Button::new("Drop"));
        tree.set_drop_weight(drop, Some(1));
        let mut ts = oxide_render::TextSystem::new();
        tree.layout((400.0, 40.0), 1.0, &mut ts);
        tree.set_focus(Some(drop));
        let both = tree.frame(keep).w + tree.frame(drop).w;
        tree.layout((both - 1.0, 40.0), 1.0, &mut ts);
        assert!(tree.is_dropped(drop) && !tree.is_dropped(keep));
        assert_eq!(tree.focused(), None, "focus left the dropped button");
        tree.layout((both, 40.0), 1.0, &mut ts);
        assert!(!tree.is_dropped(drop), "back with room for it");
        assert!(tree.frame(drop).w > 0.0);
    }

    #[test]
    fn an_eliding_label_cuts_only_when_short_of_room() {
        let text = "Then add a health check endpoint that reports the store's size and uptime";
        for (width, cut) in [(200.0, true), (900.0, false)] {
            let mut tree = WidgetTree::new();
            let root = tree.add(Panel::new(Style::default()));
            tree.set_root(root);
            let row = tree.add_child(
                root,
                Panel::new(Style {
                    flex_direction: taffy::FlexDirection::Row,
                    size: taffy::Size {
                        width: Dimension::length(width),
                        height: Dimension::length(24.0),
                    },
                    ..Default::default()
                }),
            );
            let label = tree.add_child(row, Label::new(text).elide());
            let buttons = tree.add_child(
                row,
                Panel::new(Style {
                    flex_shrink: 0.0,
                    size: taffy::Size {
                        width: Dimension::length(60.0),
                        height: Dimension::length(16.0),
                    },
                    ..Default::default()
                }),
            );
            let mut ts = oxide_render::TextSystem::new();
            tree.layout((1000.0, 100.0), 2.0, &mut ts);
            let (l, b) = (tree.frame(label), tree.frame(buttons));
            assert!(l.x + l.w <= b.x + 0.01, "clear of the buttons: {l:?} {b:?}");
            let mut scene = oxide_render::Scene::new(2.0);
            tree.paint(&mut scene, &mut ts);
            let lab = tree.get_mut_quiet::<Label>(label).unwrap();
            match (&lab.elided, cut) {
                (Some((w, _, _, line)), true) => {
                    assert_eq!(*w, l.w);
                    assert!(line.width / 2.0 <= l.w, "the cut fits");
                    assert!(line.width / 2.0 > l.w - 30.0, "most of the room used");
                }
                (None, false) => {}
                (e, _) => panic!("width {width}: cut {:?}", e.as_ref().map(|e| e.0)),
            }
        }
    }
}
