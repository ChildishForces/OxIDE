//! A tree with columns, edited in place (`NSOutlineView` with editable
//! cells): the first column nests, with a chevron on each row that holds
//! others. Built for documents of nested keys and values; what it shows
//! comes from an [`OutlineModel`], which it asks for every change.
//!
//! - **Windowed**, as a table: only rows in view are shaped and drawn, and
//!   scrolling moves pixels (`scroll_rect`).
//! - **Rows:** a click selects a row and one of its cells. A chevron opens
//!   and closes a row (with ⌥, everything in it too); → opens, ← closes
//!   and then goes to the row it's in.
//! - **Cells** are text (Enter, a double-click or typing edits it), a
//!   choice (a list opens under it) or fixed. What the model refuses stays
//!   in the cell's editor, with the reason under it.
//! - **Changes** to rows (add, remove, move, duplicate, paste) go through
//!   the model too. Which rows are open, and the selection, follow them.
//! - **Filter** by text: matching rows, and the rows they're in.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect, ShapedLine, TextStyle};
use taffy::{Dimension, Style};
use winit::event::MouseButton;

use crate::kit::widgets::basic::ui_style;
use crate::kit::widgets::popup::{Popup, PopupItem, PopupList};
use crate::kit::widgets::scrollbars::{BAR, Geometry, Scrollbars};
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId, actions,
};
use crate::text_input::{InputResult, MouseSelect, TextInput};
use crate::theme;

/// How a cell is edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellEditor {
    /// It isn't: drawn in the secondary color.
    Fixed,
    /// As text, starting from [`OutlineModel::text`].
    Text,
    /// One of these.
    Choice(Vec<String>),
}

/// A change to an outline, by the model's rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutlineAct {
    /// A cell's new text, or choice.
    Set {
        row: usize,
        column: usize,
        text: String,
    },
    /// A new row after `row`, or as the first one `inside` it.
    Add { row: usize, inside: bool },
    /// `row`, and what's in it.
    Remove { row: usize },
    /// `row` past the one after (`down`) or before it, in the same row.
    Move { row: usize, down: bool },
    /// `row` again, after it.
    Duplicate { row: usize },
    /// What [`OutlineModel::copy`] gave (or other text), placed as `Add`.
    Paste {
        row: usize,
        inside: bool,
        text: String,
    },
}

/// What an outline shows and edits: every row in order, each before the
/// rows in it, whether or not the view has them open.
pub trait OutlineModel {
    fn columns(&self) -> usize;
    fn header(&self, column: usize) -> String;
    fn rows(&self) -> usize;
    /// How many rows it's inside of.
    fn depth(&self, row: usize) -> usize;
    /// Whether it can hold rows (it may hold none).
    fn expandable(&self, row: usize) -> bool;
    /// What names the row through changes made elsewhere: its path. Open
    /// rows and the selection are remembered by it.
    fn key(&self, row: usize) -> String;
    /// What the cell shows.
    fn cell(&self, row: usize, column: usize) -> String;
    /// All of its text, to edit, where the cell shows less or otherwise.
    fn text(&self, row: usize, column: usize) -> String {
        self.cell(row, column)
    }
    fn editor(&self, row: usize, column: usize) -> CellEditor;
    /// Whether anything can be changed now.
    fn editable(&self) -> bool {
        true
    }
    /// Make a change, or say why not. Gives the row to select after it.
    fn act(&mut self, act: &OutlineAct) -> Result<Option<usize>, String>;
    /// The row as text, for the clipboard.
    fn copy(&self, row: usize) -> Option<String>;
    /// Changes whenever the contents do.
    fn version(&self) -> u64;
}

pub type SharedOutline = Rc<RefCell<dyn OutlineModel>>;

/// A right-click: where (window px), and on which of the model's rows.
pub type OutlineMenu = Box<dyn FnMut(&mut EventCx, (f32, f32), Option<usize>)>;

const ROW_H: f32 = 24.0;
const HEADER_H: f32 = 26.0;
const PAD_X: f32 = 8.0;
const INDENT: f32 = 16.0;
const CHEVRON: f32 = 16.0;
const MIN_COL: f32 = 60.0;
const MAX_AUTO_COL: f32 = 360.0;
/// The least the last column has.
const LAST_COL: f32 = 120.0;
/// How near a header's right edge the mouse resizes it.
const RESIZE_GRIP: f32 = 4.0;
/// How many rows are measured for a column's starting width.
const MEASURE_ROWS: usize = 200;
/// How much of a cell's text is drawn.
const SHOWN: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A column, its width and the mouse's x at the start.
    Resize(usize, f32, f32),
    Bars,
    /// Selecting text in the cell being edited.
    Text,
}

struct Editing {
    /// The model's row and the column.
    row: usize,
    col: usize,
    input: TextInput,
    /// Why the model refused it.
    error: Option<String>,
    /// How far the text is scrolled to keep the caret in the cell.
    scroll: f32,
    /// The line as last drawn: its x, scale and shape.
    line: Option<(f32, f32, ShapedLine)>,
}

pub struct OutlineTable {
    model: SharedOutline,
    seen: Option<u64>,
    /// The model's rows shown, in order.
    order: Vec<usize>,
    /// Open rows, by key.
    open: HashSet<String>,
    filter: String,
    /// The row last added or changed: shown whatever the filter.
    pinned: Option<String>,
    /// The active cell: its place in `order`, its key, and the column.
    row: usize,
    key: Option<String>,
    col: usize,
    editing: Option<Editing>,
    widths: Vec<f32>,
    measure: bool,
    scroll: (f32, f32),
    bars: Scrollbars,
    drag: Option<Drag>,
    text_mouse: Option<MouseSelect>,
    shaped: HashMap<(usize, usize), ShapedLine>,
    shaped_headers: HashMap<usize, ShapedLine>,
    shaped_scale: f32,
    /// An open choice's list.
    list: Option<WidgetId>,
    on_menu: Option<OutlineMenu>,
    label: String,
    empty: String,
    bounds: Rect,
}

fn style() -> TextStyle {
    ui_style(theme::UI_FONT_SIZE)
}

/// A cell's text on one line, and not all of a very long one.
fn one_line(s: &str) -> String {
    let mut out: String = s
        .chars()
        .take(SHOWN)
        .map(|c| match c {
            '\n' => '\u{21b5}',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    if s.chars().nth(SHOWN).is_some() {
        out.push('\u{2026}');
    }
    out
}

/// Where a row is after `act`, which had `held` rows in its row (itself
/// included), made `old` rows `new` and gave row `at` to select.
fn after(
    act: &OutlineAct,
    held: usize,
    (old, new): (usize, usize),
    at: usize,
    r: usize,
) -> Option<usize> {
    let later = |r: usize| (r + new).checked_sub(old);
    match *act {
        OutlineAct::Set { row, .. } if r <= row => Some(r),
        OutlineAct::Set { row, .. } if r < row + held => (old == new).then_some(r),
        OutlineAct::Remove { row } if r < row => Some(r),
        OutlineAct::Remove { row } if r < row + held => None,
        OutlineAct::Set { .. } | OutlineAct::Remove { .. } => later(r),
        OutlineAct::Move { row, .. } => Some(match r {
            r if (row..row + held).contains(&r) => r - row + at,
            r if (at..row).contains(&r) => r + held,
            r if (row + held..at + held).contains(&r) => r - held,
            r => r,
        }),
        _ if r < at => Some(r),
        _ => later(r),
    }
}

impl OutlineTable {
    pub fn new(model: SharedOutline) -> Self {
        let mut t = Self {
            model,
            seen: None,
            order: Vec::new(),
            open: HashSet::new(),
            filter: String::new(),
            pinned: None,
            row: 0,
            key: None,
            col: 0,
            editing: None,
            widths: Vec::new(),
            measure: true,
            scroll: (0.0, 0.0),
            bars: Scrollbars::new(true, true),
            drag: None,
            text_mouse: None,
            shaped: HashMap::new(),
            shaped_headers: HashMap::new(),
            shaped_scale: 0.0,
            list: None,
            on_menu: None,
            label: "Outline".into(),
            empty: crate::i18n::tr_owned("Nothing here".to_string()),
            bounds: Rect::default(),
        };
        t.sync();
        t
    }

    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Called on a right-click, once the row under it is selected.
    pub fn set_on_menu(
        &mut self,
        f: impl FnMut(&mut EventCx, (f32, f32), Option<usize>) + 'static,
    ) {
        self.on_menu = Some(Box::new(f));
    }

    /// Show rows with `text` in a cell (ignoring case), and the rows
    /// they're in; empty: all.
    pub fn set_filter(&mut self, text: &str) {
        if self.filter != text {
            self.filter = text.to_string();
            self.pinned = None;
            self.seen = None;
            self.sync();
        }
    }

    /// The selected row, by the model's.
    pub fn selected(&self) -> Option<usize> {
        self.order.get(self.row).copied()
    }

    /// Whether a row can be added at `row` (none: at the selected one),
    /// and whether `row` can be moved and removed: it's in another.
    pub fn can_change(&self, row: Option<usize>) -> (bool, bool) {
        let m = self.model.borrow();
        let nested = |r: usize| m.editable() && r < m.rows() && m.depth(r) > 0;
        let adds = |r: usize| nested(r) || m.editable() && r < m.rows() && m.expandable(r);
        (
            row.or(self.selected()).is_some_and(adds),
            row.is_some_and(nested),
        )
    }

    /// The active cell's column.
    pub fn column(&self) -> usize {
        self.col
    }

    /// Select the model's `row`, opening what it's in.
    pub fn select_row(&mut self, row: usize) {
        self.sync();
        self.reveal_row(row);
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn is_open(&self, row: usize) -> bool {
        self.open.contains(&self.model.borrow().key(row))
    }

    /// Open or close the model's `row`; `deep`: and what's in it.
    pub fn set_open(&mut self, row: usize, open: bool, deep: bool) {
        let m = self.model.borrow();
        let end = if deep {
            row + self.held(row)
        } else {
            (row + 1).min(m.rows())
        };
        let mut hides = None;
        for r in (row..end).filter(|r| m.expandable(*r)) {
            if open {
                self.open.insert(m.key(r));
            } else {
                self.open.remove(&m.key(r));
            }
        }
        // Closed over the selection: it goes to the closed row.
        if !open
            && self
                .selected()
                .is_some_and(|s| s > row && s < row + self.held(row))
        {
            hides = Some(m.key(row));
        }
        drop(m);
        if hides.is_some() {
            self.key = hides;
        }
        self.seen = None;
        self.sync();
    }

    /// Open or close every row (the outermost ones stay open).
    pub fn set_all_open(&mut self, open: bool) {
        let m = self.model.borrow();
        self.open = (0..m.rows())
            .filter(|&r| m.expandable(r) && (open || m.depth(r) == 0))
            .map(|r| m.key(r))
            .collect();
        drop(m);
        self.seen = None;
        self.sync();
    }

    // ── Changes ────────────────────────────────────────────────────────

    /// Rows the model's `row` takes with those in it.
    fn held(&self, row: usize) -> usize {
        let m = self.model.borrow();
        if row >= m.rows() {
            return 0;
        }
        let d = m.depth(row);
        1 + (row + 1..m.rows()).take_while(|r| m.depth(*r) > d).count()
    }

    /// Ask the model for a change; open rows and the selection follow it.
    pub fn act(&mut self, act: OutlineAct) -> Result<(), String> {
        self.sync();
        let row = match act {
            OutlineAct::Set { row, .. }
            | OutlineAct::Add { row, .. }
            | OutlineAct::Remove { row }
            | OutlineAct::Move { row, .. }
            | OutlineAct::Duplicate { row }
            | OutlineAct::Paste { row, .. } => row,
        };
        let held = self.held(row);
        let (old, open) = {
            let m = self.model.borrow();
            let open: Vec<usize> = (0..m.rows())
                .filter(|&r| m.expandable(r) && self.open.contains(&m.key(r)))
                .collect();
            (m.rows(), open)
        };
        let at = self.model.borrow_mut().act(&act)?;
        let m = self.model.borrow();
        let new = m.rows();
        self.open = open
            .into_iter()
            .filter_map(|r| after(&act, held, (old, new), at.unwrap_or(row), r))
            .filter(|r| *r < new)
            .map(|r| m.key(r))
            .collect();
        drop(m);
        self.seen = None;
        match at {
            Some(at) => self.reveal_row(at),
            None => {
                self.sync();
            }
        }
        Ok(())
    }

    /// Whether a new row for the selected one goes inside it: it's open,
    /// or outermost.
    fn goes_inside(&self, row: usize) -> bool {
        let m = self.model.borrow();
        m.expandable(row) && (m.depth(row) == 0 || self.open.contains(&m.key(row)))
    }

    /// A new row: the first in the selected row if that's open, else after
    /// it. Its first text cell is ready to edit.
    pub fn add_row(&mut self) -> Result<(), String> {
        let Some(row) = self.selected() else {
            return Ok(());
        };
        let inside = self.goes_inside(row);
        self.act(OutlineAct::Add { row, inside })?;
        let Some(row) = self.selected() else {
            return Ok(());
        };
        let text = (0..self.widths.len()).find_map(|c| {
            let m = self.model.borrow();
            (m.editor(row, c) == CellEditor::Text).then(|| (c, m.text(row, c)))
        });
        if let Some((c, t)) = text {
            self.col = c;
            self.start(row, c, t, true);
        }
        Ok(())
    }

    pub fn remove_row(&mut self) -> Result<(), String> {
        self.with_selected(|row| OutlineAct::Remove { row })
    }

    pub fn move_row(&mut self, down: bool) -> Result<(), String> {
        self.with_selected(|row| OutlineAct::Move { row, down })
    }

    pub fn duplicate_row(&mut self) -> Result<(), String> {
        self.with_selected(|row| OutlineAct::Duplicate { row })
    }

    pub fn paste_text(&mut self, text: &str) -> Result<(), String> {
        let Some(row) = self.selected() else {
            return Ok(());
        };
        let inside = self.goes_inside(row);
        self.act(OutlineAct::Paste {
            row,
            inside,
            text: text.to_string(),
        })
    }

    /// The selected row as text.
    pub fn copy_text(&self) -> Option<String> {
        self.model.borrow().copy(self.selected()?)
    }

    fn with_selected(&mut self, act: impl Fn(usize) -> OutlineAct) -> Result<(), String> {
        match self.selected() {
            Some(row) => self.act(act(row)),
            None => Ok(()),
        }
    }

    // ── What's shown ───────────────────────────────────────────────────

    /// The rows shown again, if the model, the filter or what's open
    /// changed. The selection stays on its row where that's still shown.
    fn sync(&mut self) -> bool {
        let m = self.model.borrow();
        let version = m.version();
        if self.seen == Some(version) {
            return false;
        }
        let rows = m.rows();
        let cols = m.columns();
        // A new document: its outermost rows open.
        if self.order.is_empty() && self.open.is_empty() {
            self.open = (0..rows)
                .filter(|&r| m.depth(r) == 0 && m.expandable(r))
                .map(|r| m.key(r))
                .collect();
            self.measure = true;
        }
        let mut order = Vec::new();
        if self.filter.is_empty() {
            let mut r = 0;
            // Rows deeper than this are in a closed one.
            let mut closed: Option<usize> = None;
            while r < rows {
                let d = m.depth(r);
                if closed.is_none_or(|c| d <= c) {
                    order.push(r);
                    closed = (m.expandable(r) && !self.open.contains(&m.key(r))).then_some(d);
                }
                r += 1;
            }
        } else {
            let needle = self.filter.to_lowercase();
            // The rows this one is in, and whether each is shown already.
            let mut path: Vec<(usize, bool)> = Vec::new();
            for r in 0..rows {
                path.truncate(m.depth(r));
                path.push((r, false));
                if (0..cols).any(|c| m.cell(r, c).to_lowercase().contains(&needle))
                    || self.pinned.as_ref().is_some_and(|k| m.key(r) == *k)
                {
                    for (p, shown) in &mut path {
                        if !std::mem::replace(shown, true) {
                            order.push(*p);
                        }
                    }
                }
            }
        }
        let row = self
            .key
            .as_ref()
            .and_then(|k| order.iter().position(|r| m.key(*r) == *k))
            .unwrap_or(self.row.min(order.len().saturating_sub(1)));
        self.row = row;
        self.key = order.get(row).map(|r| m.key(*r));
        if self.widths.len() != cols {
            self.widths = vec![100.0; cols];
            self.measure = true;
        }
        self.col = self.col.min(cols.saturating_sub(1));
        // The text changed under the cell being edited: it may be another
        // row's now.
        if self.seen.is_some() && self.seen != Some(version) {
            self.editing = None;
        }
        drop(m);
        self.order = order;
        self.seen = Some(version);
        self.shaped.clear();
        self.shaped_headers.clear();
        true
    }

    /// Select the model's `row`, opening the rows it's in.
    fn reveal_row(&mut self, row: usize) {
        let m = self.model.borrow();
        if row < m.rows() {
            let mut d = m.depth(row);
            for r in (0..row).rev() {
                if m.depth(r) < d {
                    d = m.depth(r);
                    self.open.insert(m.key(r));
                }
            }
            self.key = Some(m.key(row));
            self.pinned = self.key.clone();
        }
        drop(m);
        self.seen = None;
        self.sync();
        self.scroll_into_view();
    }

    // ── Geometry ───────────────────────────────────────────────────────

    /// A column's width; the last one takes what's left.
    fn width(&self, col: usize) -> f32 {
        let w = self.widths.get(col).copied().unwrap_or(0.0);
        if col + 1 == self.widths.len() {
            let before: f32 = self.widths[..col].iter().sum();
            w.max(self.bounds.w - before)
        } else {
            w
        }
    }

    fn col_x(&self, col: usize) -> f32 {
        self.widths[..col.min(self.widths.len())].iter().sum()
    }

    fn body(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y + HEADER_H, b.w, (b.h - HEADER_H).max(0.0))
    }

    fn content(&self) -> (f32, f32) {
        let last = self.widths.len().saturating_sub(1);
        (
            self.col_x(last) + self.width(last),
            self.order.len() as f32 * ROW_H,
        )
    }

    fn geometry(&self) -> Geometry {
        Geometry {
            view: self.body(),
            content: self.content(),
            offset: self.scroll,
        }
    }

    fn row_rect(&self, v: usize) -> Rect {
        let body = self.body();
        Rect::new(
            body.x,
            body.y + v as f32 * ROW_H - self.scroll.1,
            body.w,
            ROW_H,
        )
    }

    fn cell_rect(&self, v: usize, col: usize) -> Rect {
        let r = self.row_rect(v);
        Rect::new(
            r.x + self.col_x(col) - self.scroll.0,
            r.y,
            self.width(col),
            ROW_H,
        )
    }

    /// Where a cell's text goes: past the first column's nesting.
    fn text_rect(&self, v: usize, col: usize) -> Rect {
        let r = self.cell_rect(v, col);
        if col != 0 {
            return r;
        }
        let depth = self
            .order
            .get(v)
            .map_or(0, |r| self.model.borrow().depth(*r));
        let x = depth as f32 * INDENT + CHEVRON;
        Rect::new(r.x + x, r.y, (r.w - x).max(0.0), r.h)
    }

    fn col_at(&self, x: f32) -> Option<usize> {
        let mut left = self.bounds.x - self.scroll.0;
        (0..self.widths.len()).find(|&c| {
            let from = left;
            left += self.width(c);
            x >= from && x < left
        })
    }

    fn row_at(&self, y: f32) -> Option<usize> {
        let r = ((y - self.body().y + self.scroll.1) / ROW_H).floor();
        (r >= 0.0 && (r as usize) < self.order.len()).then_some(r as usize)
    }

    /// The column whose right edge is near `x` (not the last's: it ends
    /// where the view does).
    fn grip_at(&self, x: f32) -> Option<usize> {
        (0..self.widths.len().saturating_sub(1)).find(|&c| {
            let right = self.bounds.x + self.col_x(c + 1) - self.scroll.0;
            (x - right).abs() <= RESIZE_GRIP
        })
    }

    fn clamped(&self, to: (f32, f32), s: f32) -> (f32, f32) {
        let body = self.body();
        let (w, h) = self.content();
        let snap = |v: f32, max: f32| (v.clamp(0.0, max.max(0.0)) * s).round() / s;
        (snap(to.0, w - body.w), snap(to.1, h - body.h))
    }

    /// The scroll that shows the active cell.
    fn showing_active(&self) -> (f32, f32) {
        let body = self.body();
        let mut to = self.scroll;
        let (x0, x1) = (
            self.col_x(self.col),
            self.col_x(self.col) + self.width(self.col).min(body.w),
        );
        let (y0, y1) = (self.row as f32 * ROW_H, (self.row + 1) as f32 * ROW_H);
        if x0 < to.0 {
            to.0 = x0;
        } else if x1 > to.0 + body.w {
            to.0 = x1 - body.w;
        }
        if y0 < to.1 {
            to.1 = y0;
        } else if y1 > to.1 + body.h {
            to.1 = y1 - body.h;
        }
        to
    }

    /// Scroll to the active cell when everything is drawn again anyway.
    fn scroll_into_view(&mut self) {
        if self.bounds.h > 0.0 {
            let s = if self.shaped_scale > 0.0 {
                self.shaped_scale
            } else {
                1.0
            };
            self.scroll = self.clamped(self.showing_active(), s);
        }
    }

    /// Scroll to `to`, moving what's drawn.
    fn scroll_to(&mut self, cx: &mut EventCx, to: (f32, f32)) {
        let to = self.clamped(to, cx.scale());
        let (dx, dy) = (self.scroll.0 - to.0, self.scroll.1 - to.1);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let (b, body) = (self.bounds, self.body());
        // A refusal's note stays by its cell but isn't clipped to it, and
        // the filled row spans the view: both are drawn again.
        if dy != 0.0 {
            cx.scroll_rect(body, 0.0, dy);
        }
        if dx != 0.0 {
            cx.scroll_rect(b, dx, 0.0);
        }
        self.scroll = to;
        if self.editing.is_some() {
            cx.set_needs_display();
        }
        if dy != 0.0 {
            self.bars.wake_v();
        }
        if dx != 0.0 {
            self.bars.wake_h();
        }
        self.redraw_bars(cx);
        // The bars' pixels moved with the rows, out of their tracks too:
        // where they went is drawn again.
        let geo = self.geometry();
        for r in [self.bars.v_track(&geo), self.bars.h_track(&geo)]
            .into_iter()
            .flatten()
        {
            cx.set_needs_display_in(Rect::new(r.x + dx, r.y + dy, r.w, r.h));
        }
        cx.accessibility_changed();
    }

    fn redraw_bars(&self, cx: &mut EventCx) {
        let geo = self.geometry();
        for r in [self.bars.v_track(&geo), self.bars.h_track(&geo)]
            .into_iter()
            .flatten()
        {
            cx.set_needs_display_in(r);
        }
    }

    // ── Selection and editing ──────────────────────────────────────────

    fn select_in(&mut self, cx: &mut EventCx, v: usize, col: usize) {
        if self.order.is_empty() {
            return;
        }
        let v = v.min(self.order.len() - 1);
        let old = self.row;
        self.row = v;
        self.col = col.min(self.widths.len().saturating_sub(1));
        self.key = Some(self.model.borrow().key(self.order[v]));
        let to = self.showing_active();
        cx.set_needs_display_in(self.row_rect(old));
        self.scroll_to(cx, to);
        cx.set_needs_display_in(self.row_rect(old));
        cx.set_needs_display_in(self.row_rect(v));
        cx.accessibility_changed();
    }

    fn start(&mut self, row: usize, col: usize, text: String, all: bool) {
        self.editing = Some(Editing {
            row,
            col,
            input: TextInput {
                caret: text.len(),
                anchor: all.then_some(0),
                text,
                ..Default::default()
            },
            error: None,
            scroll: 0.0,
            line: None,
        });
    }

    /// Edit the active cell: its text (`typed` instead of it), or its
    /// choices' list.
    fn edit(&mut self, cx: &mut EventCx, typed: Option<&str>) -> bool {
        let Some(row) = self.selected() else {
            return false;
        };
        let editor = self.model.borrow().editor(row, self.col);
        match editor {
            CellEditor::Fixed => false,
            CellEditor::Text => {
                let text = match typed {
                    Some(t) => t.to_string(),
                    None => self.model.borrow().text(row, self.col),
                };
                self.start(row, self.col, text, typed.is_none());
                let to = self.showing_active();
                self.scroll_to(cx, to);
                cx.set_needs_display_in(self.row_rect(self.row));
                true
            }
            CellEditor::Choice(options) => {
                if typed.is_some_and(|t| t != " ") {
                    return false;
                }
                self.open_choices(cx, row, options);
                true
            }
        }
    }

    fn open_choices(&mut self, cx: &mut EventCx, row: usize, options: Vec<String>) {
        if self.list.is_some_and(|o| cx.is_overlay(o)) {
            return;
        }
        let to = self.showing_active();
        self.scroll_to(cx, to);
        let col = self.col;
        let overlay = cx.show_overlay(
            Popup::default(),
            self.cell_rect(self.row, col),
            OverlayOptions {
                placement: Placement::Below,
                gap: 2.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        cx.animate_overlay(overlay);
        let now = self.model.borrow().cell(row, col);
        let at = options.iter().position(|o| *o == now).unwrap_or(0);
        let items = options
            .iter()
            .map(|t| PopupItem {
                label: t.clone(),
                ..Default::default()
            })
            .collect();
        let me = cx.id();
        let mut list = PopupList::new(items, 0)
            .ui_font()
            .hover_selects()
            .on_accept(move |cx, i| {
                if let (Some(text), Some(t)) = (options.get(i), cx.tree.get_mut::<OutlineTable>(me))
                    && *text != now
                {
                    // Every choice offered is one the model takes.
                    let _ = t.act(OutlineAct::Set {
                        row,
                        column: col,
                        text: text.clone(),
                    });
                }
            });
        list.set_selected(at);
        list.overlay = Some(overlay);
        cx.add_child(overlay, list);
        self.list = Some(overlay);
    }

    /// Give the model the text being edited. False when it was refused:
    /// the editor stays, saying why.
    fn commit(&mut self, cx: &mut EventCx) -> bool {
        let Some(mut e) = self.editing.take() else {
            return true;
        };
        cx.set_needs_display();
        let unchanged = self.model.borrow().text(e.row, e.col) == e.input.text;
        if unchanged {
            return true;
        }
        match self.act(OutlineAct::Set {
            row: e.row,
            column: e.col,
            text: e.input.text.clone(),
        }) {
            Ok(()) => true,
            Err(why) => {
                e.error = Some(why);
                self.editing = Some(e);
                false
            }
        }
    }

    fn cancel(&mut self, cx: &mut EventCx) -> bool {
        let was = self.editing.take().is_some();
        if was {
            cx.set_needs_display();
        }
        was
    }

    /// The byte of the edited text under `x`.
    fn byte_at(&self, x: f32) -> Option<usize> {
        let e = self.editing.as_ref()?;
        let (ox, scale, line) = e.line.as_ref()?;
        Some(line.byte_for_x((x - ox) * scale).min(e.input.text.len()))
    }

    /// The edited text changed: what was refused may not be now.
    fn edited(&mut self, cx: &mut EventCx) {
        let refused = self.editing.as_mut().and_then(|e| e.error.take()).is_some();
        if refused {
            cx.set_needs_display();
        } else {
            cx.set_needs_display_in(self.row_rect(self.row));
        }
    }

    fn toggle(&mut self, cx: &mut EventCx, v: usize, deep: bool) {
        // Filtered: everything shown is open.
        let Some(&row) = self.order.get(v).filter(|_| self.filter.is_empty()) else {
            return;
        };
        let open = !self.is_open(row);
        self.set_open(row, open, deep);
        self.scroll = self.clamped(self.scroll, cx.scale());
        cx.set_needs_display();
        cx.accessibility_changed();
    }

    /// A row's change asked for with a key: done, or a beep's worth of
    /// nothing (a row that can't move further).
    fn changed(&mut self, cx: &mut EventCx, _done: Result<(), String>) -> bool {
        cx.set_needs_display();
        cx.accessibility_changed();
        true
    }

    fn measure_widths(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        let m = self.model.borrow();
        let st = style();
        let mut bold = st.clone();
        bold.weight = 600.0;
        let last = self.widths.len().saturating_sub(1);
        for (c, width) in self.widths.iter_mut().enumerate() {
            // The last takes what the view has left: as wide as its longest
            // value, it would push the first ones out of view.
            if c == last {
                *width = LAST_COL;
                continue;
            }
            let mut wide = |t: &str, st: &TextStyle| {
                text.shape_line(t, &[], theme::TEXT.get(), st, scale).width / scale
            };
            let mut w = wide(&m.header(c), &bold);
            for r in 0..m.rows().min(MEASURE_ROWS) {
                let extra = match c {
                    0 => m.depth(r) as f32 * INDENT + CHEVRON,
                    _ if matches!(m.editor(r, c), CellEditor::Choice(_)) => CHEVRON,
                    _ => 0.0,
                };
                w = w.max(wide(&one_line(&m.cell(r, c)), &st) + extra);
            }
            *width = (w + 2.0 * PAD_X).clamp(MIN_COL, MAX_AUTO_COL).ceil();
        }
        self.measure = false;
    }

    /// The cell being edited, over its row, and why its text was refused.
    fn draw_editor(&mut self, cx: &mut DrawCx, focused: bool) {
        let s = cx.scale;
        let st = style();
        let (cell, area) = (
            self.cell_rect(self.row, self.col),
            self.text_rect(self.row, self.col),
        );
        let body = self.body();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        cx.scene.quad(Quad::fill(area, theme::DIALOG.get()));
        let (shown, _, caret) = e.input.display();
        let line = cx.text.shape_line(&shown, &[], theme::TEXT.get(), &st, s);
        // The caret kept in the cell.
        let (x, room) = (line.x_for_byte(caret) / s, area.w - 2.0 * PAD_X);
        let most = (line.width / s + 2.0 - room).max(0.0);
        e.scroll = e
            .scroll
            .clamp((x + 2.0 - room).max(0.0), x.max(0.0))
            .min(most.max(x + 2.0 - room).max(0.0));
        let h = st.size * st.line_height;
        let snap = |v: f32| (v * s).round() / s;
        let origin = (
            snap(area.x + PAD_X - e.scroll),
            snap(area.y + (ROW_H - h) / 2.0),
        );
        cx.scene.push_clip(Rect::new(
            area.x + 2.0,
            area.y,
            (area.w - 4.0).max(0.0),
            area.h,
        ));
        let line = e.input.paint_with_caret(
            cx.scene,
            cx.text,
            s,
            origin,
            &st,
            theme::TEXT.get(),
            focused,
        );
        cx.scene.pop_clip();
        e.line = Some((origin.0, s, line));
        let Some(why) = &e.error else {
            return;
        };
        cx.scene
            .quad(Quad::fill(cell, Color::TRANSPARENT).border(2.0, theme::ERROR.get()));
        let line = cx
            .text
            .shape_line(why, &[], theme::ERROR_TEXT.get(), &st, s);
        let w = (line.width / s + 2.0 * PAD_X).min(body.w - 8.0).ceil();
        // Under the cell, or over it at the bottom.
        let y = if cell.y + 2.0 * ROW_H + 2.0 <= body.y + body.h {
            cell.y + ROW_H + 2.0
        } else {
            cell.y - ROW_H - 2.0
        };
        let x = area.x.min(body.x + body.w - w - 4.0).max(body.x + 4.0);
        // Over the text of the row it covers.
        cx.scene.push_layer();
        let note = Rect::new(snap(x), snap(y), w, ROW_H);
        cx.scene.quad(
            Quad::fill(note, theme::DIALOG.get())
                .rounded(4.0)
                .border(1.0, theme::ERROR.get()),
        );
        cx.scene.push_clip(note);
        let ty = snap(note.y + (ROW_H - line.height / s) / 2.0);
        cx.text.paint_line(cx.scene, &line, (note.x + PAD_X, ty));
        cx.scene.pop_clip();
    }
}

impl Widget for OutlineTable {
    /// The I-beam over the cell being edited.
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let e = self.editing.as_ref()?;
        let (v, c) = self.row_at(pos.1).zip(self.col_at(pos.0))?;
        (pos.1 >= self.bounds.y + HEADER_H
            && self.order.get(v) == Some(&e.row)
            && c == e.col
            && !self.bars.hit(&self.geometry(), pos))
        .then_some(winit::window::CursorIcon::Text)
    }

    fn theme_changed(&mut self) {
        self.shaped.clear();
        self.shaped_headers.clear();
    }

    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(0.0),
                height: taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        self.sync();
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        if self.shaped_scale != s {
            self.shaped.clear();
            self.shaped_headers.clear();
            self.shaped_scale = s;
        }
        if self.measure {
            self.measure_widths(cx.text, s);
        }
        let body = self.body();
        cx.scene.quad(Quad::fill(b, theme::BG.get()));
        let m = self.model.clone();
        let m = m.borrow();
        let st = style();
        let first = (self.scroll.1 / ROW_H) as usize;
        let last = ((self.scroll.1 + body.h) / ROW_H).ceil() as usize + 1;
        let cols: Vec<usize> = (0..self.widths.len())
            .filter(|&c| {
                let x = b.x + self.col_x(c) - self.scroll.0;
                x + self.width(c) > b.x && x < b.x + b.w
            })
            .collect();
        let grid = theme::TABLE_GRID.get();
        let focused = cx.is_focused() && cx.is_window_focused();
        let snap = |v: f32| (v * s).round() / s;
        // ── The rows ──
        cx.scene.push_clip(body);
        for v in first..last.min(self.order.len()) {
            let row = self.order[v];
            let r = self.row_rect(v);
            if !cx.scene.shows(r) {
                continue;
            }
            if v == self.row {
                cx.scene.quad(Quad::fill(
                    r,
                    if focused {
                        theme::SELECTION.get().with_alpha(0.35)
                    } else {
                        theme::SELECTION_INACTIVE.get().with_alpha(0.5)
                    },
                ));
            }
            for &c in &cols {
                let cell = self.cell_rect(v, c);
                let mut area = self.text_rect(v, c);
                if c == 0 && m.expandable(row) {
                    let open = !self.filter.is_empty() || self.open.contains(&m.key(row));
                    let icon = if open {
                        crate::icons::chevron_down()
                    } else {
                        crate::icons::chevron_right()
                    };
                    cx.scene.push_clip(cell);
                    cx.text.paint_icon(
                        cx.scene,
                        icon,
                        (snap(area.x - 12.0), snap(cell.y + (ROW_H - 16.0) / 2.0)),
                        16.0,
                        0.8,
                    );
                    cx.scene.pop_clip();
                }
                if self
                    .editing
                    .as_ref()
                    .is_some_and(|e| e.row == row && e.col == c)
                {
                    continue;
                }
                let editor = m.editor(row, c);
                if matches!(editor, CellEditor::Choice(_)) {
                    area.w = (area.w - CHEVRON).max(0.0);
                    cx.text.paint_icon(
                        cx.scene,
                        crate::icons::chevron_down(),
                        (
                            snap(area.x + area.w - 2.0),
                            snap(cell.y + (ROW_H - 12.0) / 2.0),
                        ),
                        12.0,
                        if v == self.row { 0.8 } else { 0.4 },
                    );
                }
                let line = self.shaped.entry((row, c)).or_insert_with(|| {
                    let color = match editor {
                        CellEditor::Fixed => theme::UI_TEXT_SECONDARY.get(),
                        _ => theme::TEXT.get(),
                    };
                    cx.text
                        .shape_line(&one_line(&m.cell(row, c)), &[], color, &st, s)
                });
                let ty = snap(cell.y + (ROW_H - line.height / s) / 2.0);
                cx.scene.push_clip(Rect::new(
                    area.x + 1.0,
                    area.y,
                    (area.w - 2.0).max(0.0),
                    area.h,
                ));
                cx.text.paint_line(cx.scene, line, (area.x + PAD_X, ty));
                cx.scene.pop_clip();
            }
            cx.scene.quad(Quad::fill(
                Rect::new(r.x, r.y + ROW_H - 1.0, r.w, 1.0),
                grid,
            ));
        }
        for &c in cols.iter().filter(|c| **c + 1 < self.widths.len()) {
            let x = b.x + self.col_x(c + 1) - self.scroll.0 - 1.0;
            cx.scene
                .quad(Quad::fill(Rect::new(x, body.y, 1.0, body.h), grid));
        }
        if !self.order.is_empty() && !self.widths.is_empty() {
            let accent = if focused {
                theme::ACCENT.get()
            } else {
                theme::TEXT_MUTED.get()
            };
            cx.scene.quad(
                Quad::fill(self.cell_rect(self.row, self.col), Color::TRANSPARENT)
                    .border(2.0, accent),
            );
        }
        drop(m);
        self.draw_editor(cx, focused);
        cx.scene.pop_clip();
        // ── The header ──
        let header = Rect::new(b.x, b.y, b.w, HEADER_H);
        cx.scene
            .quad(Quad::fill(header, theme::TABLE_GRID_HEADER.get()));
        cx.scene.push_clip(header);
        let mut bold = st.clone();
        bold.weight = 600.0;
        for &c in &cols {
            let r = Rect::new(
                b.x + self.col_x(c) - self.scroll.0,
                b.y,
                self.width(c),
                HEADER_H,
            );
            let title = &self.model;
            let line = self.shaped_headers.entry(c).or_insert_with(|| {
                cx.text
                    .shape_line(&title.borrow().header(c), &[], theme::TEXT.get(), &bold, s)
            });
            let ty = snap(r.y + (HEADER_H - line.height / s) / 2.0);
            // Over the names, past the chevrons.
            let x = r.x + PAD_X + if c == 0 { CHEVRON } else { 0.0 };
            cx.scene
                .push_clip(Rect::new(r.x, r.y, (r.w - 2.0).max(0.0), r.h));
            cx.text.paint_line(cx.scene, line, (x, ty));
            cx.scene.pop_clip();
            if c + 1 < self.widths.len() {
                cx.scene.quad(Quad::fill(
                    Rect::new(r.x + r.w - 1.0, r.y, 1.0, HEADER_H),
                    grid,
                ));
            }
        }
        cx.scene.pop_clip();
        cx.scene.quad(Quad::fill(
            Rect::new(b.x, b.y + HEADER_H - 1.0, b.w, 1.0),
            grid,
        ));
        if self.order.is_empty() {
            let msg = if self.filter.is_empty() {
                self.empty.clone()
            } else {
                crate::i18n::tr_owned("No rows match the filter".to_string())
            };
            let line = cx
                .text
                .shape_line(&msg, &[], theme::UI_TEXT_SECONDARY.get(), &st, s);
            cx.text
                .paint_line(cx.scene, &line, (body.x + PAD_X, body.y + 8.0));
        }
        let geo = self.geometry();
        self.bars.draw(cx.scene, &geo);
        if let Some(at) = self.bars.v_hides_at(&geo)
            && let Some(r) = self.bars.v_track(&geo)
        {
            cx.set_needs_display_in_at(r, at);
        }
        if let Some(at) = self.bars.h_hides_at(&geo)
            && let Some(r) = self.bars.h_track(&geo)
        {
            cx.set_needs_display_in_at(r, at);
        }
        // Too many shaped cells: only those in view.
        if self.shaped.len() > 4000 {
            let near: HashSet<usize> = self
                .order
                .iter()
                .skip(first)
                .take(last - first)
                .copied()
                .collect();
            self.shaped.retain(|(r, _), _| near.contains(r));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.sync();
        self.bounds = cx.bounds();
        let (b, body) = (self.bounds, self.body());
        match event {
            Event::MouseDown {
                pos,
                button,
                click_count,
            } => {
                cx.request_focus();
                let geo = self.geometry();
                if *button == MouseButton::Left && self.bars.hit(&geo, *pos) {
                    self.drag = Some(Drag::Bars);
                    if let Some(to) = self.bars.press(&geo, *pos) {
                        self.scroll_to(cx, to);
                    }
                    self.redraw_bars(cx);
                    return true;
                }
                if pos.1 < b.y + HEADER_H {
                    if *button == MouseButton::Left
                        && let Some(c) = self.grip_at(pos.0)
                    {
                        self.drag = Some(Drag::Resize(c, self.widths[c], pos.0));
                    }
                    return true;
                }
                let hit = self.row_at(pos.1).zip(self.col_at(pos.0));
                // In the text being edited: its caret and selection.
                if let (Some((v, c)), Some(e)) = (hit, &self.editing)
                    && self.order[v] == e.row
                    && c == e.col
                {
                    let shift = cx.modifiers().shift_key();
                    let byte = self.byte_at(pos.0);
                    if let (Some(byte), Some(e)) = (byte, self.editing.as_mut())
                        && *button == MouseButton::Left
                        && e.input.preedit.is_none()
                    {
                        self.text_mouse = Some(e.input.mouse_down(byte, *pos, *click_count, shift));
                        self.drag = Some(Drag::Text);
                        cx.set_needs_display_in(self.row_rect(v));
                    }
                    return true;
                }
                // Elsewhere: it's put in the model first, which may refuse.
                if !self.commit(cx) {
                    return true;
                }
                let hit = self.row_at(pos.1).zip(self.col_at(pos.0));
                if let Some((v, c)) = hit {
                    let again = self.row == v && self.col == c;
                    let chevron = c == 0
                        && self.model.borrow().expandable(self.order[v])
                        && (self.text_rect(v, 0).x - 14.0..self.text_rect(v, 0).x + 4.0)
                            .contains(&pos.0);
                    self.select_in(cx, v, c);
                    if *button == MouseButton::Left {
                        let row = self.order[v];
                        let choice =
                            matches!(self.model.borrow().editor(row, c), CellEditor::Choice(_));
                        if chevron {
                            self.toggle(cx, v, cx.modifiers().alt_key());
                        } else if choice {
                            // Its ▾ at once; elsewhere, once it's selected.
                            let cell = self.cell_rect(v, c);
                            if again || pos.0 >= cell.x + cell.w - CHEVRON - 4.0 {
                                self.edit(cx, None);
                            }
                        } else if *click_count == 2 && !self.edit(cx, None) {
                            self.toggle(cx, v, false);
                        }
                    }
                }
                if *button == MouseButton::Right {
                    let row = hit.and_then(|(v, _)| self.order.get(v).copied());
                    if let Some(f) = &mut self.on_menu {
                        f(cx, *pos, row);
                    }
                }
                true
            }
            Event::MouseDragged { pos } => {
                match self.drag {
                    Some(Drag::Text) => {
                        let byte = self.byte_at(pos.0);
                        if let (Some(byte), Some(m), Some(e)) =
                            (byte, self.text_mouse.as_mut(), self.editing.as_mut())
                            && e.input.mouse_drag(m, byte, *pos)
                        {
                            cx.set_needs_display_in(self.row_rect(self.row));
                        }
                    }
                    Some(Drag::Bars) => {
                        if let Some(to) = self.bars.drag(&self.geometry(), *pos) {
                            self.scroll_to(cx, to);
                        }
                    }
                    Some(Drag::Resize(c, w, x)) => {
                        let w = (w + pos.0 - x).max(MIN_COL).round();
                        if w != self.widths[c] {
                            self.widths[c] = w;
                            self.scroll = self.clamped(self.scroll, cx.scale());
                            cx.set_needs_display();
                        }
                    }
                    None => {}
                }
                true
            }
            Event::MouseUp { .. } => {
                if self.drag == Some(Drag::Bars) {
                    self.bars.release();
                    self.redraw_bars(cx);
                }
                self.drag = None;
                self.text_mouse = None;
                true
            }
            Event::Magnify { .. }
            | Event::FilesOver { .. }
            | Event::FilesLeft
            | Event::FilesDropped { .. }
            | Event::DragTaken
            | Event::KeyUp(_) => false,
            Event::Scroll { dx, dy, .. } => {
                self.scroll_to(cx, (self.scroll.0 + dx, self.scroll.1 + dy));
                true
            }
            // Near an edge its bar shows, to be grabbed (D-411).
            Event::MouseMoved { pos } => {
                let geo = self.geometry();
                let before = (self.bars.v_track(&geo), self.bars.h_track(&geo));
                if geo.content.1 > body.h && pos.0 >= body.x + body.w - 2.0 * BAR {
                    self.bars.wake_v();
                }
                if geo.content.0 > body.w && pos.1 >= body.y + body.h - 2.0 * BAR {
                    self.bars.wake_h();
                }
                if before != (self.bars.v_track(&geo), self.bars.h_track(&geo)) {
                    self.redraw_bars(cx);
                }
                false
            }
            Event::MouseExited | Event::MouseEntered => false,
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
                let Some(e) = self.editing.as_mut() else {
                    // Typing over a cell edits it, from what's typed.
                    let typed = match event {
                        Event::Ime(winit::event::Ime::Commit(t)) => Some(t.clone()),
                        Event::KeyDown(k) => k.text.as_ref().map(|t| t.to_string()),
                        _ => None,
                    }
                    .filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
                    return typed.is_some_and(|t| self.edit(cx, Some(&t)));
                };
                if e.input.handle(&we) == InputResult::Ignored {
                    return false;
                }
                self.edited(cx);
                true
            }
            Event::FocusGained => {
                cx.set_needs_display();
                true
            }
            // What was typed is kept, unless the model won't have it.
            Event::FocusLost => {
                if !self.commit(cx) {
                    self.editing = None;
                }
                cx.set_needs_display();
                true
            }
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        use actions::*;
        self.sync();
        self.bounds = cx.bounds();
        let a = action;
        let last_col = self.widths.len().saturating_sub(1);
        if self.editing.is_some() {
            if *a == INSERT_NEWLINE {
                self.commit(cx);
                return true;
            }
            if *a == INSERT_TAB || *a == INSERT_BACKTAB {
                if self.commit(cx) {
                    self.tab(cx, *a == INSERT_TAB);
                    let text = self.selected().is_some_and(|r| {
                        self.model.borrow().editor(r, self.col) == CellEditor::Text
                    });
                    if text {
                        self.edit(cx, None);
                    }
                }
                return true;
            }
            if *a == CANCEL {
                return self.cancel(cx);
            }
            let Some(e) = self.editing.as_mut() else {
                return false;
            };
            if e.input.perform(a) == InputResult::Ignored {
                return false;
            }
            self.edited(cx);
            return true;
        }
        let Some(row) = self.selected() else {
            return false;
        };
        let (v, c) = (self.row, self.col);
        let page = ((self.body().h / ROW_H) as usize).max(1);
        let end = self.order.len().saturating_sub(1);
        let target = match a {
            x if *x == MOVE_UP => Some((v.saturating_sub(1), c)),
            x if *x == MOVE_DOWN => Some((v + 1, c)),
            x if *x == PAGE_UP => Some((v.saturating_sub(page), c)),
            x if *x == PAGE_DOWN => Some((v + page, c)),
            x if *x == MOVE_TO_BEGINNING_OF_LINE => Some((v, 0)),
            x if *x == MOVE_TO_END_OF_LINE => Some((v, last_col)),
            x if *x == MOVE_TO_BEGINNING_OF_DOCUMENT => Some((0, c)),
            x if *x == MOVE_TO_END_OF_DOCUMENT => Some((end, c)),
            _ => None,
        };
        if let Some((v, c)) = target {
            self.select_in(cx, v, c);
            return true;
        }
        let expandable = self.model.borrow().expandable(row);
        let open = self.is_open(row) || !self.filter.is_empty();
        if *a == MOVE_RIGHT {
            if c == 0 && expandable && !open {
                self.toggle(cx, v, false);
            } else {
                self.select_in(cx, v, c + 1);
            }
            return true;
        }
        if *a == MOVE_LEFT {
            if c > 0 {
                self.select_in(cx, v, c - 1);
            } else if expandable && open && self.filter.is_empty() {
                self.toggle(cx, v, false);
            } else {
                let parent = {
                    let m = self.model.borrow();
                    let d = m.depth(row);
                    (0..v).rev().find(|p| m.depth(self.order[*p]) < d)
                };
                if let Some(p) = parent {
                    self.select_in(cx, p, 0);
                }
            }
            return true;
        }
        if *a == INSERT_TAB || *a == INSERT_BACKTAB {
            self.tab(cx, *a == INSERT_TAB);
            return true;
        }
        if *a == INSERT_NEWLINE {
            if !self.edit(cx, None) && expandable {
                self.toggle(cx, v, false);
            }
            return true;
        }
        for (x, open, deep) in [
            (EXPAND_REGION, true, false),
            (COLLAPSE_REGION, false, false),
            (EXPAND_RECURSIVELY, true, true),
            (COLLAPSE_RECURSIVELY, false, true),
        ] {
            if *a == x {
                self.set_open(row, open, deep);
                self.scroll = self.clamped(self.scroll, cx.scale());
                return self.changed(cx, Ok(()));
            }
        }
        if *a == EXPAND_ALL_REGIONS || *a == COLLAPSE_ALL_REGIONS {
            self.set_all_open(*a == EXPAND_ALL_REGIONS);
            self.scroll = self.clamped(self.scroll, cx.scale());
            return self.changed(cx, Ok(()));
        }
        if *a == START_NEW_LINE {
            let done = self.add_row();
            return self.changed(cx, done);
        }
        if *a == DELETE_BACKWARD || *a == DELETE_FORWARD {
            let done = self.remove_row();
            return self.changed(cx, done);
        }
        if *a == MOVE_LINE_UP || *a == MOVE_LINE_DOWN {
            let done = self.move_row(*a == MOVE_LINE_DOWN);
            return self.changed(cx, done);
        }
        if *a == DUPLICATE_LINE {
            let done = self.duplicate_row();
            return self.changed(cx, done);
        }
        if *a == COPY || *a == CUT {
            let Some(text) = self.copy_text() else {
                return true;
            };
            crate::clipboard::set(&text);
            if *a == CUT {
                let done = self.remove_row();
                return self.changed(cx, done);
            }
            return true;
        }
        if *a == PASTE {
            let Some(text) = crate::clipboard::get() else {
                return true;
            };
            let done = self.paste_text(&text);
            return self.changed(cx, done);
        }
        false
    }

    fn validate(&self, action: &Action) -> bool {
        use actions::*;
        if self.editing.is_some() {
            return [INSERT_NEWLINE, INSERT_TAB, INSERT_BACKTAB, CANCEL].contains(action)
                || TextInput::validates(action);
        }
        [
            MOVE_UP,
            MOVE_DOWN,
            MOVE_LEFT,
            MOVE_RIGHT,
            PAGE_UP,
            PAGE_DOWN,
            MOVE_TO_BEGINNING_OF_LINE,
            MOVE_TO_END_OF_LINE,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_DOCUMENT,
            INSERT_NEWLINE,
            INSERT_TAB,
            INSERT_BACKTAB,
            EXPAND_REGION,
            COLLAPSE_REGION,
            EXPAND_RECURSIVELY,
            COLLAPSE_RECURSIVELY,
            EXPAND_ALL_REGIONS,
            COLLAPSE_ALL_REGIONS,
            START_NEW_LINE,
            DELETE_BACKWARD,
            DELETE_FORWARD,
            MOVE_LINE_UP,
            MOVE_LINE_DOWN,
            DUPLICATE_LINE,
            COPY,
            CUT,
            PASTE,
        ]
        .contains(action)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        match &self.editing {
            Some(e) => Some(e.input.caret_rect),
            None => Some(self.cell_rect(self.row, self.col)),
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TreeGrid);
        cx.node.set_label(self.label.as_str());
        let m = self.model.borrow();
        cx.node.set_row_count(self.order.len());
        cx.node.set_column_count(m.columns());
        let first = (self.scroll.1 / ROW_H) as usize;
        for v in first..(first + 60).min(self.order.len()) {
            let r = self.order[v];
            let mut n = accesskit::Node::new(accesskit::Role::Row);
            let text: Vec<String> = (0..m.columns()).map(|c| one_line(&m.cell(r, c))).collect();
            n.set_label(text.join(", "));
            n.set_row_index(v);
            n.set_level(m.depth(r) + 1);
            if m.expandable(r) {
                n.set_expanded(!self.filter.is_empty() || self.open.contains(&m.key(r)));
            }
            n.set_selected(v == self.row);
            cx.add_virtual_child(v as u32, n);
        }
    }

    crate::impl_as_any!();
}

impl OutlineTable {
    /// The next cell (or the one before), on through the rows.
    fn tab(&mut self, cx: &mut EventCx, forward: bool) {
        let last = self.widths.len().saturating_sub(1);
        let (v, c) = (self.row, self.col);
        match forward {
            true if c < last => self.select_in(cx, v, c + 1),
            true if v + 1 < self.order.len() => self.select_in(cx, v + 1, 0),
            false if c > 0 => self.select_in(cx, v, c - 1),
            false if v > 0 => self.select_in(cx, v - 1, last),
            _ => {}
        }
    }
}

/// An outline in memory, for the kitchen sink and tests: each row's name,
/// kind and value. A row of the kind `group` holds others.
pub struct MemoryOutline {
    pub headers: [String; 3],
    pub kinds: Vec<String>,
    pub group: String,
    /// Depth, name, kind, value.
    pub rows: Vec<(usize, [String; 3])>,
    /// Whether a kind takes a value, or why not.
    pub check: fn(kind: &str, value: &str) -> Result<(), String>,
    pub version: u64,
}

impl MemoryOutline {
    pub fn shared(self) -> SharedOutline {
        Rc::new(RefCell::new(self))
    }

    fn held(&self, row: usize) -> usize {
        let d = self.rows[row].0;
        1 + self.rows[row + 1..].iter().take_while(|r| r.0 > d).count()
    }
}

impl OutlineModel for MemoryOutline {
    fn columns(&self) -> usize {
        3
    }
    fn header(&self, column: usize) -> String {
        self.headers[column].clone()
    }
    fn rows(&self) -> usize {
        self.rows.len()
    }
    fn depth(&self, row: usize) -> usize {
        self.rows[row].0
    }
    fn expandable(&self, row: usize) -> bool {
        self.rows[row].1[1] == self.group
    }
    fn key(&self, row: usize) -> String {
        let mut path = vec![self.rows[row].1[0].as_str()];
        let mut d = self.rows[row].0;
        for r in self.rows[..row].iter().rev() {
            if r.0 < d {
                d = r.0;
                path.push(&r.1[0]);
            }
        }
        path.reverse();
        path.join("\u{1f}")
    }
    fn cell(&self, row: usize, column: usize) -> String {
        if column == 2 && self.expandable(row) {
            let inside = self.rows[row + 1..row + self.held(row)].iter();
            let own = inside.filter(|r| r.0 == self.rows[row].0 + 1).count();
            return format!("({own} items)");
        }
        self.rows[row].1[column].clone()
    }
    fn editor(&self, row: usize, column: usize) -> CellEditor {
        match column {
            1 => CellEditor::Choice(self.kinds.clone()),
            2 if self.expandable(row) => CellEditor::Fixed,
            _ => CellEditor::Text,
        }
    }
    fn act(&mut self, act: &OutlineAct) -> Result<Option<usize>, String> {
        let at = match act {
            OutlineAct::Set { row, column, text } => {
                let r = *row;
                match column {
                    1 => {
                        // Another kind: its value starts again, and what
                        // was in it goes.
                        let held = self.held(r);
                        self.rows.drain(r + 1..r + held);
                        self.rows[r].1[2].clear();
                    }
                    2 => (self.check)(&self.rows[r].1[1], text)?,
                    _ => {}
                }
                self.rows[r].1[*column] = text.clone();
                r
            }
            OutlineAct::Add { row, inside } | OutlineAct::Paste { row, inside, .. } => {
                let text = match act {
                    OutlineAct::Paste { text, .. } => text.clone(),
                    _ => String::new(),
                };
                let (at, depth) = match inside {
                    true => (row + 1, self.rows[*row].0 + 1),
                    false => (row + self.held(*row), self.rows[*row].0),
                };
                let kind = self.kinds.iter().find(|k| **k != self.group);
                let kind = kind.cloned().unwrap_or_default();
                self.rows
                    .insert(at, (depth, ["New item".into(), kind, text]));
                at
            }
            OutlineAct::Remove { row } => {
                let held = self.held(*row);
                self.rows.drain(*row..row + held);
                (*row).min(self.rows.len().saturating_sub(1))
            }
            OutlineAct::Move { row, down } => {
                let (depth, held) = (self.rows[*row].0, self.held(*row));
                let other = if *down {
                    Some(row + held).filter(|n| self.rows.get(*n).is_some_and(|r| r.0 == depth))
                } else {
                    (0..*row)
                        .rev()
                        .take_while(|r| self.rows[*r].0 >= depth)
                        .find(|r| self.rows[*r].0 == depth)
                }
                .ok_or("There's nowhere to move it")?;
                let n = self.held(other);
                if *down {
                    self.rows[*row..other + n].rotate_left(held);
                    row + n
                } else {
                    self.rows[other..row + held].rotate_right(held);
                    other
                }
            }
            OutlineAct::Duplicate { row } => {
                let held = self.held(*row);
                let mut copy = self.rows[*row..row + held].to_vec();
                copy[0].1[0].push_str(" copy");
                self.rows.splice(row + held..row + held, copy);
                row + held
            }
        };
        self.version += 1;
        Ok(Some(at))
    }
    fn copy(&self, row: usize) -> Option<String> {
        Some(self.rows[row].1.join("\t"))
    }
    fn version(&self) -> u64 {
        self.version
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;
    use winit::event::MouseButton::{Left, Right};

    fn row(depth: usize, name: &str, kind: &str, value: &str) -> (usize, [String; 3]) {
        (depth, [name.into(), kind.into(), value.into()])
    }

    /// 0 Root / 1 Name / 2 Sizes / 3 Small, 4 Large / 5 Colors / 6 Red
    fn model() -> Rc<RefCell<MemoryOutline>> {
        Rc::new(RefCell::new(MemoryOutline {
            headers: ["Key", "Type", "Value"].map(String::from),
            kinds: ["Group", "Text", "Number"].map(String::from).to_vec(),
            group: "Group".into(),
            rows: vec![
                row(0, "Root", "Group", ""),
                row(1, "Name", "Text", "Fixture"),
                row(1, "Sizes", "Group", ""),
                row(2, "Small", "Number", "1"),
                row(2, "Large", "Number", "20"),
                row(1, "Colors", "Group", ""),
                row(2, "Red", "Text", "#f00"),
            ],
            check: |kind, value| match kind {
                "Number" if value.parse::<f64>().is_err() => Err("Not a number".into()),
                _ => Ok(()),
            },
            version: 1,
        }))
    }

    struct Bench {
        tree: WidgetTree,
        id: WidgetId,
        model: Rc<RefCell<MemoryOutline>>,
        text: oxide_render::TextSystem,
    }

    impl Bench {
        fn new() -> Self {
            let model = model();
            let mut tree = WidgetTree::new();
            let id = tree.add(OutlineTable::new(model.clone()));
            tree.set_root(id);
            tree.set_focus(Some(id));
            let mut b = Self {
                tree,
                id,
                model,
                text: oxide_render::TextSystem::new(),
            };
            b.paint();
            b
        }
        fn paint(&mut self) {
            self.tree.layout((700.0, 300.0), 1.0, &mut self.text);
            let mut scene = oxide_render::Scene::new(1.0);
            self.tree.invalidate_all();
            self.tree.paint(&mut scene, &mut self.text);
        }
        fn view(&mut self) -> &mut OutlineTable {
            self.tree.get_mut_quiet::<OutlineTable>(self.id).unwrap()
        }
        /// The names shown, the selected one marked.
        fn shown(&mut self) -> String {
            let v = self.view();
            v.sync();
            let m = v.model.borrow();
            let names: Vec<String> = v
                .order
                .iter()
                .map(|r| {
                    let mark = if v.selected() == Some(*r) { "*" } else { "" };
                    format!("{}{mark}", m.cell(*r, 0))
                })
                .collect();
            names.join(" ")
        }
        fn act(&mut self, a: Action) {
            self.tree.perform_action(&a);
        }
        fn typed(&mut self, t: &str) {
            self.tree
                .key_event(&Event::Ime(winit::event::Ime::Commit(t.into())));
        }
        /// The middle of a shown row's cell.
        fn at(&mut self, v: usize, c: usize) -> (f32, f32) {
            let r = self.view().text_rect(v, c);
            (r.x + 12.0, r.y + r.h / 2.0)
        }
        fn click(&mut self, p: (f32, f32), n: u8) {
            for i in 1..=n {
                self.tree.mouse_down(p, Left, i);
                self.tree.mouse_up(p, Left);
            }
        }
    }

    #[test]
    fn rows_open_and_close() {
        let mut b = Bench::new();
        assert_eq!(b.shown(), "Root* Name Sizes Colors", "the outermost open");
        b.act(actions::MOVE_DOWN);
        b.act(actions::MOVE_DOWN);
        b.act(actions::MOVE_RIGHT);
        assert_eq!(b.shown(), "Root Name Sizes* Small Large Colors");
        b.act(actions::MOVE_DOWN);
        b.act(actions::MOVE_LEFT);
        assert_eq!(b.shown(), "Root Name Sizes* Small Large Colors", "its row");
        b.act(actions::MOVE_LEFT);
        assert_eq!(b.shown(), "Root Name Sizes* Colors");
        // By its chevron.
        let r = b.view().text_rect(3, 0);
        b.click((r.x - 6.0, r.y + 10.0), 1);
        assert_eq!(b.shown(), "Root Name Sizes Colors* Red");
        // Closed over the selection: it moves out.
        b.act(actions::MOVE_DOWN);
        b.view().set_open(5, false, false);
        assert_eq!(b.shown(), "Root Name Sizes Colors*");
        b.act(actions::EXPAND_ALL_REGIONS);
        assert_eq!(b.shown(), "Root Name Sizes Small Large Colors* Red");
        b.act(actions::COLLAPSE_ALL_REGIONS);
        assert_eq!(b.shown(), "Root Name Sizes Colors*");
    }

    #[test]
    fn a_refused_value_stays_in_its_editor() {
        let mut b = Bench::new();
        b.view().select_row(3);
        b.view().col = 2;
        b.act(actions::INSERT_NEWLINE);
        assert!(b.view().is_editing());
        b.typed("x");
        b.act(actions::INSERT_NEWLINE);
        b.paint();
        let e = b.view().editing.as_ref().unwrap();
        assert_eq!(e.error.as_deref(), Some("Not a number"));
        assert_eq!(b.model.borrow().cell(3, 2), "1");
        // Nor by a click elsewhere; typing again clears it.
        let p = b.at(1, 0);
        b.click(p, 1);
        assert!(b.view().is_editing());
        b.act(actions::SELECT_ALL);
        b.typed("7");
        assert!(b.view().editing.as_ref().unwrap().error.is_none());
        // Tab: kept, and on to the next cell (the next row's name).
        b.act(actions::INSERT_TAB);
        assert_eq!(b.model.borrow().cell(3, 2), "7");
        assert_eq!(b.shown(), "Root Name Sizes Small Large* Colors");
        assert!(b.view().is_editing(), "which is text too");
        b.act(actions::CANCEL);
        assert!(!b.view().is_editing());
        // Leaving with something refused: it's dropped.
        b.view().col = 2;
        b.typed("no");
        b.tree.set_focus(None);
        assert!(!b.view().is_editing());
        assert_eq!(b.model.borrow().cell(4, 2), "20");
    }

    #[test]
    fn open_rows_and_the_selection_follow_changes() {
        let mut b = Bench::new();
        b.view().set_open(5, true, false);
        // Renamed: still open.
        b.view().select_row(5);
        b.act(actions::INSERT_NEWLINE);
        b.typed("Paints");
        b.act(actions::INSERT_NEWLINE);
        assert_eq!(b.shown(), "Root Name Sizes Paints* Red");
        b.act(actions::MOVE_LINE_UP);
        assert_eq!(b.shown(), "Root Name Paints* Red Sizes");
        b.act(actions::MOVE_LINE_DOWN);
        assert_eq!(b.shown(), "Root Name Sizes Paints* Red");
        b.act(actions::MOVE_LINE_DOWN);
        assert_eq!(b.shown(), "Root Name Sizes Paints* Red", "nowhere to go");
        // A new row goes into an open one, ready to be named.
        b.act(actions::START_NEW_LINE);
        assert!(b.view().is_editing());
        b.typed("Blue");
        b.act(actions::INSERT_NEWLINE);
        assert_eq!(b.shown(), "Root Name Sizes Paints Blue* Red");
        // After one that isn't open.
        b.view().select_row(2);
        b.act(actions::START_NEW_LINE);
        b.act(actions::CANCEL);
        assert_eq!(b.shown(), "Root Name Sizes New item* Paints Blue Red");
        b.act(actions::DELETE_BACKWARD);
        assert_eq!(b.shown(), "Root Name Sizes Paints* Blue Red");
        b.act(actions::DUPLICATE_LINE);
        assert_eq!(
            b.shown(),
            "Root Name Sizes Paints Blue Red Paints copy*",
            "the copy closed"
        );
        b.view().select_row(2);
        b.act(actions::DELETE_BACKWARD);
        assert_eq!(b.shown(), "Root Name Paints* Blue Red Paints copy");
    }

    /// The rows matching and those they're in; what's added while
    /// filtering is shown too.
    #[test]
    fn it_filters() {
        let mut b = Bench::new();
        b.view().set_filter("LARGE");
        assert_eq!(b.shown(), "Root* Sizes Large");
        b.view().select_row(4);
        b.act(actions::START_NEW_LINE);
        assert_eq!(b.shown(), "Root Sizes Large New item*");
        b.act(actions::CANCEL);
        b.view().set_filter("");
        assert_eq!(b.shown(), "Root Name Sizes Small Large New item* Colors");
    }

    /// A choice opens its list under the cell; choosing changes the row.
    #[test]
    fn a_choice_opens_its_list() {
        let mut b = Bench::new();
        b.view().select_row(2);
        b.view().set_open(2, true, false);
        b.paint();
        let p = b.at(2, 1);
        b.click(p, 1);
        assert!(b.view().list.is_none(), "selected first");
        b.click(p, 1);
        assert!(b.view().list.is_some());
        b.paint();
        // Group, Text, Number.
        b.act(actions::MOVE_DOWN);
        b.act(actions::INSERT_NEWLINE);
        assert_eq!(b.model.borrow().cell(2, 1), "Text");
        assert_eq!(b.shown(), "Root Name Sizes* Colors", "what it held is gone");
    }

    /// Changed elsewhere, the selection stays on its row by its path.
    #[test]
    fn changes_from_elsewhere_keep_its_place() {
        let mut b = Bench::new();
        b.view().select_row(4);
        b.act(actions::INSERT_NEWLINE);
        let mut m = b.model.borrow_mut();
        m.rows.insert(1, row(1, "First", "Text", ""));
        m.version += 1;
        drop(m);
        assert_eq!(b.shown(), "Root First Name Sizes Small Large* Colors");
        assert!(!b.view().is_editing());
    }

    #[test]
    fn a_right_click_selects_and_reports() {
        let mut b = Bench::new();
        let got: Rc<RefCell<Vec<Option<usize>>>> = Rc::default();
        let g = got.clone();
        b.view()
            .set_on_menu(move |_, _, row| g.borrow_mut().push(row));
        let p = b.at(2, 0);
        b.tree.mouse_down(p, Right, 1);
        b.tree.mouse_down((p.0, 280.0), Right, 1);
        assert_eq!(*got.borrow(), [Some(2), None]);
        assert_eq!(b.shown(), "Root Name Sizes* Colors");
    }

    /// A long value doesn't widen its column past the view: selecting it
    /// leaves the names where they are.
    #[test]
    fn a_long_value_leaves_the_names_in_view() {
        let mut b = Bench::new();
        b.model.borrow_mut().rows[1].1[2] = "wide ".repeat(100);
        b.model.borrow_mut().version += 1;
        b.view().measure = true;
        b.paint();
        let p = b.at(1, 2);
        b.click(p, 1);
        assert_eq!(b.view().scroll, (0.0, 0.0));
        assert_eq!(b.view().col, 2);
    }

    /// Text longer than its cell scrolls to keep the caret in it.
    #[test]
    fn long_text_keeps_its_caret_in_the_cell() {
        let mut b = Bench::new();
        b.view().select_row(1);
        b.act(actions::INSERT_NEWLINE);
        b.typed(&"wide ".repeat(60));
        b.paint();
        let area = b.view().text_rect(1, 0);
        let caret = b.view().editing.as_ref().unwrap().input.caret_rect;
        assert!(caret.x > area.x && caret.x < area.x + area.w, "{caret:?}");
        b.act(actions::MOVE_TO_BEGINNING_OF_LINE);
        b.paint();
        let e = b.view().editing.as_ref().unwrap();
        assert_eq!(e.scroll, 0.0);
    }
}
