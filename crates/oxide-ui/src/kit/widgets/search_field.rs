//! A search field (IntelliJ's find popups' and find bar's, D-191): the
//! query in a bordered box with, inside it, a magnifying glass at the start
//! (D-417; or a leading button in its place, search history), a clear
//! button while there's text, and icon toggles on the right (Match Case,
//! Words, Regex; Preserve Case for a replacement). A toggle that's on sits
//! on a blue square.
//!
//! `multiline()` (the find bar's, D-1097) adds IntelliJ's New Line button
//! before the toggles: it puts a line break in the text, and the field
//! grows a line for each, its buttons staying on the first.

use std::time::{Duration, Instant};

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};

use crate::kit::widgets::basic::ui_style;
use crate::kit::widgets::text_field::TextCallback;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, Widget};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

const BLINK: Duration = crate::theme::motion::CARET_BLINK;
pub const HEIGHT: f32 = 30.0;
/// A [`small`](SearchField::small) field's height.
pub const SMALL_HEIGHT: f32 = 26.0;
/// A button inside the field: its square and its icon.
const BTN: f32 = 22.0;
/// The magnifying glass's inset from the field's start, and the room from
/// it to the text (D-417).
const GLASS_X: f32 = 8.0;
const GLASS_GAP: f32 = 6.0;
const ICON: f32 = 16.0;
const GAP: f32 = 2.0;
/// A [`multiline`](SearchField::multiline) field's lines: each after the
/// first adds this much.
pub const LINE_H: f32 = 18.0;
/// The caret's height at most: the text line's (a 30 px field's).
const CARET_H: f32 = 16.0;
/// A toggle that's on (IntelliJ's selected inline button).
const ON: crate::theme::Token = theme::TOGGLE_ON;
const HOVER: crate::theme::Token = theme::TOGGLE_HOVER;

/// Called when a toggle changes: its index and state.
pub type ToggleCallback = Box<dyn FnMut(&mut EventCx, usize, bool)>;
/// Called when the leading icon is pressed (with its rect, for a popup).
pub type LeadingCallback = Box<dyn FnMut(&mut EventCx, Rect)>;
/// Whether an action goes to the field's owner instead (see
/// [`SearchField::pass_through`]).
pub type PassThrough = Box<dyn Fn(&crate::kit::Action, Caret) -> bool>;

/// Where the caret is, for an owner deciding about a key (D-317).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub at_start: bool,
    pub at_end: bool,
    pub selection: bool,
}

/// The parts that take a click.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Leading,
    Clear,
    /// A multi-line field's New Line.
    NewLine,
    Toggle(usize),
}

pub struct SearchField {
    /// Its focus border (D-276).
    focus: crate::kit::focus::FocusBorder,
    pub input: TextInput,
    pub placeholder: String,
    leading: Option<Icon>,
    /// Icon, tooltip, on.
    toggles: Vec<(Icon, String, bool)>,
    /// The query is bad (an invalid pattern): a red border.
    pub error: bool,
    on_change: Option<TextCallback>,
    on_toggle: Option<ToggleCallback>,
    on_leading: Option<LeadingCallback>,
    hover: Option<Part>,
    /// A press on the text: dragging selects (D-413).
    mouse: Option<crate::text_input::MouseSelect>,
    /// The text's lines as last drawn: the scale, and each line's first
    /// byte and its shaping.
    shaped: Option<(f32, Vec<(usize, ShapedLine)>)>,
    /// The lines it was last measured for (a multi-line field grows).
    lines: usize,
    blink_epoch: Instant,
    caret_rect: Option<Rect>,
    bounds: Rect,
    /// No frame or background (a popup's search row, D-317).
    bare: bool,
    /// Shorter (26 px): for toolbars and dense panes (D-432).
    small: bool,
    /// Recessed: the darker fill and border (D-432).
    dark: bool,
    /// A height of its own (a single line's), to line up with what's
    /// beside it, as a pull request's file filter with the files' headers.
    height: Option<f32>,
    /// Its frame's corner radius.
    radius: f32,
    pass: Option<PassThrough>,
}

impl SearchField {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            focus: Default::default(),
            input: TextInput::default(),
            placeholder: crate::i18n::tr_owned(placeholder.into()),
            leading: None,
            toggles: Vec::new(),
            error: false,
            on_change: None,
            on_toggle: None,
            on_leading: None,
            hover: None,
            mouse: None,
            shaped: None,
            lines: 1,
            blink_epoch: Instant::now(),
            caret_rect: None,
            bounds: Rect::default(),
            bare: false,
            small: false,
            dark: false,
            height: None,
            radius: 4.0,
            pass: None,
        }
    }

    /// Shorter: 26 px instead of 30, for toolbars and dense panes (D-432).
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// A single line's height of its own, and its frame's corner radius:
    /// for a field lined up with something beside it (a header's height).
    pub fn sized(mut self, height: f32, radius: f32) -> Self {
        self.height = Some(height);
        self.radius = radius;
        self
    }

    /// Recessed: a darker fill with a quieter border, for a field that sits
    /// on a panel, as the Git log's "Branch or tag" (D-432).
    pub fn dark(mut self) -> Self {
        self.dark = true;
        self
    }

    /// Line breaks allowed: a New Line button before the toggles puts one
    /// in, a paste keeps its lines, and the field grows a line for each
    /// (IntelliJ's find bar, D-1097).
    pub fn multiline(mut self) -> Self {
        self.input.multiline = true;
        self
    }

    /// Its lines (1 unless multi-line text has breaks).
    pub fn line_count(&self) -> usize {
        if self.input.multiline {
            self.input.text.matches('\n').count() + 1
        } else {
            1
        }
    }

    /// The height of its first line (a single-line field's).
    fn base_h(&self) -> f32 {
        match self.height {
            Some(h) => h,
            None if self.small => SMALL_HEIGHT,
            None => HEIGHT,
        }
    }

    /// Without a frame or background: the search row of a popup that
    /// draws its own (OpenIDEA's bare field, D-317).
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Actions `f` claims (given where the caret is) go to the field's
    /// owner, up the tree, instead of the field: → at the text's end
    /// opening what's selected in a list under it, say (D-317).
    pub fn pass_through(
        mut self,
        f: impl Fn(&crate::kit::Action, Caret) -> bool + 'static,
    ) -> Self {
        self.pass = Some(Box::new(f));
        self
    }

    /// A button at the start instead of the magnifying glass (e.g. search
    /// history), pressed with `f`. Without one the field shows a plain
    /// magnifying glass there, which takes no clicks (D-417).
    pub fn leading(mut self, icon: Icon, f: impl FnMut(&mut EventCx, Rect) + 'static) -> Self {
        self.leading = Some(icon);
        self.on_leading = Some(Box::new(f));
        self
    }

    /// A toggle at the end: its icon, tooltip and state.
    pub fn toggle(mut self, icon: Icon, tooltip: impl Into<String>, on: bool) -> Self {
        self.toggles.push((icon, tooltip.into(), on));
        self
    }

    pub fn on_toggle(mut self, f: impl FnMut(&mut EventCx, usize, bool) + 'static) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }

    pub fn on_change(mut self, f: impl FnMut(&mut EventCx, &str) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn text(&self) -> &str {
        &self.input.text
    }

    /// Replace the text, caret at the end (no `on_change`).
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text != self.input.text {
            self.input.set_text(text);
            // `lines` stays: the next edit compares with what was measured
            // (an owner setting the text reaches it through `get_mut`).
            self.shaped = None;
        }
    }

    /// Select `range` (bytes) of the text, the caret at its end.
    pub fn select(&mut self, range: std::ops::Range<usize>) {
        let end = range.end.min(self.input.text.len());
        self.input.anchor = Some(range.start.min(end));
        self.input.caret = end;
    }

    pub fn toggle_on(&self, i: usize) -> bool {
        self.toggles.get(i).is_some_and(|t| t.2)
    }

    pub fn set_toggle(&mut self, i: usize, on: bool) {
        if let Some(t) = self.toggles.get_mut(i) {
            t.2 = on;
        }
    }

    /// The rects of the parts, in `b`: leading icon, clear button (only
    /// with text), toggles right to left from the end.
    fn parts(&self, b: Rect) -> Vec<(Part, Rect)> {
        let y = b.y + (self.base_h() - BTN) / 2.0;
        let mut v = Vec::new();
        if self.leading.is_some() {
            v.push((Part::Leading, Rect::new(b.x + 4.0, y, BTN + 6.0, BTN)));
        }
        let mut x = b.x + b.w - 4.0;
        for i in (0..self.toggles.len()).rev() {
            x -= BTN;
            v.push((Part::Toggle(i), Rect::new(x, y, BTN, BTN)));
            x -= GAP;
        }
        if self.input.multiline {
            x -= BTN;
            v.push((Part::NewLine, Rect::new(x, y, BTN, BTN)));
            x -= GAP;
        }
        if !self.input.text.is_empty() {
            x -= 4.0 + BTN;
            v.push((Part::Clear, Rect::new(x, y, BTN, BTN)));
        }
        v
    }

    /// Where the text goes: between the leading icon and the buttons.
    fn text_rect(&self, b: Rect) -> Rect {
        let parts = self.parts(b);
        // After the leading button, or else the magnifying glass.
        let left = parts
            .iter()
            .find(|(p, _)| *p == Part::Leading)
            .map_or(b.x + GLASS_X + ICON + GLASS_GAP, |(_, r)| r.x + r.w + 4.0);
        let right = parts
            .iter()
            .filter(|(p, _)| *p != Part::Leading)
            .map(|(_, r)| r.x)
            .fold(b.x + b.w - 8.0, f32::min)
            - 4.0;
        Rect::new(left, b.y, (right - left).max(0.0), b.h)
    }

    /// The text's byte under `pos` (logical px): on the line at its
    /// height, at its x.
    fn byte_at(&self, pos: (f32, f32)) -> usize {
        let t = self.text_rect(self.bounds);
        match &self.shaped {
            Some((scale, lines)) if !lines.is_empty() => {
                let top = self.bounds.y + (self.base_h() - LINE_H) / 2.0;
                let i = (((pos.1 - top) / LINE_H).floor().max(0.0) as usize).min(lines.len() - 1);
                let (start, line) = &lines[i];
                (start + line.byte_for_x((pos.0 - t.x) * scale)).min(self.input.text.len())
            }
            _ => self.input.text.len(),
        }
    }

    fn part_at(&self, pos: (f32, f32)) -> Option<Part> {
        self.parts(self.bounds)
            .into_iter()
            .find(|(_, r)| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h)
            .map(|(p, _)| p)
    }

    fn edited(&mut self, cx: &mut EventCx) {
        cx.accessibility_changed();
        // A line more or fewer: a multi-line field's height changed.
        let n = self.line_count();
        if n != self.lines {
            self.lines = n;
            cx.set_needs_measure();
        }
        if let Some(f) = &mut self.on_change {
            f(cx, &self.input.text);
        }
    }
}

impl Widget for SearchField {
    /// The I-beam, but over its buttons.
    fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        self.parts(frame)
            .iter()
            .all(|(_, r)| pos.0 < r.x || pos.0 >= r.x + r.w || pos.1 < r.y || pos.1 >= r.y + r.h)
            .then_some(winit::window::CursorIcon::Text)
    }

    /// Its history hangs from its leading button: a click there only
    /// closes it (D-1132).
    fn is_dropdown_button(&self, frame: Rect, anchor: Rect) -> bool {
        self.parts(frame)
            .iter()
            .any(|&(p, r)| p == Part::Leading && crate::kit::same_rect(r, anchor))
    }

    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(self.base_h() + (self.line_count() - 1) as f32 * LINE_H),
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        match self.part_at(pos)? {
            Part::Leading => Some("Recent Searches".into()),
            Part::Clear => Some("Clear".into()),
            Part::NewLine => Some("New Line".into()),
            Part::Toggle(i) => self.toggles.get(i).map(|t| t.1.clone()),
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        let focused = cx.is_focused() && cx.is_window_focused();
        let (fill, border) = if self.dark {
            (theme::FIELD_DARK, theme::FIELD_DARK_BORDER)
        } else {
            (theme::FIELD, theme::CONTROL_BORDER)
        };
        if !self.bare {
            cx.scene
                .quad(Quad::fill(b, fill.get()).rounded(self.radius));
        }
        if self.bare {
        } else if self.error {
            // No match: red, focused or not.
            cx.scene.quad(
                Quad::fill(b, Color::TRANSPARENT)
                    .rounded(self.radius)
                    .border(2.0, theme::ERROR.get()),
            );
        } else {
            self.focus.draw(cx, b, self.radius, border.get());
        }
        let snap = |v: f32| (v * s).round() / s;
        // The magnifying glass, where there's no leading button: a sign of
        // what the field is for, not a control (D-417).
        if self.leading.is_none() {
            let at = (snap(b.x + GLASS_X), snap(b.y + (b.h - ICON) / 2.0));
            cx.text
                .paint_icon(cx.scene, crate::icons::general_search(), at, ICON, 1.0);
        }
        for (part, r) in self.parts(b) {
            let on = matches!(part, Part::Toggle(i) if self.toggle_on(i));
            let hovered = self.hover == Some(part);
            // A small field's fill is 1 px in on every side (20 px in its
            // 26 px; D-438); the button's hit area stays.
            let fill = if self.small {
                Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0)
            } else {
                r
            };
            if on {
                cx.scene.quad(Quad::fill(fill, ON.get()).rounded(4.0));
            } else if hovered && part != Part::Clear {
                cx.scene.quad(Quad::fill(fill, HOVER.get()).rounded(4.0));
            }
            // Clear: the tabs' round close button (a circle behind it when
            // hovered), D-199.
            let icon = match part {
                Part::Leading => self.leading.clone(),
                Part::Clear if hovered => Some(crate::icons::close_small_hovered().clone()),
                Part::Clear => Some(crate::icons::close_small().clone()),
                Part::NewLine => Some(crate::icons::inline_new_line().clone()),
                Part::Toggle(i) => self.toggles.get(i).map(|t| t.0.clone()),
            };
            if let Some(icon) = icon {
                let w = icon.size().0.min(r.w);
                let at = (snap(r.x + (r.w - w) / 2.0), snap(r.y + (r.h - ICON) / 2.0));
                cx.text.paint_icon(cx.scene, &icon, at, w, 1.0);
            }
        }
        // The text, clipped to its room: a line each (one unless the
        // field is multi-line), the first centred in the first row.
        let t = self.text_rect(b);
        let style = ui_style(theme::UI_FONT_SIZE);
        let (display, preedit, caret) = self.input.display();
        let base = self.base_h();
        cx.scene.push_clip(t);
        let mut lines: Vec<(usize, ShapedLine)> = Vec::new();
        // The caret's line and its x in it.
        let mut caret_at: Option<(usize, f32)> = None;
        if display.is_empty() {
            let l = cx
                .text
                .shape_line(&self.placeholder, &[], theme::TEXT_MUTED.get(), &style, s);
            let y = snap(b.y + (base - l.height / s) / 2.0);
            cx.text.paint_line(cx.scene, &l, (t.x, y));
            // The caret sits at the start of an empty field.
            caret_at = Some((0, 0.0));
        } else {
            let sel = preedit.is_none().then(|| self.input.selection()).flatten();
            let color = if focused {
                theme::SELECTION
            } else {
                theme::SELECTION_INACTIVE
            };
            let mut start = 0;
            for (i, text) in display.split('\n').enumerate() {
                let end = start + text.len();
                let l = cx
                    .text
                    .shape_line(text, &[], theme::UI_TEXT.get(), &style, s);
                let y = snap(b.y + (base - l.height / s) / 2.0 + i as f32 * LINE_H);
                // The selection (D-194), behind the text; a selected line
                // break shows as a sliver at the line's end.
                if let Some(r) = &sel
                    && r.start <= end
                    && r.end > start
                {
                    let local = r.start.max(start) - start..r.end.min(end) - start;
                    let h = l.height / s;
                    cx.scene.quad(Quad::fill(
                        crate::text_input::selection_rect(&l, s, (t.x, y), h, local),
                        color.get(),
                    ));
                }
                cx.text.paint_line(cx.scene, &l, (t.x, y));
                if let Some(r) = &preedit
                    && r.start >= start
                    && r.start <= end
                {
                    let x0 = t.x + l.x_for_byte(r.start - start) / s;
                    let x1 = t.x + l.x_for_byte(r.end.min(end) - start) / s;
                    cx.scene.quad(Quad::fill(
                        Rect::new(x0, b.y + base - 7.0 + i as f32 * LINE_H, x1 - x0, 1.0),
                        theme::TEXT.get(),
                    ));
                }
                if caret >= start && caret <= end {
                    caret_at = Some((i, l.x_for_byte(caret - start) / s));
                }
                lines.push((start, l));
                start = end + 1;
            }
        }
        if let Some((i, x)) = caret_at {
            // The text's height at most (a taller field's caret doesn't
            // grow with it), centred on the line.
            let h = (base - 14.0).min(CARET_H);
            let top = b.y + ((base - h) / 2.0).round() + i as f32 * LINE_H;
            let caret_rect = Rect::new(t.x + x, top, 1.5, h);
            self.caret_rect = Some(caret_rect);
            if focused {
                let phase = self.blink_epoch.elapsed().as_millis() / BLINK.as_millis();
                if phase.is_multiple_of(2) {
                    cx.scene.quad(Quad::fill(caret_rect, theme::CARET.get()));
                }
                cx.set_needs_display_at(self.blink_epoch + BLINK * (phase as u32 + 1));
            }
        }
        cx.scene.pop_clip();
        self.shaped = (!lines.is_empty()).then_some((s, lines));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let h = self.part_at(*pos);
                if h != self.hover {
                    self.hover = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown {
                pos, click_count, ..
            } => {
                cx.request_focus();
                match self.part_at(*pos) {
                    Some(Part::Leading) => {
                        let r = self
                            .parts(self.bounds)
                            .into_iter()
                            .find(|(p, _)| *p == Part::Leading)
                            .map_or(self.bounds, |(_, r)| r);
                        if let Some(f) = &mut self.on_leading {
                            f(cx, r);
                        }
                    }
                    Some(Part::Clear) => {
                        self.set_text("");
                        self.edited(cx);
                    }
                    Some(Part::NewLine) => {
                        self.input.insert("\n");
                        self.edited(cx);
                    }
                    Some(Part::Toggle(i)) => {
                        let on = !self.toggle_on(i);
                        self.set_toggle(i, on);
                        if let Some(f) = &mut self.on_toggle {
                            f(cx, i, on);
                        }
                    }
                    // The text: a click places the caret (⇧ extends), a
                    // double-click selects a word, a triple-click all.
                    None if self.input.preedit.is_none() => {
                        let at = self.byte_at(*pos);
                        let shift = cx.modifiers().shift_key();
                        self.mouse = Some(self.input.mouse_down(at, *pos, *click_count, shift));
                    }
                    None => {}
                }
                self.blink_epoch = Instant::now();
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } if self.mouse.is_some() => {
                let at = self.byte_at(*pos);
                if let Some(m) = &mut self.mouse
                    && self.input.mouse_drag(m, at, *pos)
                {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } => {
                self.mouse = None;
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
                    self.edited(cx);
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
        if let Some(f) = &self.pass {
            let i = &self.input;
            let caret = Caret {
                at_start: i.caret == 0,
                at_end: i.caret == i.text.len(),
                selection: i.selection().is_some(),
            };
            if f(action, caret) {
                return false;
            }
        }
        let result = self.input.perform(action);
        if result == InputResult::Ignored {
            return false;
        }
        self.blink_epoch = Instant::now();
        cx.set_needs_display();
        if result == InputResult::Edited {
            self.edited(cx);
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
        cx.node.set_role(accesskit::Role::SearchInput);
        cx.node.set_label(self.placeholder.as_str());
        cx.node.set_value(self.input.text.as_str());
        cx.node.add_action(accesskit::Action::Focus);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_sit_inside_and_the_text_between_them() {
        let mut f = SearchField::new("Find")
            .leading(crate::icons::inline_search_history().clone(), |_, _| {})
            .toggle(
                crate::icons::inline_match_case().clone(),
                "Match Case",
                false,
            )
            .toggle(crate::icons::inline_regex().clone(), "Regex", true);
        let b = Rect::new(0.0, 0.0, 400.0, HEIGHT);
        let parts = f.parts(b);
        assert_eq!(parts.len(), 3, "no clear button while empty");
        let last = parts.iter().find(|(p, _)| *p == Part::Toggle(1)).unwrap().1;
        assert_eq!(last.x, 400.0 - 4.0 - BTN, "the last toggle at the end");
        f.set_text("fetch");
        let parts = f.parts(b);
        assert!(parts.iter().any(|(p, _)| *p == Part::Clear));
        let t = f.text_rect(b);
        let clear = parts.iter().find(|(p, _)| *p == Part::Clear).unwrap().1;
        assert!(
            t.x + t.w <= clear.x,
            "the text stops before the clear button"
        );
        assert!(t.x >= 4.0 + BTN + 6.0, "and starts after the leading icon");
        assert!(f.toggle_on(1) && !f.toggle_on(0));
    }

    /// A multi-line field (D-1097): New Line sits before the toggles and
    /// puts a line break in; the field grows a line for each, its buttons
    /// staying on the first, and a click finds the line under it.
    #[test]
    fn a_multiline_field_grows_and_hit_tests_by_line() {
        let mut f = SearchField::new("Search").multiline().toggle(
            crate::icons::inline_regex().clone(),
            "Regex",
            false,
        );
        let b = Rect::new(0.0, 0.0, 300.0, HEIGHT);
        let parts = f.parts(b);
        let new_line = parts.iter().find(|(p, _)| *p == Part::NewLine).unwrap().1;
        let regex = parts.iter().find(|(p, _)| *p == Part::Toggle(0)).unwrap().1;
        assert!(
            new_line.x + new_line.w <= regex.x,
            "New Line before the toggles"
        );
        assert_eq!(f.style().size.height, Dimension::length(HEIGHT));
        f.input.insert("ab");
        f.input.insert("\n");
        f.input.insert("cd");
        assert_eq!(f.line_count(), 2);
        assert_eq!(f.style().size.height, Dimension::length(HEIGHT + LINE_H));
        let tall = Rect::new(0.0, 0.0, 300.0, HEIGHT + LINE_H);
        let y = |r: Rect| r.y;
        assert_eq!(
            f.parts(tall).iter().map(|(_, r)| y(*r)).fold(0.0, f32::max),
            (HEIGHT - BTN) / 2.0,
            "the buttons stay on the first line"
        );
        // Lay the lines out as drawn: a click on the second line lands in
        // it.
        let mut ts = oxide_render::TextSystem::new();
        let style = ui_style(theme::UI_FONT_SIZE);
        let lines = ["ab", "cd"]
            .iter()
            .scan(0, |at, t| {
                let start = *at;
                *at += t.len() + 1;
                Some((
                    start,
                    ts.shape_line(t, &[], theme::UI_TEXT.get(), &style, 1.0),
                ))
            })
            .collect();
        f.shaped = Some((1.0, lines));
        f.bounds = tall;
        let t = f.text_rect(tall);
        assert_eq!(f.byte_at((t.x, HEIGHT / 2.0)), 0, "the first line");
        assert_eq!(f.byte_at((t.x, HEIGHT / 2.0 + LINE_H)), 3, "the second");
        assert_eq!(f.byte_at((t.x + 200.0, HEIGHT + LINE_H - 1.0)), 5);
        // A one-line field has no New Line.
        let one = SearchField::new("Find");
        assert!(!one.parts(b).iter().any(|(p, _)| *p == Part::NewLine));
        assert_eq!(one.line_count(), 1);
    }

    /// Without a leading button the field shows a magnifying glass, and
    /// the text starts after it; the glass isn't a part (no hover, no
    /// tooltip, no click), unlike a leading button (D-417).
    #[test]
    fn a_plain_field_has_a_magnifying_glass_that_takes_no_clicks() {
        let b = Rect::new(0.0, 0.0, 300.0, HEIGHT);
        let mut f = SearchField::new("Filter");
        f.bounds = b;
        assert!(f.parts(b).is_empty(), "nothing to click while empty");
        let t = f.text_rect(b);
        assert_eq!(t.x, GLASS_X + ICON + GLASS_GAP, "the text after the glass");
        let glass = (GLASS_X + ICON / 2.0, HEIGHT / 2.0);
        assert_eq!(f.part_at(glass), None);
        assert_eq!(f.tooltip(glass), None, "no tooltip on the glass");

        let mut h = SearchField::new("Find")
            .leading(crate::icons::inline_search_history().clone(), |_, _| {});
        h.bounds = b;
        assert_eq!(
            h.part_at(glass),
            Some(Part::Leading),
            "a leading button is one"
        );
    }
}
