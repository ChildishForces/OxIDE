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
/// The space above pinned rows, a hairline in its middle (D-449).
const FOOTER_GAP: f32 = 9.0;
/// The scrollbar's thumb: its width and its gap from the right edge.
const THUMB_W: f32 = 4.0;
const THUMB_GAP: f32 = 2.0;
/// The shortest thumb.
const THUMB_MIN: f32 = 16.0;

/// A filterable list's query (D-448, D-449) and every item (`items` is
/// what the query leaves).
struct ListFilter {
    query: String,
    all: Vec<PopupItem>,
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
    /// Rows filtered by a query its owner sets (D-448, D-449).
    filter: Option<ListFilter>,
    /// Each row's index among every item (the filter leaves some out).
    index: Vec<usize>,
    /// A precise scroll's px not yet a whole row (D-448).
    scroll_px: f32,
    /// The last rows, pinned below a hairline (D-449): they don't scroll
    /// and the filter keeps them.
    footer: usize,
    /// A hairline at the top while scrolled (D-449).
    scroll_hairline: bool,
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
            filter: None,
            index: Vec::new(),
            scroll_px: 0.0,
            footer: 0,
            scroll_hairline: false,
        }
    }

    /// Rows its owner filters (D-449; a search field over the list):
    /// [`set_query`](Self::set_query) keeps the rows whose label contains
    /// the query (any case), matches lit, the first selected, "No
    /// matches" when none; the width is kept as rows go. Choices still
    /// report the row's index among every item.
    pub fn filterable(mut self) -> Self {
        self.filter = Some(ListFilter {
            query: String::new(),
            all: self.items.clone(),
        });
        self
    }

    /// Pin the last `n` rows below a hairline (D-449): an action after the
    /// choices (Edit Configurations…). They don't scroll, the filter keeps
    /// them, and the keys reach them as any row.
    pub fn footer(mut self, n: usize) -> Self {
        self.footer = n.min(self.items.len());
        self
    }

    /// A hairline along the top while the rows are scrolled (D-449), to
    /// part them from a field above.
    pub fn scroll_hairline(mut self) -> Self {
        self.scroll_hairline = true;
        self
    }

    /// The query set so far (a filterable list's).
    pub fn query(&self) -> &str {
        self.filter.as_ref().map_or("", |f| f.query.as_str())
    }

    /// Filter by `query`: the rows it leaves (their matches lit) and the
    /// footer, the first selected, scrolled to the top.
    pub fn set_query(&mut self, query: impl Into<String>) {
        let pinned = self.footer;
        let Some(filter) = &mut self.filter else {
            return;
        };
        filter.query = query.into();
        let q = filter.query.to_lowercase();
        let rows = filter.all.len() - pinned.min(filter.all.len());
        let (items, index): (Vec<PopupItem>, Vec<usize>) = filter
            .all
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                if q.is_empty() || i >= rows {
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

    /// The selected row's index among every item (for an owner choosing
    /// it, D-449); none when nothing's listed.
    pub fn selected_item(&self) -> Option<usize> {
        (self.selected < self.items.len()).then(|| self.original(self.selected))
    }

    /// The rows that scroll (all but the footer).
    fn scroll_len(&self) -> usize {
        self.items.len() - self.footer.min(self.items.len())
    }

    /// A filter that leaves nothing: a row says so.
    fn no_matches(&self) -> bool {
        self.filter.as_ref().is_some_and(|f| !f.query.is_empty()) && self.scroll_len() == 0
    }

    /// The scrolling part's rows shown (a "No matches" row counts).
    fn body_rows(&self) -> usize {
        if self.no_matches() {
            1
        } else {
            self.visible_rows()
        }
    }

    /// Where the footer's rows start, below the scrolling ones.
    fn footer_top(&self) -> f32 {
        self.body_rows() as f32 * POPUP_ROW + FOOTER_GAP
    }

    /// Scroll by `rows` (down when positive), the selection left where it
    /// is; whether it moved.
    fn scroll_rows(&mut self, rows: isize) -> bool {
        let last = self.scroll_len().saturating_sub(self.max_rows);
        let first = (self.first as isize + rows).clamp(0, last as isize) as usize;
        let moved = first != self.first;
        self.first = first;
        moved
    }

    /// The row the keys' `action` moves the selection to, if it's one of
    /// theirs.
    fn target(&self, action: &Action) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        Some(if *action == actions::MOVE_DOWN {
            (self.selected + 1) % n
        } else if *action == actions::MOVE_UP {
            (self.selected + n - 1) % n
        } else if *action == actions::PAGE_DOWN {
            (self.selected + self.max_rows).min(n - 1)
        } else if *action == actions::PAGE_UP {
            self.selected.saturating_sub(self.max_rows)
        } else {
            return None;
        })
    }

    /// Move the selection as `action` (↑↓, Page Up/Down) asks, for an
    /// owner passing on keys from a field above (D-449); whether it was
    /// one of those. Repaint the list after.
    pub fn navigate(&mut self, action: &Action) -> bool {
        let Some(row) = self.target(action) else {
            return false;
        };
        self.selected = row;
        self.reveal(row);
        true
    }

    /// Scroll so a scrolling row shows.
    fn reveal(&mut self, row: usize) {
        if row >= self.scroll_len() {
            return;
        }
        if row < self.first {
            self.first = row;
        } else if row >= self.first + self.max_rows {
            self.first = row + 1 - self.max_rows;
        }
    }

    /// The row at `y` (window px) in `b`, if any.
    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        let y = y - b.y;
        if y < 0.0 {
            return None;
        }
        let body = self.body_rows() as f32 * POPUP_ROW;
        if y < body {
            let row = self.first + (y / POPUP_ROW) as usize;
            return (row < self.scroll_len()).then_some(row);
        }
        let k = ((y - self.footer_top()) / POPUP_ROW).floor();
        if k < 0.0 {
            return None;
        }
        let row = self.scroll_len() + k as usize;
        (row < self.items.len()).then_some(row)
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
        if let Some(filter) = &mut self.filter {
            filter.all = items.clone();
            filter.query.clear();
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
            self.reveal(row);
        }
    }

    fn visible_rows(&self) -> usize {
        self.scroll_len().min(self.max_rows)
    }

    fn row_rect(&self, b: Rect, row: usize) -> Rect {
        let y = if row >= self.scroll_len() {
            self.footer_top() + (row - self.scroll_len()) as f32 * POPUP_ROW
        } else {
            (row - self.first.min(row)) as f32 * POPUP_ROW
        };
        Rect::new(b.x, b.y + y, b.w, POPUP_ROW)
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        if self.items.is_empty() || row == self.selected {
            return;
        }
        let b = cx.bounds();
        let old = self.selected;
        self.selected = row;
        let first = self.first;
        self.reveal(row);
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
        // A filterable list keeps its width as rows go (D-448).
        if self.filter.is_some() {
            self.width = self.width.max(width_before);
        }
    }
}

impl PopupList {
    /// The room the scrollbar's thumb takes at the right (none when every
    /// row shows).
    fn thumb_room(&self) -> f32 {
        if self.scroll_len() > self.max_rows {
            THUMB_W + THUMB_GAP
        } else {
            0.0
        }
    }

    /// The hairlines: along the top while scrolled (D-449), and above a
    /// footer.
    fn draw_lines(&self, cx: &mut DrawCx, b: Rect) {
        let s = cx.scale;
        let snap = |v: f32| (v * s).round() / s;
        if self.scroll_hairline && self.first > 0 {
            cx.scene.quad(Quad::fill(
                Rect::new(b.x, snap(b.y), b.w, 1.0 / s),
                theme::BORDER.get(),
            ));
        }
        if self.footer > 0 {
            let y = b.y + self.body_rows() as f32 * POPUP_ROW + FOOTER_GAP / 2.0;
            cx.scene.quad(Quad::fill(
                Rect::new(b.x, snap(y), b.w, 1.0 / s),
                theme::BORDER.get(),
            ));
        }
    }

    /// The scrollbar's thumb, where the rows shown are among them all.
    fn draw_thumb(&self, cx: &mut DrawCx, b: Rect) {
        let n = self.scroll_len();
        if n <= self.max_rows {
            return;
        }
        let top = b.y;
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
        let footer = if self.footer > 0 {
            FOOTER_GAP + self.footer as f32 * POPUP_ROW
        } else {
            0.0
        };
        (
            self.width.clamp(220.0, self.max_width),
            self.body_rows() as f32 * POPUP_ROW + footer,
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        self.shape(cx.text, s);
        self.draw_lines(cx, b);
        self.draw_thumb(cx, b);
        if self.no_matches() {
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
        let shown = (self.first..self.first + self.visible_rows())
            .chain(self.scroll_len()..self.items.len());
        for row in shown {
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
                if let Some(row) = self.row_at(cx.bounds(), pos.1) {
                    self.select(cx, row);
                    self.accept(cx);
                }
                true
            }
            Event::MouseMoved { pos } if self.hover_selects => {
                if let Some(row) = self.row_at(cx.bounds(), pos.1) {
                    self.select(cx, row);
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            // The wheel and the trackpad scroll the rows (D-448): a
            // trackpad's px add up to whole rows; a wheel's notch is one.
            Event::Scroll { dy, precise, .. } => {
                if self.scroll_len() <= self.max_rows {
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
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if self.items.is_empty() {
            return false;
        }
        if let Some(row) = self.target(action) {
            self.select(cx, row);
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

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        cx.node.set_label("Completions");
        cx.node.set_size_of_set(self.items.len());
        let b = cx.bounds;
        let shown = (self.first..self.first + self.visible_rows())
            .chain(self.scroll_len()..self.items.len());
        for row in shown {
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

    /// A filterable list with a footer (D-448, D-449): a query keeps the
    /// rows whose label has it, lit, and always the footer; a choice is
    /// still the row's index among every item; scrolling stops at the
    /// ends and leaves the footer where it is; the keys reach the footer.
    #[test]
    fn a_filterable_list_filters_scrolls_and_pins_its_footer() {
        let mut items: Vec<PopupItem> = (0..30)
            .map(|i| PopupItem {
                label: if i % 10 == 3 {
                    format!("Kit {i}")
                } else {
                    format!("row {i}")
                },
                ..Default::default()
            })
            .collect();
        items.push(PopupItem {
            label: "Edit…".into(),
            ..Default::default()
        });
        let mut list = PopupList::new(items, 0).filterable().footer(1);
        list.set_query("KIT");
        let labels: Vec<&str> = list.items().iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Kit 3", "Kit 13", "Kit 23", "Edit…"]);
        assert_eq!(
            list.items()[1].matches,
            std::iter::once(0..3).collect::<Vec<_>>()
        );
        assert_eq!(list.original(1), 13, "the row's index among every item");
        assert_eq!(list.original(3), 30, "the footer's too");
        // Nothing matches: a row says so, the footer stays.
        list.set_query("zzq");
        assert!(list.no_matches());
        assert_eq!(list.items().len(), 1);
        list.set_query("");
        assert_eq!(list.items().len(), 31);
        // Ten rows show; scrolling stops at the last ten of the thirty.
        assert!(!list.scroll_rows(-3), "already at the top");
        assert!(list.scroll_rows(100));
        assert_eq!(list.first, 20);
        assert!(!list.scroll_rows(1));
        assert!(list.scroll_rows(-5));
        assert_eq!(list.first, 15);
        // ↑ from the top wraps to the footer, which doesn't scroll.
        list.set_selected(0);
        list.first = 0;
        assert!(list.navigate(&actions::MOVE_UP));
        assert_eq!(list.selected_item(), Some(30));
        assert_eq!(list.first, 0);
        // The footer sits below the rows and a gap.
        let b = Rect::new(0.0, 0.0, 300.0, 400.0);
        let footer = list.row_rect(b, 30);
        assert_eq!(footer.y, 10.0 * POPUP_ROW + FOOTER_GAP);
        assert_eq!(list.row_at(b, footer.y + 1.0), Some(30));
        assert_eq!(list.row_at(b, 10.0 * POPUP_ROW + 2.0), None, "the gap");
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
