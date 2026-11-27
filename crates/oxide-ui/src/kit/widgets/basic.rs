//! Panel, Label and Button.

use std::borrow::Cow;

use oxide_render::{Color, Quad, Rect, ShapedLine, TextStyle};
use taffy::{Dimension, Style};
use winit::keyboard::{Key, NamedKey};

use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme::{self, Paint};

pub fn ui_style(size: f32) -> TextStyle {
    TextStyle {
        family: Cow::Borrowed(theme::UI_FONT),
        size,
        line_height: 1.3,
        cell_grid: false,
        weight: 400.0,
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
        }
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
    /// children clipped to that shape, on a background of `outside`.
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

    pub fn border(mut self, width: f32, c: impl Into<Paint>) -> Self {
        self.border = Some((width, c.into()));
        self
    }

    pub fn rounded(mut self, r: f32) -> Self {
        self.radius = r;
        self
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
        if let Some(bg) = self.background {
            let mut q = Quad::fill(b, bg.get()).rounded(self.radius);
            if let Some((w, c)) = self.border {
                q = q.border(w, c.get());
            }
            cx.scene.quad(q);
        } else if let Some((w, c)) = self.border {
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
}

impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: theme::TEXT.into(),
            text_style: ui_style(theme::UI_FONT_SIZE),
            style: Style::default(),
            shaped: None,
            elide: false,
            elided: None,
        }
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
        }
    }

    pub fn set_size(&mut self, size: f32) {
        if size != self.text_style.size {
            self.text_style.size = size;
            self.shaped = None;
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

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let scale = cx.scale;
        let line = self.shaped(cx.text, scale);
        (line.width / scale, line.height / scale)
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
/// header, D-301).
pub struct Hairline(pub Color);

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
            .quad(Quad::fill(Rect::new(b.x, b.y, b.w, h), self.0));
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Splitter);
    }
    crate::impl_as_any!();
}

/// A widget callback (target/action), e.g. a button's click handler.
pub type Callback = Box<dyn FnMut(&mut EventCx)>;

/// A push button (`NSButton`). Click, Space or Enter fires `on_click`.
/// `.outlined()` draws as a `SplitButton` does: a 1 px `POPUP_BORDER`
/// outline rounded 5 px, no fill, the same in every state (D-419).
pub struct Button {
    title: String,
    pub default: bool,
    /// Drawn as a `SplitButton`: an outline, no fill, no hover or press.
    outlined: bool,
    /// Before the title (16 px), e.g. a dialog's Run and Debug.
    icon: Option<oxide_render::Icon>,
    /// Disabled: dimmed, ignores clicks and keys (`set_enabled`).
    enabled: bool,
    on_click: Option<Callback>,
    pressed: bool,
    shaped: Option<(f32, Color, ShapedLine)>,
    /// Its focus border (D-276).
    focus: crate::kit::focus::FocusBorder,
}

impl Button {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            default: false,
            outlined: false,
            icon: None,
            enabled: true,
            on_click: None,
            pressed: false,
            shaped: None,
            focus: Default::default(),
        }
    }

    /// An icon before the title.
    pub fn icon(mut self, icon: oxide_render::Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enable or disable it; returns whether that changed (repaint it).
    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        let changed = enabled != self.enabled;
        self.enabled = enabled;
        if !enabled {
            self.pressed = false;
        }
        changed
    }

    /// The default button (blue, like a dialog's OK).
    pub fn default_button(mut self) -> Self {
        self.default = true;
        self
    }

    /// Drawn as a `SplitButton`: a 1 px `POPUP_BORDER` outline rounded
    /// 5 px, `UI_TEXT`, no fill, unchanged by hover and press (and by
    /// `default_button`, which still makes it the default). Focused, it
    /// shows the focus border; disabled, a dimmed title.
    pub fn outlined(mut self) -> Self {
        self.outlined = true;
        self
    }

    pub fn on_click(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    pub fn set_on_click(&mut self, f: impl FnMut(&mut EventCx) + 'static) {
        self.on_click = Some(Box::new(f));
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Through `tree.get_mut` the button is repainted and re-measured.
    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if title != self.title {
            self.title = title;
            self.shaped = None;
        }
    }

    fn click(&mut self, cx: &mut EventCx) {
        if !self.enabled {
            return;
        }
        if let Some(f) = &mut self.on_click {
            f(cx);
        }
    }
}

impl Widget for Button {
    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(28.0),
            },
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(72.0),
                height: taffy::LengthPercentageAuto::auto(),
            },
            padding: taffy::Rect {
                left: taffy::LengthPercentage::length(14.0),
                right: taffy::LengthPercentage::length(14.0),
                top: taffy::LengthPercentage::length(0.0),
                bottom: taffy::LengthPercentage::length(0.0),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let line = cx.text.shape_line(
            &self.title,
            &[],
            theme::TEXT.get(),
            &ui_style(theme::UI_FONT_SIZE),
            cx.scale,
        );
        // The measured size is the outer size: include the side padding.
        let icon = if self.icon.is_some() { 16.0 + 6.0 } else { 0.0 };
        (line.width / cx.scale + icon + 2.0 * 14.0, 28.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let hovered = cx.is_hovered() && self.enabled;
        let (bg, border) = match (self.default, self.pressed, hovered) {
            (_, _, _) if !self.enabled => (theme::BUTTON_DISABLED, theme::BUTTON_DISABLED_BORDER),
            (true, true, _) => (theme::BUTTON_DEFAULT_PRESSED, theme::BUTTON_DEFAULT_BORDER),
            (true, false, true) => (theme::BUTTON_DEFAULT_HOVER, theme::BUTTON_DEFAULT_BORDER),
            (true, false, false) => (theme::BUTTON_DEFAULT, theme::BUTTON_DEFAULT_BORDER),
            (false, true, _) => (theme::BUTTON_PRESSED, theme::BUTTON_BORDER),
            (false, false, true) => (theme::BUTTON_HOVER, theme::BUTTON_HOVER_BORDER),
            (false, false, false) => (theme::BUTTON, theme::BUTTON_BORDER),
        };
        if self.outlined {
            self.focus.draw(cx, b, 5.0, theme::POPUP_BORDER.get());
        } else {
            cx.scene.quad(Quad::fill(b, bg.get()).rounded(4.0));
            self.focus.draw(cx, b, 4.0, border.get());
        }
        let scale = cx.scale;
        let text_color = if self.outlined {
            theme::UI_TEXT
        } else if self.default {
            theme::BUTTON_DEFAULT_TEXT
        } else {
            theme::BUTTON_TEXT
        }
        .get();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(s, c, _)| *s != scale || *c != text_color)
        {
            let style = ui_style(theme::UI_FONT_SIZE);
            let line = cx
                .text
                .shape_line(&self.title, &[], text_color, &style, scale);
            self.shaped = Some((scale, text_color, line));
        }
        let line = &self.shaped.as_ref().unwrap().2;
        let icon_w = if self.icon.is_some() { 16.0 + 6.0 } else { 0.0 };
        let mut x = b.x + (b.w - line.width / scale - icon_w) / 2.0;
        let opacity = if self.enabled { 1.0 } else { 0.45 };
        if let Some(icon) = &self.icon {
            cx.text
                .paint_icon(cx.scene, icon, (x, b.y + (b.h - 16.0) / 2.0), 16.0, opacity);
            x += icon_w;
        }
        let y = b.y + (b.h - line.height / scale) / 2.0;
        if self.enabled {
            cx.text.paint_line(cx.scene, line, (x, y));
        } else {
            let dim = cx.text.shape_line(
                &self.title,
                &[],
                theme::TEXT_MUTED.get(),
                &ui_style(theme::UI_FONT_SIZE),
                scale,
            );
            cx.text.paint_line(cx.scene, &dim, (x, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let inside = |cx: &EventCx, (x, y): (f32, f32)| {
            let b = cx.bounds();
            x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h
        };
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } if !self.enabled => true,
            Event::MouseDown { .. } => {
                self.pressed = true;
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { .. } | Event::MouseUp { .. } if !self.enabled => true,
            Event::MouseDragged { pos } => {
                let p = inside(cx, *pos);
                if p != self.pressed {
                    self.pressed = p;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                self.pressed = false;
                cx.set_needs_display();
                if inside(cx, *pos) {
                    self.click(cx);
                }
                true
            }
            // Space is not a command (it's unmapped), so it arrives raw.
            Event::KeyDown(k) if matches!(k.logical_key, Key::Named(NamedKey::Space)) => {
                self.click(cx);
                true
            }
            Event::FocusGained | Event::FocusLost => {
                // The focus ring extends 2 px outside the frame.
                let b = cx.bounds();
                cx.set_needs_display_in(oxide_render::Rect::new(
                    b.x - 3.0,
                    b.y - 3.0,
                    b.w + 6.0,
                    b.h + 6.0,
                ));
                true
            }
            _ => false,
        }
    }

    /// Return presses a focused button (`insertNewline`).
    fn perform(&mut self, cx: &mut EventCx, action: &crate::kit::Action) -> bool {
        if *action == crate::kit::actions::INSERT_NEWLINE {
            self.click(cx);
            return true;
        }
        false
    }

    fn validate(&self, action: &crate::kit::Action) -> bool {
        *action == crate::kit::actions::INSERT_NEWLINE
    }

    fn accepts_focus(&self) -> bool {
        self.enabled
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.title.as_str());
        if !self.enabled {
            cx.node.set_disabled();
        }
        cx.node.add_action(accesskit::Action::Click);
        cx.node.add_action(accesskit::Action::Focus);
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        _virtual_child: Option<u32>,
    ) -> bool {
        if action == accesskit::Action::Click {
            self.click(cx);
            return true;
        }
        false
    }

    crate::impl_as_any!();
}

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

    /// An eliding label (D-295) in a row with a fixed sibling takes what
    /// the sibling leaves and draws its text cut with "…" to fit; with
    /// room enough it draws it whole.
    /// An outlined button draws as a split button: a 1 px `POPUP_BORDER`
    /// outline rounded 5 px and no fill, the same pressed as at rest and
    /// whether or not it's the default.
    #[test]
    fn an_outlined_button_is_a_border_with_no_fill_in_any_state() {
        for default in [false, true] {
            for pressed in [false, true] {
                let mut tree = WidgetTree::new();
                let root = tree.add(Panel::new(Style::default()));
                tree.set_root(root);
                let mut b = Button::new("Outlined").outlined();
                if default {
                    b = b.default_button();
                }
                let id = tree.add_child(root, b);
                let mut ts = oxide_render::TextSystem::new();
                tree.layout((400.0, 100.0), 2.0, &mut ts);
                tree.get_mut_quiet::<Button>(id).unwrap().pressed = pressed;
                let mut scene = oxide_render::Scene::new(2.0);
                tree.paint(&mut scene, &mut ts);
                let f = tree.frame(id);
                let quads: Vec<_> = scene
                    .quads()
                    .filter(|q| q.bounds.x >= f.x && q.bounds.y >= f.y)
                    .collect();
                assert_eq!(quads.len(), 1, "one outline ({default}, {pressed})");
                let q = quads[0];
                assert_eq!(q.background.a, 0.0, "no fill ({default}, {pressed})");
                assert_eq!(q.border_color, theme::POPUP_BORDER.get());
                assert_eq!((q.border_width, q.corner_radius), (1.0, 5.0));
            }
        }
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
