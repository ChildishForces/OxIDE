//! Single-line editable text field (`NSTextField`), with IME and a blinking
//! caret that redraws only itself.

use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

const BLINK: Duration = Duration::from_millis(500);
const PAD: f32 = 8.0;

/// Called with the field's new text.
pub type TextCallback = Box<dyn FnMut(&mut EventCx, &str)>;

pub struct TextField {
    /// Its focus border (D-276).
    focus: crate::kit::focus::FocusBorder,
    pub input: TextInput,
    pub placeholder: String,
    on_change: Option<TextCallback>,
    /// Shaped display text from the last draw, for click hit-testing.
    shaped: Option<(f32, ShapedLine)>,
    blink_epoch: Instant,
    /// Logical px; set by draw.
    caret_rect: Option<Rect>,
    width: Dimension,
}

impl TextField {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            focus: Default::default(),
            input: TextInput::default(),
            placeholder: placeholder.into(),
            on_change: None,
            shaped: None,
            blink_epoch: Instant::now(),
            caret_rect: None,
            width: Dimension::auto(),
        }
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Dimension::length(w);
        self
    }

    /// `None` = natural width. Through `tree.get_mut` (relayout).
    pub fn set_width(&mut self, w: Option<f32>) {
        self.width = w.map_or(Dimension::auto(), Dimension::length);
    }

    /// Called with the new text after every edit.
    pub fn on_change(mut self, f: impl FnMut(&mut EventCx, &str) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn set_on_change(&mut self, f: impl FnMut(&mut EventCx, &str) + 'static) {
        self.on_change = Some(Box::new(f));
    }

    pub fn text(&self) -> &str {
        &self.input.text
    }

    /// Replace the text, caret at the end. Doesn't call `on_change`.
    /// Through `tree.get_mut` the field is repainted.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text != self.input.text {
            self.input.text = text;
            self.input.caret = self.input.text.len();
            self.input.anchor = None;
            self.input.preedit = None;
            self.shaped = None;
        }
    }

    /// Select `range` (bytes, clamped to char boundaries in the text),
    /// the caret at its end: e.g. a file's name without its extension.
    /// Through `tree.get_mut` the field is repainted.
    pub fn select(&mut self, range: std::ops::Range<usize>) {
        let t = &self.input.text;
        let fit = |mut i: usize| {
            i = i.min(t.len());
            while !t.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        let (a, b) = (fit(range.start), fit(range.end));
        self.input.anchor = (a != b).then_some(a);
        self.input.caret = b;
    }

    fn text_origin(&self, b: Rect) -> (f32, f32) {
        (b.x + PAD, b.y)
    }

    /// The text's byte under `x` (logical px).
    fn byte_at(&self, b: Rect, x: f32) -> usize {
        let (ox, _) = self.text_origin(b);
        match &self.shaped {
            Some((scale, line)) => line.byte_for_x((x - ox) * scale).min(self.input.text.len()),
            None => self.input.text.len(),
        }
    }
}

impl Widget for TextField {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: self.width,
                height: Dimension::length(28.0),
            },
            flex_shrink: 1.0,
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let focused = cx.is_focused() && cx.is_window_focused();
        cx.scene
            .quad(Quad::fill(b, theme::FIELD.get()).rounded(4.0));
        self.focus.draw(cx, b, 4.0, theme::FIELD_BORDER.get());
        let style = ui_style(theme::UI_FONT_SIZE);
        let (display, preedit, caret) = self.input.display();
        let (ox, _) = self.text_origin(b);
        cx.scene
            .push_clip(Rect::new(b.x + 2.0, b.y, b.w - 4.0, b.h));
        let line = if display.is_empty() && !focused {
            let l = cx
                .text
                .shape_line(&self.placeholder, &[], theme::TEXT_MUTED.get(), &style, s);
            let y = b.y + (b.h - l.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &l, (ox, y));
            None
        } else {
            let l = cx
                .text
                .shape_line(&display, &[], theme::TEXT.get(), &style, s);
            let y = b.y + (b.h - l.height / s) / 2.0;
            // The selection (D-194), behind the text.
            if preedit.is_none()
                && let Some(r) = self.input.selection()
            {
                let color = if focused {
                    theme::SELECTION
                } else {
                    theme::SELECTION_INACTIVE
                };
                let h = l.height / s;
                cx.scene.quad(Quad::fill(
                    crate::text_input::selection_rect(&l, s, (ox, y), h, r),
                    color.get(),
                ));
            }
            cx.text.paint_line(cx.scene, &l, (ox, y));
            if let Some(r) = preedit {
                let x0 = ox + l.x_for_byte(r.start) / s;
                let x1 = ox + l.x_for_byte(r.end) / s;
                cx.scene.quad(Quad::fill(
                    Rect::new(x0, b.y + b.h - 7.0, x1 - x0, 1.0),
                    theme::TEXT.get(),
                ));
            }
            Some(l)
        };
        if let Some(l) = &line {
            let x = ox + l.x_for_byte(caret) / s;
            let caret_rect = Rect::new(x, b.y + 6.0, 1.5, b.h - 12.0);
            self.caret_rect = Some(caret_rect);
            if focused {
                // Blink: draw in even phases, and ask to redraw just the
                // caret at the next phase change.
                let phase = self.blink_epoch.elapsed().as_millis() / BLINK.as_millis();
                if phase.is_multiple_of(2) {
                    cx.scene.quad(Quad::fill(caret_rect, theme::CARET.get()));
                }
                cx.set_needs_display_at(self.blink_epoch + BLINK * (phase as u32 + 1));
            }
        }
        cx.scene.pop_clip();
        self.shaped = line.map(|l| (s, l));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            // A click places the caret (⇧ extends the selection), a drag
            // selects, a double-click selects a word, a triple-click all
            // (D-194).
            Event::MouseDown {
                pos, click_count, ..
            } => {
                if self.input.preedit.is_none() {
                    let at = self.byte_at(cx.bounds(), pos.0);
                    match click_count {
                        2 => self.input.select_word_at(at),
                        3.. => self.input.select_all(),
                        _ => self.input.move_to(at, cx.modifiers().shift_key()),
                    }
                }
                self.blink_epoch = Instant::now();
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } => {
                if self.input.preedit.is_none() {
                    let at = self.byte_at(cx.bounds(), pos.0);
                    self.input.move_to(at, true);
                    cx.set_needs_display();
                }
                true
            }
            Event::KeyDown(_) | Event::Ime(_) => {
                let we = match event {
                    Event::KeyDown(k) => winit::event::WindowEvent::KeyboardInput {
                        device_id: winit::event::DeviceId::dummy(),
                        event: k.clone(),
                        is_synthetic: false,
                    },
                    Event::Ime(i) => winit::event::WindowEvent::Ime(i.clone()),
                    _ => unreachable!(),
                };
                let result = self.input.handle(&we);
                if result == InputResult::Ignored {
                    return false;
                }
                self.blink_epoch = Instant::now();
                cx.set_needs_display();
                if result == InputResult::Edited {
                    cx.accessibility_changed();
                    if let Some(f) = &mut self.on_change {
                        f(cx, &self.input.text);
                    }
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                self.blink_epoch = Instant::now();
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &crate::kit::Action) -> bool {
        let result = self.input.perform(action);
        if result == InputResult::Ignored {
            return false;
        }
        self.blink_epoch = Instant::now();
        cx.set_needs_display();
        if result == InputResult::Edited {
            cx.accessibility_changed();
            if let Some(f) = &mut self.on_change {
                f(cx, &self.input.text);
            }
        }
        true
    }

    fn validate(&self, action: &crate::kit::Action) -> bool {
        TextInput::validates(action)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.caret_rect
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TextInput);
        cx.node.set_label(self.placeholder.as_str());
        cx.node.set_value(self.input.text.as_str());
        cx.node.add_action(accesskit::Action::Focus);
    }

    crate::impl_as_any!();
}
