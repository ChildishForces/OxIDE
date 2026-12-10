//! Editable text field (`NSTextField`), with IME and a blinking caret.
//!
//! Text longer than the field (D-407): a one-line field scrolls sideways
//! to keep the caret in view (and a trackpad scrolls it); it goes back to
//! the start when it loses focus, as AppKit's does. A `multiline()` field
//! wraps its text instead and grows a line at a time up to `max_lines`,
//! then scrolls up and down; Up and Down move between its lines. The text
//! is still one paragraph (a paste's line breaks become spaces).
//!
//! A number field (`number`, D-561): a stepper in the box's right end,
//! behind a separator, an up chevron over a down one. A click on one steps
//! the number; a drag up or down along the stepper scrubs it (Shift for
//! finer); ↑ and ↓ step it from the keyboard. Values are kept in a range
//! and rounded for an integer field; `on_change` gets the new text.
//!
//! Completion (`completions`, D-648): as the word before the caret
//! changes (or on ⌃Space) a list opens under the field with what it may
//! become; ↑↓ and Enter (or a click) put one in place of the word, and
//! the choice's own callback runs. Escape, or typing a word with none,
//! closes it.

use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::window::CursorIcon;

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

/// One of a field's completions (D-648): what its list shows, the word it
/// puts in, and what else choosing it does.
#[derive(Clone)]
pub struct Completion {
    pub item: crate::kit::widgets::PopupItem,
    pub insert: String,
    pub on_pick: Option<std::rc::Rc<dyn Fn()>>,
}

/// A field's completions for the word before its caret.
pub type Completions = std::rc::Rc<dyn Fn(&str) -> Vec<Completion>>;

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
    /// A multiline field's least height, in lines (a comment box's room
    /// to write before it grows).
    min_lines: usize,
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
    /// A number field's stepper (D-561).
    stepper: Option<Stepper>,
    /// Its completions (D-648), and their list while it shows.
    completions: Option<Completions>,
    lookup: Option<crate::kit::WidgetId>,
    /// A password's field (D-819): `*` shown for the text, which can't be
    /// copied or cut, and isn't read out.
    secure: bool,
}

/// A number field's stepper and its range (D-561).
#[derive(Clone, Copy, Debug)]
struct Stepper {
    step: f32,
    min: f32,
    max: f32,
    integer: bool,
    /// Decimals shown at most (3 unless set).
    decimals: u8,
    /// A press on it: where, the number then, which half, and whether
    /// it's become a drag.
    press: Option<(f32, f32, bool, bool)>,
    /// The pointer is over it, so the up-and-down cursor shows.
    hover: bool,
}

/// The stepper's column, at the box's right.
const STEPPER_W: f32 = 18.0;

impl TextField {
    pub fn new(placeholder: impl Into<String>) -> Self {
        Self {
            focus: Default::default(),
            input: TextInput::default(),
            placeholder: crate::i18n::tr_owned(placeholder.into()),
            on_change: None,
            shaped: None,
            blink_epoch: Instant::now(),
            caret_rect: None,
            width: Dimension::auto(),
            multiline: None,
            min_lines: 1,
            scroll: 0.0,
            follow: false,
            row_h: 0.0,
            extent: 0.0,
            mouse: None,
            small: false,
            dark: false,
            stepper: None,
            completions: None,
            lookup: None,
            secure: false,
        }
    }

    /// Complete the word before the caret (D-648) from `f`.
    pub fn completions(mut self, f: Completions) -> Self {
        self.completions = Some(f);
        self
    }

    pub fn set_completions(&mut self, f: Option<Completions>) {
        self.completions = f;
    }

    /// The word before the caret (letters, digits, `_`), as bytes.
    fn word_before_caret(&self) -> std::ops::Range<usize> {
        let text = &self.input.text;
        let end = self.input.caret.min(text.len());
        let start = text[..end]
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
            .last()
            .map_or(end, |(i, _)| i);
        start..end
    }

    fn close_lookup(&mut self, cx: &mut EventCx) {
        if let Some(o) = self.lookup.take()
            && cx.is_overlay(o)
        {
            cx.close_overlay(o);
        }
    }

    /// The list for the word before the caret, again (`force`: even for
    /// no word, ⌃Space's); closed when there's nothing to offer.
    fn refresh_lookup(&mut self, cx: &mut EventCx, force: bool) {
        use crate::kit::widgets::{Popup, PopupList};
        use crate::kit::{OverlayOptions, Placement};
        let Some(f) = self.completions.clone() else {
            return;
        };
        let word = self.word_before_caret();
        let prefix = self.input.text[word.clone()].to_string();
        let items = if prefix.is_empty() && !force {
            Vec::new()
        } else {
            f(&prefix)
        };
        self.close_lookup(cx);
        if items.is_empty() {
            return;
        }
        let overlay = cx.show_overlay(
            Popup::default(),
            cx.bounds(),
            OverlayOptions {
                placement: Placement::Below,
                gap: 2.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let me = cx.id();
        let rows: Vec<crate::kit::widgets::PopupItem> = items
            .iter()
            .map(|c| {
                let mut i = c.item.clone();
                if i.matches.is_empty()
                    && !prefix.is_empty()
                    && i.label.to_lowercase().starts_with(&prefix.to_lowercase())
                {
                    i.matches = std::iter::once(0..prefix.len()).collect();
                }
                i
            })
            .collect();
        let mut list = PopupList::new(rows, 0)
            .ui_font()
            .max_rows(10)
            .on_accept(move |cx, i| {
                let Some(c) = items.get(i).cloned() else {
                    return;
                };
                // The word replaced, the owner told (its callback taken
                // out while it runs, as `cx` is needed).
                let told = cx.widget_mut::<TextField>(me).and_then(|f| {
                    f.lookup = None;
                    let w = f.word_before_caret();
                    let mut text = f.input.text.clone();
                    text.replace_range(w.clone(), &c.insert);
                    let caret = w.start + c.insert.len();
                    f.input.set_text(text);
                    f.input.caret = caret;
                    f.input.anchor = None;
                    f.follow = true;
                    f.on_change.take().map(|cb| (cb, f.input.text.clone()))
                });
                if let Some((mut cb, text)) = told {
                    cb(cx, &text);
                    if let Some(f) = cx.widget_mut::<TextField>(me) {
                        f.on_change = Some(cb);
                    }
                }
                if let Some(r) = cx.widget_frame(me) {
                    cx.invalidate(r);
                }
                if let Some(p) = &c.on_pick {
                    p();
                }
            });
        list.overlay = Some(overlay);
        cx.add_child(overlay, list);
        self.lookup = Some(overlay);
    }

    /// A number field (D-561): `value` in the field, and a stepper that
    /// moves it by `step` (a click), or scrubs it (a drag). Unbounded and
    /// fractional until `range` and `integer` say otherwise.
    pub fn number(value: f32, step: f32) -> Self {
        let mut f = Self::new("0");
        f.stepper = Some(Stepper {
            step: if step > 0.0 { step } else { 1.0 },
            min: f32::NEG_INFINITY,
            max: f32::INFINITY,
            integer: false,
            decimals: 3,
            press: None,
            hover: false,
        });
        f.set_text(format_number(value, false, 3));
        f
    }

    /// A number field's range: values outside it are brought in.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        if let Some(st) = &mut self.stepper {
            (st.min, st.max) = (min.min(max), max.max(min));
        }
        self
    }

    /// A number field of whole numbers.
    pub fn integer(mut self) -> Self {
        if let Some(st) = &mut self.stepper {
            st.integer = true;
        }
        let v = self.number_value();
        self.set_text(format_number(v, true, 0));
        self
    }

    /// A number field showing at most `n` decimals (3 by default).
    pub fn decimals(mut self, n: u8) -> Self {
        if let Some(st) = &mut self.stepper {
            st.decimals = n;
        }
        let v = self.number_value();
        self.show_number(v);
        self
    }

    /// Show `v` in a number field (kept in range, whole if it's an integer
    /// field), without calling `on_change`: the owner set it.
    pub fn show_number(&mut self, v: f32) {
        let (v, integer, decimals) = match self.stepper {
            Some(st) => (v.clamp(st.min, st.max), st.integer, st.decimals),
            None => (v, false, 3),
        };
        let text = format_number(v, integer, decimals);
        if text != self.input.text {
            self.set_text(text);
        }
    }

    /// A number field's number (its text read; 0 if it isn't one).
    pub fn number_value(&self) -> f32 {
        self.input.text.trim().parse().unwrap_or(0.0)
    }

    /// The box minus the stepper's column: where the text goes.
    fn text_box(&self, b: Rect) -> Rect {
        match self.stepper {
            Some(_) => Rect::new(b.x, b.y, (b.w - STEPPER_W).max(1.0), b.h),
            None => b,
        }
    }

    fn stepper_rect(&self, b: Rect) -> Option<Rect> {
        self.stepper
            .map(|_| Rect::new(b.x + b.w - STEPPER_W, b.y, STEPPER_W, b.h))
    }

    /// The number set to `v` (kept in range, rounded if whole), its text
    /// replaced and `on_change` told.
    fn set_number(&mut self, cx: &mut EventCx, v: f32) {
        let Some(st) = self.stepper else {
            return;
        };
        let mut v = v.clamp(st.min, st.max);
        if st.integer {
            v = v.round();
        }
        let text = format_number(v, st.integer, st.decimals);
        if text == self.input.text {
            return;
        }
        self.set_text(text);
        cx.set_needs_display();
        cx.accessibility_changed();
        if let Some(f) = &mut self.on_change {
            f(cx, &self.input.text);
        }
    }

    /// Shorter: 24 px a line instead of 28, for toolbars and dense panes
    /// (D-432).
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// A password's field (D-819): its text shown as `*`s (one a byte,
    /// so places in it stay the text's), never copied, cut or read out.
    pub fn secure(mut self) -> Self {
        self.secure = true;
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

    /// A multiline field at least `n` lines tall, empty or not.
    pub fn min_lines(mut self, n: usize) -> Self {
        self.min_lines = n.max(1);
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

    /// The selection (bytes), or the caret's empty range.
    pub fn selection(&self) -> std::ops::Range<usize> {
        self.input
            .selection()
            .unwrap_or(self.input.caret..self.input.caret)
    }

    /// Replace `range` with `text` as an edit the user can undo, then
    /// select `select` (bytes in the new text): a formatting toolbar's
    /// change (bold around the selection). Doesn't call `on_change`.
    /// Through `tree.get_mut` the field is measured again and repainted.
    pub fn replace(
        &mut self,
        range: std::ops::Range<usize>,
        text: &str,
        select: std::ops::Range<usize>,
    ) {
        self.select(range);
        self.input.insert(text);
        self.shaped = None;
        self.select(select);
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
                let mut at = at.min(self.input.text.len());
                // A secure field's `*`s stand for bytes: back to a char.
                while !self.input.text.is_char_boundary(at) {
                    at -= 1;
                }
                at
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

impl TextField {
    /// A press, drag or release on a number field's stepper (D-561): a
    /// click steps (the upper half up), a drag up or down scrubs (a
    /// quarter of a step a pixel; Shift a tenth of that).
    fn stepper_event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let Some(mut st) = self.stepper else {
            return false;
        };
        let b = cx.bounds();
        let Some(r) = self.stepper_rect(b) else {
            return false;
        };
        let inside = |pos: &(f32, f32)| {
            pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
        };
        // Over the stepper the cursor is the up-and-down one (it scrubs);
        // it stays so through a drag that leaves it.
        let hover = match event {
            Event::MouseMoved { pos } => Some(inside(pos)),
            Event::MouseExited if st.press.is_none() => Some(false),
            Event::MouseUp { pos, .. } => Some(inside(pos)),
            _ => None,
        };
        if let Some(h) = hover
            && h != st.hover
        {
            st.hover = h;
            if let Some(w) = cx.window() {
                w.set_cursor(if h {
                    CursorIcon::NsResize
                } else {
                    CursorIcon::Default
                });
            }
        }
        let handled = match event {
            Event::MouseDown { pos, .. }
                if pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h =>
            {
                let up = pos.1 < r.y + r.h / 2.0;
                st.press = Some((pos.1, self.number_value(), up, false));
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } if st.press.is_some() => {
                let (y0, v0, up, moved) = st.press.unwrap();
                let dy = y0 - pos.1;
                if moved || dy.abs() > 2.0 {
                    st.press = Some((y0, v0, up, true));
                    let mut per = st.step / 4.0;
                    if cx.modifiers().shift_key() {
                        per /= 10.0;
                    }
                    self.stepper = Some(st);
                    self.set_number(cx, v0 + dy * per);
                    return true;
                }
                true
            }
            Event::MouseUp { .. } if st.press.is_some() => {
                let (_, v0, up, moved) = st.press.take().unwrap();
                self.stepper = Some(st);
                if !moved {
                    self.set_number(cx, v0 + if up { st.step } else { -st.step });
                }
                cx.set_needs_display();
                return true;
            }
            _ => false,
        };
        self.stepper = Some(st);
        handled
    }
}

/// A number as a number field shows it: whole for an integer field, else
/// up to `decimals` decimals with no trailing zeros.
fn format_number(v: f32, integer: bool, decimals: u8) -> String {
    if integer {
        return format!("{}", v.round() as i64);
    }
    let s = format!("{v:.*}", decimals as usize);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if matches!(s, "" | "-" | "-0") {
        "0".into()
    } else {
        s.into()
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
        let rows = line
            .row_count()
            .max(self.min_lines)
            .min(most.max(self.min_lines)) as f32;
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
        // A number field's stepper (D-561): a separator, then an up
        // chevron over a down one, the pressed one brighter.
        if let (Some(st), Some(r)) = (self.stepper, self.stepper_rect(b)) {
            cx.scene.quad(Quad::fill(
                Rect::new(r.x, b.y + 4.0, 1.0, b.h - 8.0),
                border.get(),
            ));
            let hovered = cx.is_hovered();
            let held = st.press.map(|p| p.2);
            for (up, icon) in [
                (true, crate::icons::chevron_up()),
                (false, crate::icons::chevron_down()),
            ] {
                let y = if up {
                    b.y + b.h / 2.0 - 11.0
                } else {
                    b.y + b.h / 2.0 - 1.0
                };
                let alpha = if held == Some(up) {
                    1.0
                } else if hovered {
                    0.9
                } else {
                    0.75
                };
                cx.text.paint_icon(
                    cx.scene,
                    icon,
                    (r.x + (r.w - 12.0) / 2.0 + 0.5, y),
                    12.0,
                    alpha,
                );
            }
        }
        let b = self.text_box(b);
        let style = ui_style(theme::UI_FONT_SIZE);
        let (display, preedit, caret) = self.input.display();
        let display = if self.secure {
            "*".repeat(display.len())
        } else {
            display
        };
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
        if self.stepper.is_some() && self.stepper_event(cx, event) {
            return true;
        }
        match event {
            // A click places the caret (⇧ extends the selection), a drag
            // selects, a double-click selects a word, a triple-click all
            // (D-194).
            Event::MouseDown {
                pos, click_count, ..
            } => {
                if self.input.preedit.is_none() {
                    let at = self.byte_at(self.text_box(cx.bounds()), *pos);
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
                    let at = self.byte_at(self.text_box(cx.bounds()), *pos);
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
                let b = self.text_box(cx.bounds());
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
                    self.refresh_lookup(cx, false);
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                if matches!(event, Event::FocusLost) {
                    self.close_lookup(cx);
                }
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
        // ⌃Space (D-648): the list, even for no word.
        if *action == CODE_COMPLETION && self.completions.is_some() {
            self.refresh_lookup(cx, true);
            return true;
        }
        // ↑ and ↓ step a number field (D-561).
        if let Some(st) = self.stepper
            && (*action == MOVE_UP || *action == MOVE_DOWN)
        {
            let d = if *action == MOVE_UP {
                st.step
            } else {
                -st.step
            };
            let v = self.number_value() + d;
            self.set_number(cx, v);
            return true;
        }
        // A password isn't copied or cut (D-819).
        if self.secure && (*action == COPY || *action == CUT) {
            return true;
        }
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
            if self.lookup.is_some() {
                self.refresh_lookup(cx, false);
            }
        }
        true
    }

    fn validate(&self, action: &crate::kit::Action) -> bool {
        use crate::kit::actions::*;
        (*action == CODE_COMPLETION && self.completions.is_some())
            || TextInput::validates(action)
            || (self.stepper.is_some() && [MOVE_UP, MOVE_DOWN].contains(action))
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
        if self.secure {
            cx.node.set_role(accesskit::Role::PasswordInput);
        } else {
            cx.node.set_value(self.input.text.as_str());
        }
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

    /// A number field (D-561): its stepper's halves step, a drag up
    /// scrubs, ↑ ↓ step, the range holds, an integer field stays whole.
    #[test]
    fn a_number_field_steps_and_scrubs() {
        use winit::event::MouseButton::Left;
        let seen = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let s2 = seen.clone();
        let (mut tree, id, mut text) = field(
            TextField::number(1.0, 0.5)
                .width(100.0)
                .range(0.0, 3.0)
                .on_change(move |_, t| *s2.borrow_mut() = t.to_string()),
        );
        frame(&mut tree, &mut text);
        let f = tree.frame(id);
        let (x, top, bottom) = (f.x + f.w - 9.0, f.y + 5.0, f.y + f.h - 5.0);
        tree.mouse_down((x, top), Left, 1);
        tree.mouse_up((x, top), Left);
        assert_eq!(*seen.borrow(), "1.5", "the upper half steps up");
        tree.mouse_down((x, bottom), Left, 1);
        tree.mouse_up((x, bottom), Left);
        assert_eq!(get(&mut tree, id).text(), "1");
        // A drag up 8 px: two steps' worth (a quarter step a pixel).
        tree.mouse_down((x, bottom), Left, 1);
        tree.mouse_moved((x, bottom - 8.0));
        tree.mouse_up((x, bottom - 8.0), Left);
        assert_eq!(get(&mut tree, id).text(), "2");
        tree.perform_action(&crate::kit::actions::MOVE_UP);
        tree.perform_action(&crate::kit::actions::MOVE_UP);
        tree.perform_action(&crate::kit::actions::MOVE_UP);
        assert_eq!(get(&mut tree, id).text(), "3", "kept in range");
        let mut whole = TextField::number(2.6, 1.0).integer();
        assert_eq!(whole.text(), "3");
        whole.set_text("7");
        assert_eq!(whole.number_value(), 7.0);
        // A click in the text still places the caret, not the stepper.
        tree.mouse_down((f.x + 10.0, f.y + f.h / 2.0), Left, 1);
        tree.mouse_up((f.x + 10.0, f.y + f.h / 2.0), Left);
        assert_eq!(get(&mut tree, id).text(), "3");
    }

    /// A password's field (D-819): `*`s drawn, a click lands on a
    /// character's boundary (not inside a two-byte one), and Copy and Cut
    /// take nothing.
    #[test]
    fn a_secure_field_hides_its_text() {
        use winit::event::MouseButton::Left;
        crate::clipboard::stand_in_for_tests();
        crate::clipboard::set("kept");
        let mut f = TextField::new("Password").width(200.0).secure();
        f.set_text("pä55");
        let (mut tree, id, mut text) = field(f);
        frame(&mut tree, &mut text);
        let fd = get(&mut tree, id);
        let (_, line) = fd.shaped.as_ref().unwrap();
        // A star a byte: five as wide, each, as the first.
        let one = line.caret_at(1).0;
        assert!(one > 0.0 && (line.caret_at(5).0 - 5.0 * one).abs() < 0.5);
        tree.perform_action(&actions::SELECT_ALL);
        tree.perform_action(&actions::COPY);
        tree.perform_action(&actions::CUT);
        assert_eq!(crate::clipboard::get().as_deref(), Some("kept"));
        assert_eq!(get(&mut tree, id).text(), "pä55", "not cut");
        // Clicks across the stars: always on a boundary of the text.
        let b = tree.frame(id);
        for dx in 0..40 {
            let at = (b.x + 6.0 + dx as f32, b.y + b.h / 2.0);
            tree.mouse_down(at, Left, 1);
            tree.mouse_up(at, Left);
            let f = get(&mut tree, id);
            assert!(f.input.text.is_char_boundary(f.input.caret));
        }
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
