//! Popup container and list (IntelliJ's lookup / `NSMenu`-style popups).
//! Show them with `WidgetTree::show_overlay`.

use std::ops::Range;

use oxide_render::{Color, Quad, Rect, ShapedLine, SpanStyle};
use taffy::{FlexDirection, LengthPercentage, Style};

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, actions};
use crate::theme::{self, Paint};

/// How far a popup's shadow spreads (a popup window's more, D-199).
const SHADOW: f32 = 20.0;
const RADIUS: f32 = 6.0;

pub const POPUP_ROW: f32 = 22.0;

/// A popup's look at `b`: its soft shadow (reaching its `overdraw`
/// beyond), rounded background and border. For widgets that are a popup
/// themselves (one in a window of its own, ADR 0013).
pub fn draw_popup(scene: &mut oxide_render::Scene, b: Rect) {
    scene.quad(
        Quad::fill(Rect::new(b.x, b.y + 3.0, b.w, b.h), theme::SHADOW.get())
            .rounded(RADIUS)
            .blur(14.0 * 0.7),
    );
    scene.quad(
        Quad::fill(b, theme::POPUP.get())
            .rounded(RADIUS)
            .border(1.0, theme::BORDER.get()),
    );
}

/// A popup in a window of its own (ADR 0013), as IntelliJ's popup windows
/// look: 8 px corners and a lighter 1 px edge (D-202). macOS draws the
/// dark outline round the window and its shadow from this shape (D-201).
/// Content goes 1 px in.
pub fn draw_framed_popup(scene: &mut oxide_render::Scene, b: Rect) {
    scene.quad(
        Quad::fill(b, theme::POPUP.get())
            .rounded(FRAMED_RADIUS)
            .border(1.0, theme::POPUP_BORDER.get()),
    );
}

/// A popup window's corners: 2 px rounder than an in-window popup's.
pub const FRAMED_RADIUS: f32 = RADIUS + 2.0;

/// A rounded, bordered panel with a soft shadow, sized to its content.
pub struct Popup {
    pub padding: f32,
}

impl Default for Popup {
    fn default() -> Self {
        Self { padding: 4.0 }
    }
}

impl Widget for Popup {
    fn style(&self) -> Style {
        let p = LengthPercentage::length(self.padding);
        Style {
            flex_direction: FlexDirection::Column,
            padding: taffy::Rect {
                left: p,
                right: p,
                top: p,
                bottom: p,
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        draw_popup(cx.scene, cx.bounds());
    }

    /// The shadow draws outside the frame.
    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        SHADOW + 4.0
    }

    crate::impl_as_any!();
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupItem {
    pub label: String,
    /// Right-aligned secondary text (type, location…).
    pub detail: String,
    /// Matched bytes of `label` to highlight (overrides the list's prefix
    /// highlight when set).
    pub matches: Vec<Range<usize>>,
    /// Muted text right after the label (e.g. `(…)`, an import's origin),
    /// cut with "…" where the row ends.
    pub label_detail: String,
    /// Muted italic text between the label and its detail (a command's
    /// arguments, `[<target>]`; D-275).
    pub hint: String,
    /// A one-letter kind badge and its colour.
    pub badge: Option<(char, Color)>,
    /// An icon before the label (a file, a symbol), 16 px.
    pub icon: Option<oxide_render::Icon>,
}

const ICON: f32 = 16.0;
/// Between a label and its hint.
const HINT_GAP: f32 = 6.0;
/// The most of a row's room after its label that a hint takes.
const HINT_SHARE: f32 = 0.6;
/// A searchable list's search line (D-448), as a searchable menu's.
const SEARCH_H: f32 = 30.0;
/// The scrollbar's thumb: its width and its gap from the right edge.
const THUMB_W: f32 = 4.0;
const THUMB_GAP: f32 = 2.0;
/// The shortest thumb.
const THUMB_MIN: f32 = 16.0;

/// A searchable list's search line (D-448): what's typed, every item
/// (`items` is what the query leaves), and the line as shaped.
struct ListSearch {
    placeholder: String,
    query: String,
    all: Vec<PopupItem>,
    shaped: Option<(f32, String, ShapedLine)>,
}

/// `s` shaped to fit `width` (logical px): cut at a character
/// with "…" (the most that fits, by halving); italic if asked.
pub(crate) fn elide(
    text: &mut oxide_render::TextSystem,
    s: &str,
    width: f32,
    color: Color,
    italic: bool,
    style: &oxide_render::TextStyle,
    scale: f32,
) -> ShapedLine {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let shape = |text: &mut oxide_render::TextSystem, n: usize| {
        let end = chars.get(n).map_or(s.len(), |c| c.0);
        let cut = format!("{}…", s[..end].trim_end());
        let span = SpanStyle {
            color,
            italic,
            ..Default::default()
        };
        text.shape_line_styled(&cut, &[(0..cut.len(), span)], color, style, scale)
    };
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if shape(text, mid).width / scale <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    shape(text, lo)
}

pub type OnAccept = Box<dyn FnMut(&mut EventCx, usize)>;

/// A keyboard-driven list for popups. Handles the actions `moveUp`/`moveDown`
/// (wrapping), `pageUp`/`pageDown`, `insertNewline`/`insertTab` (accept) and
/// `cancelOperation` (close). Raw keys aren't handled, so typing continues
/// to the focused widget (it keeps filtering in the editor, like IntelliJ's
/// lookup).
pub struct PopupList {
    items: Vec<PopupItem>,
    /// Byte range of each label to highlight (the matched prefix).
    highlight: usize,
    pub selected: usize,
    first: usize,
    max_rows: usize,
    width: f32,
    on_accept: Option<OnAccept>,
    /// The overlay to close on Escape/accept (the enclosing popup).
    pub overlay: Option<crate::kit::WidgetId>,
    /// (label, detail, label detail, badge letter) per item.
    shaped: Vec<(
        ShapedLine,
        ShapedLine,
        Option<ShapedLine>,
        Option<ShapedLine>,
    )>,
    shaped_scale: f32,
    /// Labels in the UI font rather than the editor's (navigation popups).
    ui_font: bool,
    /// At most this wide (else 640).
    max_width: f32,
    /// The label's and the muted text's colours.
    colors: (Paint, Paint),
    /// Per row, its hint (italic) and its label detail as cut to fit: the
    /// room it was cut for and the line.
    hints: Vec<Option<ShapedLine>>,
    elided: Vec<Option<(f32, ShapedLine)>>,
    /// Hints cut to fit (at most [`HINT_SHARE`] of the row), as `elided`.
    elided_hints: Vec<Option<(f32, ShapedLine)>>,
    /// The row under the mouse becomes the selection (a menu's way,
    /// D-409), rather than the selection staying the keyboard's.
    hover_selects: bool,
    /// A search line at the top (D-448).
    search: Option<ListSearch>,
    /// Each row's index among every item (the search leaves some out).
    index: Vec<usize>,
    /// A precise scroll's px not yet a whole row (D-448).
    scroll_px: f32,
}

impl PopupList {
    pub fn new(items: Vec<PopupItem>, highlight: usize) -> Self {
        Self {
            items,
            highlight,
            selected: 0,
            first: 0,
            max_rows: 10,
            width: 0.0,
            on_accept: None,
            overlay: None,
            shaped: Vec::new(),
            shaped_scale: 0.0,
            ui_font: false,
            max_width: 640.0,
            colors: (theme::TEXT.into(), theme::TEXT_MUTED.into()),
            hints: Vec::new(),
            elided: Vec::new(),
            elided_hints: Vec::new(),
            hover_selects: false,
            search: None,
            index: Vec::new(),
            scroll_px: 0.0,
        }
    }

    /// A search line at the top (D-448), as a searchable menu's: typing
    /// keeps the rows whose label contains it (any case), matches lit, the
    /// first selected; ⌫ takes a character back. Choices still report the
    /// row's index among every item.
    pub fn searchable(mut self, placeholder: impl Into<String>) -> Self {
        self.search = Some(ListSearch {
            placeholder: placeholder.into(),
            query: String::new(),
            all: self.items.clone(),
            shaped: None,
        });
        self
    }

    /// The query typed so far (a searchable list's).
    pub fn query(&self) -> &str {
        self.search.as_ref().map_or("", |s| s.query.as_str())
    }

    /// Search for `query`: the rows it leaves (their matches lit), the
    /// first selected, scrolled to the top.
    pub fn set_query(&mut self, query: impl Into<String>) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.query = query.into();
        search.shaped = None;
        let q = search.query.to_lowercase();
        let (items, index): (Vec<PopupItem>, Vec<usize>) = search
            .all
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                if q.is_empty() {
                    return Some((it.clone(), i));
                }
                let label = it.label.to_lowercase();
                let at = label.find(&q)?;
                let mut it = it.clone();
                // Lowercasing kept the bytes where (ASCII): light them.
                it.matches = if label.len() == it.label.len() {
                    std::iter::once(at..at + q.len()).collect()
                } else {
                    Vec::new()
                };
                Some((it, i))
            })
            .unzip();
        self.items = items;
        self.index = index;
        self.selected = 0;
        self.first = 0;
        self.scroll_px = 0.0;
        self.shaped.clear();
    }

    /// The row's index among every item.
    fn original(&self, row: usize) -> usize {
        self.index.get(row).copied().unwrap_or(row)
    }

    /// The search line's height (none without one).
    fn header(&self) -> f32 {
        if self.search.is_some() { SEARCH_H } else { 0.0 }
    }

    /// The query changed: measured again (fewer rows), repainted.
    fn searched(&mut self, cx: &mut EventCx, query: String) {
        self.set_query(query);
        cx.set_needs_measure();
        cx.set_needs_display();
        cx.accessibility_changed();
    }

    /// Scroll by `rows` (down when positive), the selection left where it
    /// is; whether it moved.
    fn scroll_rows(&mut self, rows: isize) -> bool {
        let last = self.items.len().saturating_sub(self.max_rows);
        let first = (self.first as isize + rows).clamp(0, last as isize) as usize;
        let moved = first != self.first;
        self.first = first;
        moved
    }

    /// The selection follows the mouse, as a menu's highlight (macOS
    /// menus, IntelliJ's combo boxes; D-409): one highlight for the mouse
    /// and the keyboard. Off for lists the keyboard drives while the mouse
    /// rests over them (completion, search popups).
    pub fn hover_selects(mut self) -> Self {
        self.hover_selects = true;
        self
    }

    /// At most `w` wide; label details past it are cut with "…".
    pub fn max_width(mut self, w: f32) -> Self {
        self.max_width = w.max(220.0);
        self
    }

    /// The labels' colour and the muted text's (details, hints).
    pub fn colors(mut self, label: impl Into<Paint>, muted: impl Into<Paint>) -> Self {
        self.colors = (label.into(), muted.into());
        self
    }

    /// Labels in the UI font (files, symbols), not the editor's.
    pub fn ui_font(mut self) -> Self {
        self.ui_font = true;
        self
    }

    /// Show up to `rows` rows before scrolling (default 10).
    pub fn max_rows(mut self, rows: usize) -> Self {
        self.max_rows = rows.max(1);
        self
    }

    pub fn on_accept(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_accept = Some(Box::new(f));
        self
    }

    pub fn items(&self) -> &[PopupItem] {
        &self.items
    }

    /// Replace the items (e.g. the filter changed). Resets the selection.
    pub fn set_items(&mut self, items: Vec<PopupItem>, highlight: usize) {
        if let Some(search) = &mut self.search {
            search.all = items.clone();
            search.query.clear();
            search.shaped = None;
        }
        self.index.clear();
        self.items = items;
        self.highlight = highlight;
        self.selected = 0;
        self.first = 0;
        self.shaped.clear();
    }

    /// Select `row` (e.g. the server's preselected item), scrolled into
    /// view. For use before the list is shown or with a repaint after.
    pub fn set_selected(&mut self, row: usize) {
        if row < self.items.len() {
            self.selected = row;
            if row >= self.first + self.max_rows {
                self.first = row + 1 - self.max_rows;
            }
        }
    }

    fn visible_rows(&self) -> usize {
        self.items.len().min(self.max_rows)
    }

    fn row_rect(&self, b: Rect, row: usize) -> Rect {
        Rect::new(
            b.x,
            b.y + self.header() + (row - self.first.min(row)) as f32 * POPUP_ROW,
            b.w,
            POPUP_ROW,
        )
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        if self.items.is_empty() || row == self.selected {
            return;
        }
        let b = cx.bounds();
        let old = self.selected;
        self.selected = row;
        let first = self.first;
        if row < self.first {
            self.first = row;
        } else if row >= self.first + self.max_rows {
            self.first = row + 1 - self.max_rows;
        }
        if self.first != first {
            cx.set_needs_display();
        } else {
            cx.set_needs_display_in(self.row_rect(b, old));
            cx.set_needs_display_in(self.row_rect(b, row));
        }
        cx.accessibility_changed();
    }

    fn accept(&mut self, cx: &mut EventCx) {
        if self.items.is_empty() {
            return;
        }
        let i = self.original(self.selected);
        if let Some(f) = &mut self.on_accept {
            f(cx, i);
        }
        if let Some(o) = self.overlay {
            cx.close_overlay(o);
        }
    }

    /// The labels' font: the UI's, or the editor's.
    fn label_style(&self) -> oxide_render::TextStyle {
        if self.ui_font {
            ui_style(theme::UI_FONT_SIZE)
        } else {
            oxide_render::TextStyle {
                family: theme::MONO_FONT.into(),
                size: theme::UI_FONT_SIZE,
                line_height: 1.3,
                cell_grid: false,
                weight: 400.0,
            }
        }
    }

    fn shape(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.shaped_scale == scale && self.shaped.len() == self.items.len() {
            return;
        }
        let width_before = if self.shaped_scale == scale {
            self.width
        } else {
            0.0
        };
        let style = ui_style(theme::UI_FONT_SIZE);
        let (label_color, muted) = (self.colors.0.get(), self.colors.1.get());
        let mono = self.label_style();
        self.shaped = self
            .items
            .iter()
            .map(|it| {
                let hl: Vec<(Range<usize>, Color)> = if !it.matches.is_empty() {
                    it.matches
                        .iter()
                        .map(|r| (r.clone(), theme::syntax_fg("keyword")))
                        .collect()
                } else if self.highlight > 0 {
                    std::iter::once((
                        0..self.highlight.min(it.label.len()),
                        theme::syntax_fg("keyword"),
                    ))
                    .collect()
                } else {
                    Vec::new()
                };
                (
                    text.shape_line(&it.label, &hl, label_color, &mono, scale),
                    text.shape_line(&it.detail, &[], muted, &style, scale),
                    (!it.label_detail.is_empty())
                        .then(|| text.shape_line(&it.label_detail, &[], muted, &mono, scale)),
                    it.badge.map(|(c, _)| {
                        let small = ui_style(10.0);
                        text.shape_line(&c.to_string(), &[], theme::BG.get(), &small, scale)
                    }),
                )
            })
            .collect();
        self.hints = self
            .items
            .iter()
            .map(|it| {
                (!it.hint.is_empty()).then(|| {
                    let italic = SpanStyle {
                        color: muted,
                        italic: true,
                        ..Default::default()
                    };
                    text.shape_line_styled(
                        &it.hint,
                        &[(0..it.hint.len(), italic)],
                        muted,
                        &mono,
                        scale,
                    )
                })
            })
            .collect();
        self.elided = vec![None; self.items.len()];
        self.elided_hints = vec![None; self.items.len()];
        self.shaped_scale = scale;
        let badges = self
            .items
            .iter()
            .any(|i| i.badge.is_some() || i.icon.is_some());
        self.width = self
            .shaped
            .iter()
            .zip(&self.hints)
            .map(|((l, d, ld, _), h)| {
                let h = h.as_ref().map_or(0.0, |h| h.width + HINT_GAP * scale);
                (l.width + h + d.width + ld.as_ref().map_or(0.0, |x| x.width)) / scale
            })
            .fold(0.0, f32::max)
            + 56.0
            + if badges { 22.0 } else { 0.0 };
        // A searchable list keeps its width as rows go (D-448).
        if self.search.is_some() {
            self.width = self.width.max(width_before);
        }
    }
}

impl PopupList {
    /// The room the scrollbar's thumb takes at the right (none when every
    /// row shows).
    fn thumb_room(&self) -> f32 {
        if self.items.len() > self.max_rows {
            THUMB_W + THUMB_GAP
        } else {
            0.0
        }
    }

    /// A searchable list's search line: the glass, the query (or the
    /// placeholder, muted) and a caret, a line under them.
    fn draw_search(&mut self, cx: &mut DrawCx, b: Rect) {
        let s = cx.scale;
        let snap = |v: f32| (v * s).round() / s;
        let Some(search) = &mut self.search else {
            return;
        };
        let iy = snap(b.y + (SEARCH_H - ICON) / 2.0);
        cx.text.paint_icon(
            cx.scene,
            crate::icons::general_search(),
            (b.x + 8.0, iy),
            ICON,
            0.8,
        );
        let (text, color) = if search.query.is_empty() {
            (search.placeholder.clone(), theme::TEXT_MUTED.get())
        } else {
            (search.query.clone(), theme::UI_TEXT.get())
        };
        if search
            .shaped
            .as_ref()
            .is_none_or(|(sc, t, _)| *sc != s || *t != text)
        {
            let line = cx
                .text
                .shape_line(&text, &[], color, &ui_style(theme::UI_FONT_SIZE), s);
            search.shaped = Some((s, text, line));
        }
        let line = &search.shaped.as_ref().unwrap().2;
        let tx = b.x + 30.0;
        let ty = snap(b.y + (SEARCH_H - line.height / s) / 2.0);
        cx.text.paint_line(cx.scene, line, (tx, ty));
        let caret_x = if search.query.is_empty() {
            tx
        } else {
            tx + line.width / s + 1.0
        };
        cx.scene.quad(Quad::fill(
            Rect::new(snap(caret_x), iy, 1.0, ICON),
            theme::UI_TEXT.get(),
        ));
        cx.scene.quad(Quad::fill(
            Rect::new(b.x, snap(b.y + SEARCH_H - 4.0), b.w, 1.0),
            theme::BORDER.get(),
        ));
    }

    /// The scrollbar's thumb, where the rows shown are among them all.
    fn draw_thumb(&self, cx: &mut DrawCx, b: Rect) {
        let n = self.items.len();
        if n <= self.max_rows {
            return;
        }
        let top = b.y + self.header();
        let h = self.max_rows as f32 * POPUP_ROW;
        let thumb = (h * self.max_rows as f32 / n as f32).max(THUMB_MIN);
        let y = top + (h - thumb) * self.first as f32 / (n - self.max_rows) as f32;
        cx.scene.quad(
            Quad::fill(
                Rect::new(b.x + b.w - THUMB_W, y, THUMB_W, thumb),
                theme::SCROLLBAR.get(),
            )
            .rounded(THUMB_W / 2.0),
        );
    }
}

impl Widget for PopupList {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.hints.iter_mut().for_each(|s| *s = None);
        self.elided.iter_mut().for_each(|s| *s = None);
        self.elided_hints.iter_mut().for_each(|s| *s = None);
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        self.shape(cx.text, cx.scale);
        // A search that leaves nothing has a row saying so.
        let rows = if self.search.is_some() {
            self.visible_rows().max(1)
        } else {
            self.visible_rows()
        };
        (
            self.width.clamp(220.0, self.max_width),
            self.header() + rows as f32 * POPUP_ROW,
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        self.shape(cx.text, s);
        self.draw_search(cx, b);
        self.draw_thumb(cx, b);
        if self.items.is_empty() && self.search.is_some() {
            let line = cx.text.shape_line(
                "No matches",
                &[],
                self.colors.1.get(),
                &ui_style(theme::UI_FONT_SIZE),
                s,
            );
            let r = self.row_rect(b, 0);
            let y = r.y + (POPUP_ROW - line.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &line, (r.x + 8.0, y));
        }
        for row in self.first..(self.first + self.max_rows).min(self.items.len()) {
            let r = self.row_rect(b, row);
            if row == self.selected {
                cx.scene
                    .quad(Quad::fill(r, theme::SELECTION.get()).rounded(4.0));
            }
            let (label, detail, label_detail, letter) = &self.shaped[row];
            let y = r.y + (POPUP_ROW - label.height / s) / 2.0;
            let mut x = r.x + 8.0;
            if let (Some((_, color)), Some(letter)) = (self.items[row].badge, letter) {
                let br = Rect::new(x, r.y + (POPUP_ROW - 14.0) / 2.0, 14.0, 14.0);
                cx.scene.quad(Quad::fill(br, color).rounded(3.0));
                let lx = br.x + (14.0 - letter.width / s) / 2.0;
                let ly = br.y + (14.0 - letter.height / s) / 2.0;
                cx.text.paint_line(cx.scene, letter, (lx, ly));
                x += 22.0;
            } else if let Some(icon) = &self.items[row].icon {
                let iy = r.y + (POPUP_ROW - ICON) / 2.0;
                cx.text.paint_icon(
                    cx.scene,
                    icon,
                    ((x * s).round() / s, (iy * s).round() / s),
                    ICON,
                    1.0,
                );
                x += 22.0;
            } else if self
                .items
                .iter()
                .any(|i| i.badge.is_some() || i.icon.is_some())
            {
                x += 22.0;
            }
            // Clear of the scrollbar's thumb.
            let dx = r.x + r.w - 8.0 - self.thumb_room() - detail.width / s;
            // The label and its detail stop short of the right-aligned
            // detail (a long line of code, a long import path).
            let room = if detail.width > 0.0 {
                dx - 12.0
            } else {
                r.x + r.w - 8.0
            };
            cx.scene
                .push_clip(Rect::new(x, r.y, (room - x).max(0.0), r.h));
            cx.text.paint_line(cx.scene, label, (x, y));
            let mut lx = x + label.width / s;
            if let Some(h) = &self.hints[row] {
                lx += HINT_GAP;
                // A long one leaves room for some of the description.
                let fit = ((room - lx) * HINT_SHARE).max(0.0);
                let h = if h.width / s <= fit {
                    h
                } else {
                    let stale = self.elided_hints[row]
                        .as_ref()
                        .is_none_or(|(r, _)| *r != fit);
                    if stale {
                        let cut = elide(
                            cx.text,
                            &self.items[row].hint,
                            fit,
                            self.colors.1.get(),
                            true,
                            &self.label_style(),
                            s,
                        );
                        self.elided_hints[row] = Some((fit, cut));
                    }
                    &self.elided_hints[row].as_ref().unwrap().1
                };
                cx.text.paint_line(cx.scene, h, (lx, y));
                lx += h.width / s;
            }
            if let Some(ld) = label_detail {
                // Cut with "…" where the row ends (only when it changes).
                let fit = room - lx;
                let line = if ld.width / s <= fit {
                    ld
                } else {
                    let stale = self.elided[row].as_ref().is_none_or(|(r, _)| *r != fit);
                    if stale {
                        let cut = elide(
                            cx.text,
                            &self.items[row].label_detail,
                            fit,
                            self.colors.1.get(),
                            false,
                            &self.label_style(),
                            s,
                        );
                        self.elided[row] = Some((fit, cut));
                    }
                    &self.elided[row].as_ref().unwrap().1
                };
                cx.text.paint_line(cx.scene, line, (lx, y));
            }
            cx.scene.pop_clip();
            cx.text.paint_line(cx.scene, detail, (dx, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, .. } => {
                let b = cx.bounds();
                let y = pos.1 - b.y - self.header();
                if y < 0.0 {
                    // The search line.
                    return true;
                }
                let row = self.first + (y / POPUP_ROW) as usize;
                if row < self.items.len() {
                    self.select(cx, row);
                    self.accept(cx);
                }
                true
            }
            Event::MouseMoved { pos } if self.hover_selects => {
                let b = cx.bounds();
                let top = b.y + self.header();
                if pos.1 >= top && pos.1 < b.y + b.h {
                    let row = self.first + ((pos.1 - top) / POPUP_ROW) as usize;
                    if row < self.items.len() {
                        self.select(cx, row);
                    }
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            // The wheel and the trackpad scroll the rows (D-448): a
            // trackpad's px add up to whole rows; a wheel's notch is one.
            Event::Scroll { dy, precise, .. } => {
                if self.items.len() <= self.max_rows {
                    return true;
                }
                let rows = if *precise {
                    self.scroll_px += dy;
                    let rows = (self.scroll_px / POPUP_ROW).trunc();
                    self.scroll_px -= rows * POPUP_ROW;
                    rows as isize
                } else {
                    dy.signum() as isize * (dy.abs() / POPUP_ROW).ceil().max(1.0) as isize
                };
                if self.scroll_rows(rows) {
                    cx.set_needs_display();
                    cx.accessibility_changed();
                }
                true
            }
            // Typing searches a searchable list (D-448): keys, or text an
            // input method commits.
            Event::KeyDown(_) | Event::Ime(winit::event::Ime::Commit(_))
                if self.search.is_some() =>
            {
                let text = match event {
                    Event::KeyDown(k) => k.text.as_deref().unwrap_or("").to_string(),
                    Event::Ime(winit::event::Ime::Commit(t)) => t.clone(),
                    _ => String::new(),
                };
                let typed: String = text.chars().filter(|c| !c.is_control()).collect();
                if typed.is_empty() {
                    return false;
                }
                let query = format!("{}{typed}", self.query());
                self.searched(cx, query);
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if self.search.is_some() {
            if *action == actions::DELETE_BACKWARD {
                let mut query = self.query().to_string();
                query.pop();
                self.searched(cx, query);
                return true;
            }
            if *action == actions::CANCEL && self.items.is_empty() {
                if let Some(o) = self.overlay {
                    cx.close_overlay(o);
                }
                return true;
            }
        }
        let n = self.items.len();
        if n == 0 {
            return false;
        }
        if *action == actions::MOVE_DOWN {
            self.select(cx, (self.selected + 1) % n);
        } else if *action == actions::MOVE_UP {
            self.select(cx, (self.selected + n - 1) % n);
        } else if *action == actions::PAGE_DOWN {
            self.select(cx, (self.selected + self.max_rows).min(n - 1));
        } else if *action == actions::PAGE_UP {
            self.select(cx, self.selected.saturating_sub(self.max_rows));
        } else if *action == actions::INSERT_NEWLINE || *action == actions::INSERT_TAB {
            self.accept(cx);
        } else if *action == actions::CANCEL {
            if let Some(o) = self.overlay {
                cx.close_overlay(o);
            }
        } else {
            return false;
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        if self.search.is_some()
            && (*action == actions::DELETE_BACKWARD || *action == actions::CANCEL)
        {
            return true;
        }
        !self.items.is_empty()
            && [
                actions::MOVE_DOWN,
                actions::MOVE_UP,
                actions::PAGE_DOWN,
                actions::PAGE_UP,
                actions::INSERT_NEWLINE,
                actions::INSERT_TAB,
                actions::CANCEL,
            ]
            .contains(action)
    }

    /// Typing goes to a searchable list's search line.
    fn accepts_text_input(&self) -> bool {
        self.search.is_some()
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        cx.node.set_label("Completions");
        cx.node.set_size_of_set(self.items.len());
        let b = cx.bounds;
        for row in self.first..(self.first + self.max_rows).min(self.items.len()) {
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            n.set_label(format!(
                "{} {}",
                self.items[row].label, self.items[row].detail
            ));
            n.set_selected(row == self.selected);
            n.set_position_in_set(row + 1);
            n.set_bounds(cx.rect(self.row_rect(b, row)));
            cx.add_virtual_child(row as u32, n);
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A searchable list (D-448): a query keeps the rows whose label has
    /// it, lit; a choice is still the row's index among every item;
    /// scrolling stops at the ends.
    #[test]
    fn a_searchable_list_filters_and_scrolls() {
        let items: Vec<PopupItem> = (0..30)
            .map(|i| PopupItem {
                label: if i % 10 == 3 {
                    format!("Kit {i}")
                } else {
                    format!("row {i}")
                },
                ..Default::default()
            })
            .collect();
        let mut list = PopupList::new(items, 0).searchable("Search");
        assert_eq!(list.header(), SEARCH_H);
        list.set_query("KIT");
        let labels: Vec<&str> = list.items().iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Kit 3", "Kit 13", "Kit 23"]);
        assert_eq!(
            list.items()[1].matches,
            std::iter::once(0..3).collect::<Vec<_>>()
        );
        assert_eq!(list.original(1), 13, "the row's index among every item");
        list.set_query("");
        assert_eq!(list.items().len(), 30);
        // Ten rows show; scrolling stops at the last ten.
        assert!(!list.scroll_rows(-3), "already at the top");
        assert!(list.scroll_rows(100));
        assert_eq!(list.first, 20);
        assert!(!list.scroll_rows(1));
        assert!(list.scroll_rows(-5));
        assert_eq!(list.first, 15);
    }

    /// Cut text fits its width and ends in "…"; what already fits is kept
    /// whole by its caller (D-275).
    #[test]
    fn elided_text_fits() {
        let mut text = oxide_render::TextSystem::new();
        let style = ui_style(theme::UI_FONT_SIZE);
        let s = "Review the changed code for reuse, simplification and efficiency";
        let whole = text
            .shape_line(s, &[], theme::TEXT.get(), &style, 2.0)
            .width
            / 2.0;
        for width in [40.0, 120.0, whole - 1.0] {
            let cut = elide(&mut text, s, width, theme::TEXT.get(), true, &style, 2.0);
            assert!(cut.width / 2.0 <= width, "{width}");
            assert!(cut.width / 2.0 > width - 20.0, "most of it: {width}");
        }
        let none = elide(&mut text, s, 1.0, theme::TEXT.get(), false, &style, 2.0);
        assert!(none.width > 0.0, "just the …");
    }
}
