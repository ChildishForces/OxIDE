//! Editable text field (`NSTextField`), with IME and a blinking caret.
//!
//! Text longer than the field (D-407): a one-line field scrolls sideways
//! to keep the caret in view (and a trackpad scrolls it); it goes back to
//! the start when it loses focus, as AppKit's does. A `multiline()` field
//! wraps its text instead and grows a line at a time up to `max_lines`,
//! then scrolls up and down; Up and Down move between its lines. The text
//! is still one paragraph (a paste's line breaks become spaces).

use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

const BLINK: Duration = crate::theme::motion::CARET_BLINK;
const PAD: f32 = 8.0;
/// A one-line field's height, and a [`small`](TextField::small) one's.
const HEIGHT: f32 = 28.0;
const SMALL_HEIGHT: f32 = 24.0;
/// How far the clip reaches into the padding: scrolled text shows to
/// here, so a cut-off glyph says there's more.
const CLIP_INSET: f32 = 3.0;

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
    /// Wrap and grow (D-407): up to this many lines (`None`: one line,
    /// scrolling sideways).
    multiline: Option<usize>,
    /// How far the text is scrolled (logical px, whole device pixels):
    /// sideways for one line, down for several.
    scroll: f32,
    /// Bring the caret into view at the next draw (it moved, or the text
    /// changed), rather than keeping where a trackpad scrolled to.
    follow: bool,
    /// The row height and the text's extent from the last draw (logical
    /// px): its width for one line, its height for several.
    row_h: f32,
    extent: f32,
    /// A press's selecting, for the drag after it (D-413).
    mouse: Option<crate::text_input::MouseSelect>,
    /// Shorter (24 px a line): for toolbars and dense panes (D-432).
    small: bool,
    /// Recessed: the darker fill and border (D-432).
    dark: bool,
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
            multiline: None,
            scroll: 0.0,
            follow: false,
            row_h: 0.0,
            extent: 0.0,
            mouse: None,
            small: false,
            dark: false,
        }
    }

    /// Shorter: 24 px a line instead of 28, for toolbars and dense panes
    /// (D-432).
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Recessed: a darker fill with a quieter border, for a field that sits
    /// on a panel rather than in a form (D-432).
    pub fn dark(mut self) -> Self {
        self.dark = true;
        self
    }

    /// A one-line field's height.
    fn height(&self) -> f32 {
        if self.small { SMALL_HEIGHT } else { HEIGHT }
    }

    /// Wrap the text and grow a line at a time, up to 6 lines, then
    /// scroll (D-407).
    pub fn multiline(self) -> Self {
        self.max_lines(6)
    }

    /// [`multiline`](Self::multiline), growing up to `n` lines.
    pub fn max_lines(mut self, n: usize) -> Self {
        self.multiline = Some(n.max(1));
        self
    }

    pub fn is_multiline(&self) -> bool {
        self.multiline.is_some()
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
            // The owner's text, not an edit: nothing to undo into.
            self.input.set_text(text);
            self.shaped = None;
            self.follow = true;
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
        self.follow = true;
    }

    /// The padding above and below the text: a one-line field's text is
    /// centred in its height, and each line of a taller one adds a row.
    fn pad_y(&self) -> f32 {
        ((self.height() - self.row_h) / 2.0).max(0.0)
    }

    /// Where the text's first row starts (logical px), scrolled.
    fn text_origin(&self, b: Rect) -> (f32, f32) {
        match self.multiline {
            Some(_) => (b.x + PAD, b.y + self.pad_y() - self.scroll),
            None => (b.x + PAD - self.scroll, b.y),
        }
    }

    /// The text's byte under `pos` (logical px).
    fn byte_at(&self, b: Rect, pos: (f32, f32)) -> usize {
        let (ox, oy) = self.text_origin(b);
        match &self.shaped {
            Some((scale, line)) => {
                let at = if self.multiline.is_some() {
                    let y = ((pos.1 - oy) * scale).clamp(0.0, (line.height - 1.0).max(0.0));
                    line.byte_at((pos.0 - ox) * scale, y)
                } else {
                    line.byte_for_x((pos.0 - ox) * scale)
                };
                at.min(self.input.text.len())
            }
            None => self.input.text.len(),
        }
    }

    /// The caret moved, or the text changed: show the caret, and (when
    /// wrapping) measure again, since the lines may have changed.
    fn moved(&mut self, cx: &mut EventCx, edited: bool) {
        self.follow = true;
        if edited && self.multiline.is_some() {
            cx.set_needs_measure();
        }
    }

    /// Up or Down in a wrapped field: the same x on the line above or
    /// below, or the start or end from the first or last line.
    fn move_line(&mut self, down: bool, extend: bool) -> bool {
        let Some((_, line)) = &self.shaped else {
            return false;
        };
        let (x, top, bottom) = line.caret_at(self.input.caret);
        let to = if down {
            if bottom >= line.height - 0.5 {
                self.input.text.len()
            } else {
                line.byte_at(x, bottom + 1.0)
            }
        } else if top <= 0.5 {
            0
        } else {
            line.byte_at(x, top - 1.0)
        };
        self.input.move_to(to.min(self.input.text.len()), extend);
        true
    }

    /// Keep the scroll within the text, and (after a move) the caret in
    /// view: `caret` and `caret_end` are its extent along the scrolling
    /// axis, `view` how much of that axis shows.
    fn settle_scroll(&mut self, caret: f32, caret_end: f32, view: f32, scale: f32) {
        if self.follow {
            if caret_end - self.scroll > view {
                self.scroll = caret_end - view;
            }
            if caret - self.scroll < 0.0 {
                self.scroll = caret;
            }
        }
        let max = (self.extent - view).max(0.0);
        self.scroll = ((self.scroll.clamp(0.0, max)) * scale).round() / scale;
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
                height: if self.multiline.is_some() {
                    Dimension::auto()
                } else {
                    Dimension::length(self.height())
                },
            },
            flex_shrink: 1.0,
            ..Default::default()
        }
    }

    /// A wrapping field: as tall as its lines (up to its most), at the
    /// width it's given. A one-line field's size is its style's.
    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        // Its own width if set (a length), else what it's given.
        let w = self.width.into_option().or(width).unwrap_or(220.0);
        let Some(most) = self.multiline else {
            return (w, self.height());
        };
        let s = cx.scale;
        let style = ui_style(theme::UI_FONT_SIZE);
        let line = cx.text.shape_block(
            &self.input.text,
            &[],
            theme::TEXT.get(),
            &style,
            s,
            (w - 2.0 * PAD).max(1.0),
        );
        let (top, bottom) = line.line_box(0);
        let row = (bottom - top) / s;
        let rows = line.row_count().min(most) as f32;
        (w, (self.height() + (rows - 1.0) * row).ceil())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let focused = cx.is_focused() && cx.is_window_focused();
        let (fill, border) = if self.dark {
            (theme::FIELD_DARK, theme::FIELD_DARK_BORDER)
        } else {
            (theme::FIELD, theme::FIELD_BORDER)
        };
        cx.scene.quad(Quad::fill(b, fill.get()).rounded(4.0));
        self.focus.draw(cx, b, 4.0, border.get());
        let style = ui_style(theme::UI_FONT_SIZE);
        let (display, preedit, caret) = self.input.display();
        let wrap = self.multiline.is_some();
        let inner_w = (b.w - 2.0 * PAD).max(1.0);
        let placeholder = display.is_empty() && !focused;
        let (text, color) = if placeholder {
            (self.placeholder.as_str(), theme::TEXT_MUTED.get())
        } else {
            (display.as_str(), theme::TEXT.get())
        };
        let l = if wrap {
            cx.text.shape_block(text, &[], color, &style, s, inner_w)
        } else {
            cx.text.shape_line(text, &[], color, &style, s)
        };
        let (top0, bottom0) = l.line_box(0);
        self.row_h = (bottom0 - top0) / s;
        // Scroll: keep the caret in view after it moves, and the text in
        // its bounds always (a trackpad's scroll is kept otherwise).
        let (cx_px, ctop, cbottom) = l.caret_at(caret);
        if placeholder || (!wrap && !cx.is_focused()) {
            // Unfocused, a one-line field shows its start, as AppKit's.
            self.scroll = 0.0;
        } else if wrap {
            self.extent = l.height / s;
            let view = b.h - 2.0 * self.pad_y();
            self.settle_scroll(ctop / s, cbottom / s, view, s);
        } else {
            // Room for the caret after the last glyph.
            self.extent = l.width / s + 1.5;
            self.settle_scroll(cx_px / s, cx_px / s + 1.5, inner_w, s);
        }
        self.follow = false;
        let (ox, oy) = self.text_origin(b);
        let y = if wrap {
            oy
        } else {
            b.y + (b.h - l.height / s) / 2.0
        };
        let clip = if wrap {
            // The rows' area (a pixel spare for descenders): a row
            // scrolled past it doesn't show a sliver in the padding.
            let p = self.pad_y() - 1.0;
            Rect::new(b.x + 2.0, b.y + p, b.w - 4.0, b.h - 2.0 * p)
        } else {
            Rect::new(b.x + CLIP_INSET, b.y, b.w - 2.0 * CLIP_INSET, b.h)
        };
        cx.scene.push_clip(clip);
        if !placeholder {
            // The selection (D-194), behind the text, row by row.
            if preedit.is_none()
                && let Some(r) = self.input.selection()
            {
                let color = if focused {
                    theme::SELECTION
                } else {
                    theme::SELECTION_INACTIVE
                };
                for (x0, x1, top, bottom) in l.spans(r.start, r.end) {
                    let (top, h) = if wrap {
                        (y + top / s, (bottom - top) / s)
                    } else {
                        (y, l.height / s)
                    };
                    cx.scene.quad(Quad::fill(
                        Rect::new(ox + x0 / s, top, ((x1 - x0) / s).max(1.0), h),
                        color.get(),
                    ));
                }
            }
        }
        cx.text.paint_line(cx.scene, &l, (ox, y));
        if let Some(r) = preedit {
            // The composition's underline, under each row it covers.
            for (x0, x1, _, bottom) in l.spans(r.start, r.end) {
                let under = if wrap {
                    y + bottom / s - 2.0
                } else {
                    b.y + b.h - 7.0
                };
                cx.scene.quad(Quad::fill(
                    Rect::new(ox + x0 / s, under, (x1 - x0) / s, 1.0),
                    theme::TEXT.get(),
                ));
            }
        }
        if placeholder {
            self.caret_rect = None;
        } else {
            let x = ox + cx_px / s;
            let caret_rect = if wrap {
                Rect::new(x, y + ctop / s + 1.0, 1.5, (cbottom - ctop) / s - 2.0)
            } else {
                Rect::new(x, b.y + 6.0, 1.5, b.h - 12.0)
            };
            self.caret_rect = Some(caret_rect);
            if focused {
                // Blink: draw in even phases, and ask to redraw at the
                // next phase change.
                let phase = self.blink_epoch.elapsed().as_millis() / BLINK.as_millis();
                if phase.is_multiple_of(2) {
                    cx.scene.quad(Quad::fill(caret_rect, theme::CARET.get()));
                }
                cx.set_needs_display_at(self.blink_epoch + BLINK * (phase as u32 + 1));
            }
        }
        cx.scene.pop_clip();
        self.shaped = (!placeholder).then_some((s, l));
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
                    let at = self.byte_at(cx.bounds(), *pos);
                    let shift = cx.modifiers().shift_key();
                    self.mouse = Some(self.input.mouse_down(at, *pos, *click_count, shift));
                }
                self.blink_epoch = Instant::now();
                self.follow = true;
                cx.set_needs_display();
                true
            }
            // A drag selects by what the press did: characters, words
            // (after a double-click), everything (a triple); a click's
            // jitter changes nothing (D-413).
            Event::MouseDragged { pos } => {
                if self.input.preedit.is_none() {
                    let at = self.byte_at(cx.bounds(), *pos);
                    if let Some(m) = &mut self.mouse
                        && self.input.mouse_drag(m, at, *pos)
                    {
                        self.follow = true;
                        cx.set_needs_display();
                    }
                }
                true
            }
            Event::MouseUp { .. } => {
                self.mouse = None;
                true
            }
            // A trackpad scrolls text that doesn't fit: sideways for one
            // line, up and down for several. Otherwise it goes on to
            // what holds the field.
            Event::Scroll { dx, dy, .. } => {
                let b = cx.bounds();
                let (delta, view) = if self.multiline.is_some() {
                    (*dy, b.h - 2.0 * self.pad_y())
                } else {
                    (*dx, b.w - 2.0 * PAD)
                };
                let max = (self.extent - view).max(0.0);
                if max <= 0.0 || delta == 0.0 {
                    return false;
                }
                let s = cx.scale();
                let to = ((self.scroll + delta).clamp(0.0, max) * s).round() / s;
                if to != self.scroll {
                    self.scroll = to;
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
                self.moved(cx, result == InputResult::Edited);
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
                // Unfocused, a one-line field shows its start again.
                if matches!(event, Event::FocusLost) && self.multiline.is_none() {
                    self.scroll = 0.0;
                } else {
                    self.follow = true;
                }
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &crate::kit::Action) -> bool {
        use crate::kit::actions::*;
        let vertical = [MOVE_UP, MOVE_DOWN, MOVE_UP_SEL, MOVE_DOWN_SEL].contains(action);
        let result = if self.multiline.is_some() && vertical && self.input.preedit.is_none() {
            let down = *action == MOVE_DOWN || *action == MOVE_DOWN_SEL;
            let extend = *action == MOVE_UP_SEL || *action == MOVE_DOWN_SEL;
            if self.move_line(down, extend) {
                InputResult::Changed
            } else {
                InputResult::Ignored
            }
        } else {
            self.input.perform(action)
        };
        if result == InputResult::Ignored {
            return false;
        }
        self.blink_epoch = Instant::now();
        self.moved(cx, result == InputResult::Edited);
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
        use crate::kit::actions::*;
        TextInput::validates(action)
            || (self.multiline.is_some()
                && [MOVE_UP, MOVE_DOWN, MOVE_UP_SEL, MOVE_DOWN_SEL].contains(action))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::widgets::Panel;
    use crate::kit::{WidgetId, WidgetTree, actions};

    const LONG: &str =
        "a sentence far too long for the field it was typed into, and then some more words";

    fn field(f: TextField) -> (WidgetTree, WidgetId, oxide_render::TextSystem) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style {
            flex_direction: taffy::FlexDirection::Column,
            align_items: taffy::AlignItems::FLEX_START,
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, f);
        tree.set_focus(Some(id));
        let text = oxide_render::TextSystem::new();
        (tree, id, text)
    }

    fn frame(tree: &mut WidgetTree, text: &mut oxide_render::TextSystem) {
        tree.layout((600.0, 400.0), 2.0, text);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.invalidate_all();
        tree.paint(&mut scene, text);
    }

    fn get(tree: &mut WidgetTree, id: WidgetId) -> &mut TextField {
        tree.get_mut_quiet::<TextField>(id).unwrap()
    }

    /// A line longer than the field scrolls to keep the caret in view,
    /// back to the start for the start, and shows its start again when
    /// the field loses focus.
    #[test]
    fn a_long_line_scrolls_to_keep_the_caret_in_view() {
        let mut f = TextField::new("Name").width(120.0);
        f.set_text(LONG);
        let (mut tree, id, mut text) = field(f);
        frame(&mut tree, &mut text);
        let b = tree.frame(id);
        let fd = get(&mut tree, id);
        assert!(fd.scroll > 0.0, "scrolled to the caret at the end");
        let c = fd.caret_rect.unwrap();
        assert!(
            c.x >= b.x && c.x + c.w <= b.x + b.w,
            "caret in view: {c:?} in {b:?}"
        );
        assert_eq!(
            fd.scroll * 2.0,
            (fd.scroll * 2.0).round(),
            "whole device px"
        );

        tree.perform_action(&actions::MOVE_TO_BEGINNING_OF_LINE);
        frame(&mut tree, &mut text);
        assert_eq!(get(&mut tree, id).scroll, 0.0, "back to the start");

        tree.perform_action(&actions::MOVE_TO_END_OF_LINE);
        frame(&mut tree, &mut text);
        assert!(get(&mut tree, id).scroll > 0.0);
        tree.set_focus(None);
        frame(&mut tree, &mut text);
        assert_eq!(get(&mut tree, id).scroll, 0.0, "unfocused: its start");
    }

    /// Through the tree, as a user does it: a double-click selects a word
    /// and a triple-click everything, and both survive the pointer's
    /// twitch and the release; ⌘Z undoes what was typed.
    #[test]
    fn multi_clicks_hold_their_selection_and_cmd_z_undoes() {
        use winit::event::MouseButton::Left;
        let mut f = TextField::new("Name").width(300.0);
        f.set_text("alpha beta gamma");
        let (mut tree, id, mut text) = field(f);
        frame(&mut tree, &mut text);
        let b = tree.frame(id);
        // The middle of "beta": past "alpha " in the shaped line.
        let x = {
            let fd = get(&mut tree, id);
            let (s, line) = fd.shaped.as_ref().unwrap();
            fd.text_origin(b).0 + line.x_for_byte(8) / s
        };
        let at = (x, b.y + b.h / 2.0);
        for clicks in [1, 2] {
            tree.mouse_down(at, Left, clicks);
            tree.mouse_up(at, Left);
        }
        // The pointer twitches with the button down, then lets go.
        tree.mouse_down(at, Left, 2);
        tree.mouse_moved((at.0 + 1.0, at.1));
        tree.mouse_up((at.0 + 1.0, at.1), Left);
        assert_eq!(
            get(&mut tree, id).input.selection(),
            Some(6..10),
            "the word"
        );
        tree.mouse_down(at, Left, 3);
        tree.mouse_moved((at.0 + 1.0, at.1 + 1.0));
        tree.mouse_up((at.0 + 1.0, at.1 + 1.0), Left);
        assert_eq!(
            get(&mut tree, id).input.selection(),
            Some(0..16),
            "everything"
        );

        tree.key_event(&Event::Ime(winit::event::Ime::Commit("x".into())));
        assert_eq!(get(&mut tree, id).text(), "x");
        assert_eq!(
            tree.validate_action(&actions::UNDO),
            Some(id),
            "the field takes ⌘Z"
        );
        tree.perform_action(&actions::UNDO);
        assert_eq!(get(&mut tree, id).text(), "alpha beta gamma", "⌘Z");
    }

    /// Text that fits doesn't scroll, wherever the caret is.
    #[test]
    fn text_that_fits_never_scrolls() {
        let mut f = TextField::new("Name").width(220.0);
        f.set_text("short");
        let (mut tree, id, mut text) = field(f);
        frame(&mut tree, &mut text);
        assert_eq!(get(&mut tree, id).scroll, 0.0);
    }

    /// A wrapping field grows a line at a time as text is typed, up to its
    /// most, then scrolls to keep the caret in view.
    #[test]
    fn a_multiline_field_grows_a_line_at_a_time_up_to_its_most() {
        let (mut tree, id, mut text) = field(TextField::new("Message").width(160.0).max_lines(3));
        frame(&mut tree, &mut text);
        assert_eq!(tree.frame(id).h, HEIGHT, "one line to start");
        let mut heights = vec![HEIGHT];
        for word in LONG.split(' ') {
            tree.key_event(&Event::Ime(winit::event::Ime::Commit(format!("{word} "))));
            frame(&mut tree, &mut text);
            let h = tree.frame(id).h;
            if h != *heights.last().unwrap() {
                heights.push(h);
            }
        }
        assert_eq!(
            heights.len(),
            3,
            "one, two, three lines, then no taller: {heights:?}"
        );
        let row = heights[1] - heights[0];
        assert!(
            row > 10.0 && (heights[2] - heights[1] - row).abs() <= 1.0,
            "a row each"
        );
        let b = tree.frame(id);
        let fd = get(&mut tree, id);
        assert!(fd.scroll > 0.0, "past three lines it scrolls");
        let c = fd.caret_rect.unwrap();
        assert!(
            c.y >= b.y && c.y + c.h <= b.y + b.h,
            "caret in view: {c:?} in {b:?}"
        );
    }

    /// Up and Down move between a wrapped field's lines; Up on the first
    /// line goes to the start, Down on the last to the end.
    #[test]
    fn up_and_down_move_between_wrapped_lines() {
        let mut f = TextField::new("Message").width(160.0).max_lines(6);
        f.set_text(LONG);
        let (mut tree, id, mut text) = field(f);
        frame(&mut tree, &mut text);
        let row_of = |tree: &mut WidgetTree, id| {
            let fd = get(tree, id);
            let (_, line) = fd.shaped.as_ref().unwrap();
            line.caret_at(fd.input.caret).1
        };
        let last = row_of(&mut tree, id);
        tree.perform_action(&actions::MOVE_UP);
        frame(&mut tree, &mut text);
        let up = row_of(&mut tree, id);
        assert!(up < last, "a line up");
        assert!(get(&mut tree, id).input.caret < LONG.len());
        tree.perform_action(&actions::MOVE_DOWN);
        frame(&mut tree, &mut text);
        assert_eq!(row_of(&mut tree, id), last, "and down again");
        for _ in 0..10 {
            tree.perform_action(&actions::MOVE_UP);
            frame(&mut tree, &mut text);
        }
        assert_eq!(
            get(&mut tree, id).input.caret,
            0,
            "up from the first line: the start"
        );
    }
}
