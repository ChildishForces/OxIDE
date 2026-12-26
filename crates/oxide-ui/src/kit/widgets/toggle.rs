//! A checkbox (`NSButton` with the switch/checkbox style; IntelliJ's
//! `JBCheckBox`). Click or Space toggles it; only the box repaints. A title
//! wider than its room wraps beside the box.

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::Style;
use winit::keyboard::{Key, NamedKey};

use crate::kit::widgets::basic::{Wrapped, ui_style, wrap_room};
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::theme;

const BOX: f32 = 14.0;
const GAP: f32 = 6.0;
const HEIGHT: f32 = 20.0;
const CHECKED: crate::theme::Token = theme::CHECKED;

/// Called with a toggle's new value.
pub type ToggleCallback = Box<dyn FnMut(&mut EventCx, bool)>;

pub struct Toggle {
    title: String,
    on: bool,
    on_change: Option<ToggleCallback>,
    shaped: Option<(f32, ShapedLine)>,
    wrapped: Wrapped,
    /// Its focus border (D-276).
    focus: crate::kit::focus::FocusBorder,
}

impl Toggle {
    pub fn new(title: impl Into<String>, on: bool) -> Self {
        Self {
            title: crate::i18n::tr_owned(title.into()),
            on,
            on_change: None,
            shaped: None,
            wrapped: Wrapped::default(),
            focus: Default::default(),
        }
    }

    /// Called with the new value after the user toggles it.
    pub fn on_change(mut self, f: impl FnMut(&mut EventCx, bool) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn set_on_change(&mut self, f: impl FnMut(&mut EventCx, bool) + 'static) {
        self.on_change = Some(Box::new(f));
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The box's rect within `bounds`: all that changes when toggled. Beside
    /// the first line of a title that wraps.
    pub fn box_rect(bounds: Rect) -> Rect {
        let h = bounds.h.min(HEIGHT);
        Rect::new(bounds.x, bounds.y + (h - BOX) / 2.0, BOX, BOX)
    }

    /// Set the value without calling `on_change`. Use `tree.get_mut_quiet`
    /// and invalidate [`Toggle::box_rect`] (the declarative layer does).
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Through `tree.get_mut`: repainted and re-measured.
    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = crate::i18n::tr_owned(title.into());
        if title != self.title {
            self.title = title;
            self.shaped = None;
            self.wrapped.clear();
        }
    }

    fn toggle(&mut self, cx: &mut EventCx) {
        self.on = !self.on;
        // The focus ring around the box changes nothing else.
        let r = Self::box_rect(cx.bounds());
        cx.set_needs_display_in(Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0));
        cx.accessibility_changed();
        let on = self.on;
        if let Some(f) = &mut self.on_change {
            f(cx, on);
        }
    }

    fn shaped(&mut self, text: &mut oxide_render::TextSystem, scale: f32) -> &ShapedLine {
        if self.shaped.as_ref().is_none_or(|(s, _)| *s != scale) {
            let line = text.shape_line(
                &self.title,
                &[],
                theme::TEXT.get(),
                &ui_style(theme::UI_FONT_SIZE),
                scale,
            );
            self.shaped = Some((scale, line));
        }
        &self.shaped.as_ref().unwrap().1
    }
}

/// A checkbox's box in `r` (14 px), checked or not: the accent with a ✓,
/// or the box's fill (its border is the caller's: `FocusBorder` for a
/// control, a hairline in a tree's rows).
pub fn draw_check_box(cx: &mut DrawCx, r: Rect, on: bool) {
    if on {
        cx.scene.quad(Quad::fill(r, CHECKED.get()).rounded(3.0));
        // The check mark is a glyph: quads can't draw diagonals.
        let scale = cx.scale;
        let mark = cx.text.shape_line(
            "✓",
            &[],
            theme::TEXT_ON_ACCENT.get(),
            &ui_style(11.0),
            scale,
        );
        let x = r.x + (r.w - mark.width / scale) / 2.0;
        let y = r.y + (r.h - mark.height / scale) / 2.0;
        cx.text.paint_line(cx.scene, &mark, (x, y));
    } else {
        cx.scene
            .quad(Quad::fill(r, theme::CHECKBOX.get()).rounded(3.0));
    }
}

/// A checkbox's size.
pub const CHECK_BOX: f32 = BOX;

impl Widget for Toggle {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
        self.wrapped.clear();
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let scale = cx.scale;
        let one = self.shaped(cx.text, scale);
        let (w, h) = ((one.width / scale).ceil(), one.height / scale);
        let room = wrap_room(width.unwrap_or(f32::INFINITY) - BOX - GAP);
        if w <= room {
            return (BOX + GAP + w, HEIGHT);
        }
        let lines = self.wrapped.lines(
            cx.text,
            &self.title,
            theme::TEXT.get(),
            &ui_style(theme::UI_FONT_SIZE),
            scale,
            room,
        );
        // As much above and below as one line has.
        (
            BOX + GAP + (lines.width / scale).ceil().min(room),
            lines.height / scale + HEIGHT - h,
        )
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let r = Self::box_rect(b);
        draw_check_box(cx, r, self.on);
        let border = if self.on {
            CHECKED.get()
        } else {
            theme::CHECKBOX_BORDER.get()
        };
        self.focus.draw(cx, r, 3.0, border);
        let scale = cx.scale;
        let mut line = self.shaped(cx.text, scale).clone();
        let room = b.w - BOX - GAP;
        // Only where it was given the height for it when measured.
        if (line.width / scale).ceil() > room && b.h > HEIGHT {
            line = self
                .wrapped
                .lines(
                    cx.text,
                    &self.title,
                    theme::TEXT.get(),
                    &ui_style(theme::UI_FONT_SIZE),
                    scale,
                    room,
                )
                .clone();
        }
        let y = b.y + (b.h - line.height / scale) / 2.0;
        cx.text.paint_line(cx.scene, &line, (b.x + BOX + GAP, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                cx.request_focus();
                true
            }
            Event::MouseUp { pos, .. } => {
                let b = cx.bounds();
                if pos.0 >= b.x && pos.0 < b.x + b.w && pos.1 >= b.y && pos.1 < b.y + b.h {
                    self.toggle(cx);
                }
                true
            }
            Event::KeyDown(k) if matches!(k.logical_key, Key::Named(NamedKey::Space)) => {
                self.toggle(cx);
                true
            }
            Event::FocusGained | Event::FocusLost => {
                let r = Self::box_rect(cx.bounds());
                cx.set_needs_display_in(Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0));
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::CheckBox);
        cx.node.set_label(self.title.as_str());
        cx.node.set_toggled(if self.on {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        });
        cx.node.add_action(accesskit::Action::Click);
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        _virtual_child: Option<u32>,
    ) -> bool {
        if action == accesskit::Action::Click {
            self.toggle(cx);
            return true;
        }
        false
    }

    crate::impl_as_any!();
}
