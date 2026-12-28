//! An editable, windowed table (D-386): rows and columns of text cells,
//! a header row and row numbers that stay put while the cells scroll.
//! Built for CSV and TSV files and, later, database results: what it
//! shows comes from a [`TableModel`], which it reads and writes.
//!
//! - **Windowed:** only the rows and columns in view are shaped and drawn;
//!   scrolling moves pixels (`scroll_rect`) and draws what came into view.
//! - **Cells:** a click selects one, ⇧-click or a drag a range; the row
//!   numbers select whole rows. Arrows move (⇧ extends), Tab and ⇧Tab go
//!   across, Enter starts editing (and, editing, commits and goes down),
//!   Escape cancels, typing replaces the cell, ⌫ clears the selection.
//! - **Copy and paste** as tab-separated text, as spreadsheets do.
//! - **Sort** by clicking a header (ascending, descending, off) and
//!   **filter** rows by text: both are a view over the model's order, not
//!   changes to it.
//! - **Resize** a column by dragging its header's right edge.
//! - **Rows and columns** are inserted and deleted through the owner (a
//!   right-click asks it, with the cell under the mouse, [`TableView::on_menu`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine, TextStyle};
use taffy::{Dimension, Style};
use winit::event::MouseButton;

use crate::kit::widgets::basic::ui_style;
use crate::kit::widgets::scrollbars::{BAR, Geometry, Scrollbars};
use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget, actions};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

/// What a table shows and edits. Rows and columns are the model's own
/// order; the view sorts and filters on top.
pub trait TableModel {
    fn rows(&self) -> usize;
    fn columns(&self) -> usize;
    fn header(&self, column: usize) -> String;
    fn cell(&self, row: usize, column: usize) -> String;
    /// Whether cells can be edited at all (a query's results may not).
    fn editable(&self) -> bool {
        true
    }
    fn set_cell(&mut self, row: usize, column: usize, text: &str);
    fn set_header(&mut self, _column: usize, _text: &str) {}
    /// Insert `count` empty rows before `at` (`at == rows()`: at the end).
    fn insert_rows(&mut self, at: usize, count: usize);
    /// Remove rows (ascending, no repeats).
    fn remove_rows(&mut self, rows: &[usize]);
    /// Insert an empty column titled `header` before `at`.
    fn insert_column(&mut self, at: usize, header: &str);
    fn remove_column(&mut self, column: usize);
    /// Changes whenever the contents change (from the table or elsewhere):
    /// the view shapes, sorts and filters again.
    fn version(&self) -> u64;
}

pub type SharedModel = Rc<RefCell<dyn TableModel>>;

/// A row chosen in a read-only table: its model row (D-897).
pub type ActivateCallback = Box<dyn FnMut(&mut EventCx, usize)>;

/// A cell, by the model's row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellRef {
    pub row: usize,
    pub column: usize,
}

/// A right-click on the table: where (window px) and on which cell (none:
/// past the last row), or on a column's header.
pub type MenuCallback = Box<dyn FnMut(&mut EventCx, (f32, f32), TableSpot)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSpot {
    Cell(CellRef),
    Header(usize),
    /// Below the last row.
    Empty,
}

const ROW_H: f32 = 24.0;
const HEADER_H: f32 = 26.0;
const PAD_X: f32 = 8.0;
const MIN_COL: f32 = 40.0;
const MAX_AUTO_COL: f32 = 320.0;
/// How near a header's right edge the mouse resizes it.
const RESIZE_GRIP: f32 = 4.0;
/// How many rows are measured for a column's starting width.
const MEASURE_ROWS: usize = 200;

/// A cell in view terms: the row's place after sorting and filtering, and
/// the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct At {
    row: usize,
    col: usize,
}

/// What a mouse drag is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Cells,
    Rows,
    /// Resizing a column: which, its width and the mouse's x at the start.
    Resize(usize, f32, f32),
    Bars,
    /// Selecting text in the cell being edited (D-413).
    Text,
}

pub struct TableView {
    model: SharedModel,
    seen: Option<u64>,
    /// View row → model row (sorted and filtered).
    order: Vec<usize>,
    sort: Option<(usize, bool)>,
    filter: String,
    widths: Vec<f32>,
    /// The selection: where it started and the active cell.
    anchor: At,
    cursor: At,
    editing: Option<(At, TextInput)>,
    scroll: (f32, f32),
    bars: Scrollbars,
    drag: Option<Drag>,
    /// The cell editor's text as last drawn (its x and the shaped line),
    /// for placing the caret under a click, and a press's selecting.
    edit_line: Option<(f32, f32, ShapedLine)>,
    text_mouse: Option<crate::text_input::MouseSelect>,
    /// Shaped cells by (model row, column), and headers; dropped when the
    /// contents, scale or theme change.
    shaped: HashMap<(usize, usize), ShapedLine>,
    shaped_headers: HashMap<usize, ShapedLine>,
    shaped_scale: f32,
    on_menu: Option<MenuCallback>,
    /// A row chosen (a double-click or Enter) in a table nobody edits
    /// (D-897): its model row.
    on_activate: Option<ActivateCallback>,
    /// Hovered header edge (a resize cursor would go here).
    label: String,
    /// The widths still have to be measured (first draw, new model).
    measure: bool,
    bounds: Rect,
}

fn style() -> TextStyle {
    ui_style(theme::UI_FONT_SIZE)
}

impl TableView {
    pub fn new(model: SharedModel) -> Self {
        let mut t = Self {
            model,
            seen: None,
            order: Vec::new(),
            sort: None,
            filter: String::new(),
            widths: Vec::new(),
            anchor: At { row: 0, col: 0 },
            cursor: At { row: 0, col: 0 },
            editing: None,
            scroll: (0.0, 0.0),
            bars: Scrollbars::new(true, true),
            drag: None,
            edit_line: None,
            text_mouse: None,
            shaped: HashMap::new(),
            shaped_headers: HashMap::new(),
            shaped_scale: 0.0,
            on_menu: None,
            on_activate: None,
            label: "Table".into(),
            measure: true,
            bounds: Rect::default(),
        };
        t.sync();
        t
    }

    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Called on a right-click (the owner shows the menu: insert or delete
    /// rows and columns).
    pub fn on_menu(mut self, f: impl FnMut(&mut EventCx, (f32, f32), TableSpot) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }

    /// A row chosen in a read-only table (a double-click or Enter, D-897):
    /// `f` gets the model's row (a file in a list to open).
    pub fn on_activate(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_activate = Some(Box::new(f));
        self
    }

    /// The model row at a view row, for [`on_activate`](Self::on_activate).
    fn activate(&mut self, cx: &mut EventCx, view_row: usize) -> bool {
        if self.model.borrow().editable() {
            return false;
        }
        let Some(&row) = self.order.get(view_row) else {
            return false;
        };
        match self.on_activate.as_mut() {
            Some(f) => {
                f(cx, row);
                true
            }
            None => false,
        }
    }

    /// [`on_menu`](Self::on_menu) after it's built (the callback needs
    /// the table's id).
    pub fn set_on_menu(&mut self, f: impl FnMut(&mut EventCx, (f32, f32), TableSpot) + 'static) {
        self.on_menu = Some(Box::new(f));
    }

    pub fn model(&self) -> &SharedModel {
        &self.model
    }

    /// Show another model (a file read again); keeps the view's place
    /// where it can.
    pub fn set_model(&mut self, model: SharedModel) {
        self.model = model;
        self.seen = None;
        self.editing = None;
        self.sync();
    }

    /// Show rows containing `text` (any cell, ignoring case); empty: all.
    pub fn set_filter(&mut self, text: &str) {
        if self.filter != text {
            self.filter = text.to_string();
            self.seen = None;
            self.sync();
        }
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Sort by `column` (`ascending`), or the model's order (`None`).
    pub fn set_sort(&mut self, sort: Option<(usize, bool)>) {
        if self.sort != sort {
            self.sort = sort;
            self.seen = None;
            self.sync();
        }
    }

    pub fn sort(&self) -> Option<(usize, bool)> {
        self.sort
    }

    /// The active cell, in the model's terms (none in an empty view).
    pub fn active(&self) -> Option<CellRef> {
        self.cell_ref(self.cursor)
    }

    /// The selected model rows (ascending), and columns (a range).
    pub fn selection(&self) -> (Vec<usize>, Range<usize>) {
        let (r, c) = self.range();
        let mut rows: Vec<usize> = r.filter_map(|v| self.order.get(v).copied()).collect();
        rows.sort_unstable();
        (rows, c)
    }

    pub fn column_width(&self, column: usize) -> f32 {
        self.widths.get(column).copied().unwrap_or(100.0)
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Insert an empty row before the active one (`after`: after it), and
    /// select it. Rows go in in the model's order.
    pub fn insert_row(&mut self, after: bool) {
        let m_rows = self.model.borrow().rows();
        let at = match self.active() {
            Some(c) => c.row + usize::from(after),
            None => m_rows,
        };
        self.model.borrow_mut().insert_rows(at, 1);
        self.seen = None;
        self.sync();
        if let Some(v) = self.order.iter().position(|r| *r == at) {
            self.select(
                At {
                    row: v,
                    col: self.cursor.col,
                },
                false,
            );
        }
    }

    /// Delete the selected rows.
    pub fn delete_rows(&mut self) {
        let (rows, _) = self.selection();
        if rows.is_empty() {
            return;
        }
        self.model.borrow_mut().remove_rows(&rows);
        self.seen = None;
        self.sync();
        let row = self.cursor.row.min(self.order.len().saturating_sub(1));
        self.select(
            At {
                row,
                col: self.cursor.col,
            },
            false,
        );
    }

    /// Insert a column titled `header` before the active one (`after`:
    /// after it).
    pub fn insert_column(&mut self, after: bool, header: &str) {
        let at = (self.cursor.col + usize::from(after)).min(self.model.borrow().columns());
        self.model.borrow_mut().insert_column(at, header);
        self.widths.insert(at.min(self.widths.len()), 100.0);
        if let Some((c, a)) = self.sort
            && c >= at
        {
            self.sort = Some((c + 1, a));
        }
        self.seen = None;
        self.sync();
        self.select(
            At {
                row: self.cursor.row,
                col: at,
            },
            false,
        );
    }

    /// Delete the active column.
    pub fn delete_column(&mut self) {
        let cols = self.model.borrow().columns();
        if cols == 0 {
            return;
        }
        let col = self.cursor.col.min(cols - 1);
        self.model.borrow_mut().remove_column(col);
        if col < self.widths.len() {
            self.widths.remove(col);
        }
        self.sort = match self.sort {
            Some((c, _)) if c == col => None,
            Some((c, a)) if c > col => Some((c - 1, a)),
            s => s,
        };
        self.seen = None;
        self.sync();
        let col = col.min(self.model.borrow().columns().saturating_sub(1));
        self.select(
            At {
                row: self.cursor.row,
                col,
            },
            false,
        );
    }

    /// Make column `column` the active one (its header right-clicked),
    /// keeping the row.
    pub fn select_column(&mut self, column: usize) {
        self.select(
            At {
                row: self.cursor.row,
                col: column,
            },
            false,
        );
    }

    /// Rename column `column`'s header.
    pub fn rename_column(&mut self, column: usize, header: &str) {
        self.model.borrow_mut().set_header(column, header);
        self.seen = None;
        self.sync();
    }

    // ── The view's order ───────────────────────────────────────────────

    /// Sort and filter again if the model changed (or the view's terms).
    fn sync(&mut self) -> bool {
        let m = self.model.borrow();
        let version = m.version();
        if self.seen == Some(version) {
            return false;
        }
        let keep = self.cell_ref_in(&self.order, self.cursor);
        let rows = m.rows();
        let cols = m.columns();
        let needle = self.filter.to_lowercase();
        let mut order: Vec<usize> = (0..rows)
            .filter(|&r| {
                needle.is_empty()
                    || (0..cols).any(|c| m.cell(r, c).to_lowercase().contains(&needle))
            })
            .collect();
        if let Some((col, asc)) = self.sort
            && col < cols
        {
            let keys: HashMap<usize, String> = order.iter().map(|&r| (r, m.cell(r, col))).collect();
            order.sort_by(|a, b| {
                let o = compare(&keys[a], &keys[b]);
                if asc { o } else { o.reverse() }
            });
        }
        drop(m);
        self.order = order;
        self.seen = Some(version);
        self.shaped.clear();
        self.shaped_headers.clear();
        if self.widths.len() != cols {
            self.widths.resize(cols, 100.0);
            self.measure = true;
        }
        // The active cell stays on its model cell where it can.
        if let Some(k) = keep
            && let Some(v) = self.order.iter().position(|r| *r == k.row)
        {
            self.cursor = At {
                row: v,
                col: k.column.min(cols.saturating_sub(1)),
            };
            self.anchor = self.cursor;
        } else {
            self.cursor.row = self.cursor.row.min(self.order.len().saturating_sub(1));
            self.cursor.col = self.cursor.col.min(cols.saturating_sub(1));
            self.anchor = self.cursor;
        }
        true
    }

    fn cell_ref_in(&self, order: &[usize], at: At) -> Option<CellRef> {
        Some(CellRef {
            row: *order.get(at.row)?,
            column: at.col,
        })
    }

    fn cell_ref(&self, at: At) -> Option<CellRef> {
        let cols = self.model.borrow().columns();
        (at.col < cols)
            .then(|| self.cell_ref_in(&self.order, at))
            .flatten()
    }

    fn range(&self) -> (Range<usize>, Range<usize>) {
        let (a, c) = (self.anchor, self.cursor);
        (
            a.row.min(c.row)..a.row.max(c.row) + 1,
            a.col.min(c.col)..a.col.max(c.col) + 1,
        )
    }

    // ── Geometry ───────────────────────────────────────────────────────

    /// The row numbers' column width: room for the largest.
    fn gutter(&self) -> f32 {
        let digits = self.model.borrow().rows().max(1).to_string().len() as f32;
        (digits * 8.0 + 2.0 * PAD_X).max(36.0)
    }

    fn col_x(&self, col: usize) -> f32 {
        self.widths[..col.min(self.widths.len())].iter().sum()
    }

    fn content(&self) -> (f32, f32) {
        (
            self.widths.iter().sum::<f32>(),
            self.order.len() as f32 * ROW_H,
        )
    }

    /// The cells' area (below the header, right of the row numbers).
    fn body(&self, b: Rect) -> Rect {
        let g = self.gutter();
        Rect::new(
            b.x + g,
            b.y + HEADER_H,
            (b.w - g).max(0.0),
            (b.h - HEADER_H).max(0.0),
        )
    }

    fn geometry(&self, b: Rect) -> Geometry {
        Geometry {
            view: self.body(b),
            content: self.content(),
            offset: self.scroll,
        }
    }

    fn cell_rect(&self, b: Rect, at: At) -> Rect {
        let body = self.body(b);
        Rect::new(
            body.x + self.col_x(at.col) - self.scroll.0,
            body.y + at.row as f32 * ROW_H - self.scroll.1,
            self.column_width(at.col),
            ROW_H,
        )
    }

    fn col_at(&self, body: Rect, x: f32) -> Option<usize> {
        let mut left = body.x - self.scroll.0;
        for (i, w) in self.widths.iter().enumerate() {
            if x >= left && x < left + w {
                return Some(i);
            }
            left += w;
        }
        None
    }

    fn row_at(&self, body: Rect, y: f32) -> Option<usize> {
        let r = ((y - body.y + self.scroll.1) / ROW_H).floor();
        (r >= 0.0 && (r as usize) < self.order.len()).then_some(r as usize)
    }

    /// A header's right edge near `x`: which column it resizes.
    fn grip_at(&self, body: Rect, x: f32) -> Option<usize> {
        let mut right = body.x - self.scroll.0;
        for (i, w) in self.widths.iter().enumerate() {
            right += w;
            if (x - right).abs() <= RESIZE_GRIP {
                return Some(i);
            }
        }
        None
    }

    fn max_scroll(&self, b: Rect) -> (f32, f32) {
        let body = self.body(b);
        let (cw, ch) = self.content();
        ((cw - body.w).max(0.0), (ch - body.h).max(0.0))
    }

    /// Scroll to `to` (clamped, whole device pixels), moving what's drawn.
    fn scroll_to(&mut self, cx: &mut EventCx, to: (f32, f32)) {
        let b = cx.bounds();
        let s = cx.scale();
        let max = self.max_scroll(b);
        let snap = |v: f32, m: f32| (v.clamp(0.0, m) * s).round() / s;
        let to = (snap(to.0, max.0), snap(to.1, max.1));
        let (dx, dy) = (self.scroll.0 - to.0, self.scroll.1 - to.1);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let body = self.body(b);
        // Rows move with the row numbers; columns with the header. The
        // corner stays.
        if dy != 0.0 {
            cx.scroll_rect(Rect::new(b.x, body.y, b.w, body.h), 0.0, dy);
        }
        if dx != 0.0 {
            cx.scroll_rect(Rect::new(body.x, b.y, body.w, b.h), dx, 0.0);
        }
        self.scroll = to;
        if dy != 0.0 {
            self.bars.wake_v();
        }
        if dx != 0.0 {
            self.bars.wake_h();
        }
        // The bars sit over what moved: drawn again.
        let geo = self.geometry(b);
        for r in [self.bars.v_track(&geo), self.bars.h_track(&geo)]
            .into_iter()
            .flatten()
        {
            cx.set_needs_display_in(r);
            // Their pixels moved with the cells, out of the tracks too:
            // where they went is drawn again.
            cx.set_needs_display_in(Rect::new(r.x + dx, r.y + dy, r.w, r.h));
        }
        cx.accessibility_changed();
    }

    /// Scroll so `at` is in view.
    fn reveal(&mut self, cx: &mut EventCx, at: At) {
        let b = cx.bounds();
        let body = self.body(b);
        let (x0, x1) = (
            self.col_x(at.col),
            self.col_x(at.col) + self.column_width(at.col),
        );
        let (y0, y1) = (at.row as f32 * ROW_H, (at.row + 1) as f32 * ROW_H);
        let mut to = self.scroll;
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
        self.scroll_to(cx, to);
    }

    // ── Selection and editing ──────────────────────────────────────────

    fn select(&mut self, at: At, extend: bool) {
        let rows = self.order.len();
        let cols = self.widths.len();
        if rows == 0 || cols == 0 {
            return;
        }
        let at = At {
            row: at.row.min(rows - 1),
            col: at.col.min(cols - 1),
        };
        self.cursor = at;
        if !extend {
            self.anchor = at;
        }
    }

    fn select_in(&mut self, cx: &mut EventCx, at: At, extend: bool) {
        self.commit(cx);
        self.select(at, extend);
        let c = self.cursor;
        self.reveal(cx, c);
        cx.set_needs_display();
        cx.accessibility_changed();
    }

    /// The byte of the cell editor's text under `x` (window px), from the
    /// line it last drew.
    fn edit_byte_at(&self, x: f32) -> Option<usize> {
        let (ox, scale, line) = self.edit_line.as_ref()?;
        let len = self.editing.as_ref()?.1.text.len();
        Some(line.byte_for_x((x - ox) * scale).min(len))
    }

    /// Start editing the active cell, with `text` (none: its own text,
    /// all selected).
    fn begin_edit(&mut self, cx: &mut EventCx, text: Option<&str>) -> bool {
        if !self.model.borrow().editable() {
            return false;
        }
        let Some(cell) = self.cell_ref(self.cursor) else {
            return false;
        };
        let current = self.model.borrow().cell(cell.row, cell.column);
        let input = match text {
            Some(t) => TextInput {
                text: t.to_string(),
                caret: t.len(),
                ..Default::default()
            },
            None => TextInput {
                caret: current.len(),
                anchor: Some(0),
                text: current,
                ..Default::default()
            },
        };
        self.anchor = self.cursor;
        self.editing = Some((self.cursor, input));
        let c = self.cursor;
        self.reveal(cx, c);
        cx.set_needs_display();
        true
    }

    /// Put the cell being edited into the model.
    fn commit(&mut self, cx: &mut EventCx) {
        let Some((at, input)) = self.editing.take() else {
            return;
        };
        if let Some(cell) = self.cell_ref(at) {
            let old = self.model.borrow().cell(cell.row, cell.column);
            if old != input.text {
                self.model
                    .borrow_mut()
                    .set_cell(cell.row, cell.column, &input.text);
                // Sorted or filtered by it: the row may move; the active
                // cell follows it.
                self.cursor = at;
                self.sync();
            }
        }
        cx.set_needs_display();
    }

    fn cancel(&mut self, cx: &mut EventCx) -> bool {
        if self.editing.take().is_some() {
            cx.set_needs_display();
            return true;
        }
        false
    }

    /// The selected cells as tab-separated rows (in view order).
    pub fn copy_text(&self) -> String {
        let (rows, cols) = self.range();
        let m = self.model.borrow();
        rows.filter_map(|v| self.order.get(v))
            .map(|&r| {
                cols.clone()
                    .map(|c| m.cell(r, c).replace(['\t', '\n'], " "))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Paste tab-separated `text` at the active cell, as many rows and
    /// columns as it has (rows added past the end; columns stop at the
    /// last). One cell's text fills a selected range.
    pub fn paste_text(&mut self, text: &str) {
        if !self.model.borrow().editable() {
            return;
        }
        let rows: Vec<Vec<&str>> = text
            .trim_end_matches(['\n', '\r'])
            .split('\n')
            .map(|l| l.trim_end_matches('\r').split('\t').collect())
            .collect();
        let cols = self.model.borrow().columns();
        let (sel_rows, sel_cols) = self.range();
        if rows.len() == 1 && rows[0].len() == 1 {
            for v in sel_rows {
                for c in sel_cols.clone() {
                    if let Some(&r) = self.order.get(v) {
                        self.model.borrow_mut().set_cell(r, c, rows[0][0]);
                    }
                }
            }
            self.sync();
            return;
        }
        let start = self.range();
        let (v0, c0) = (start.0.start, start.1.start);
        for (i, row) in rows.iter().enumerate() {
            let v = v0 + i;
            let model_row = match self.order.get(v) {
                Some(&r) => r,
                None => {
                    let n = self.model.borrow().rows();
                    self.model.borrow_mut().insert_rows(n, 1);
                    n
                }
            };
            for (j, cell) in row.iter().enumerate() {
                if c0 + j < cols {
                    self.model.borrow_mut().set_cell(model_row, c0 + j, cell);
                }
            }
            if self.order.get(v).is_none() {
                // Shown at the end from now on (before sorting again).
                self.order.push(model_row);
            }
        }
        self.sync();
    }

    /// Clear the selected cells.
    fn clear_selection(&mut self) {
        if !self.model.borrow().editable() {
            return;
        }
        let (rows, cols) = self.range();
        for v in rows {
            if let Some(&r) = self.order.get(v) {
                for c in cols.clone() {
                    self.model.borrow_mut().set_cell(r, c, "");
                }
            }
        }
        self.sync();
    }

    /// Measure columns' starting widths: their header and first rows.
    fn measure_widths(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        let m = self.model.borrow();
        let st = style();
        let mut bold = st.clone();
        bold.weight = 600.0;
        for (c, width) in self.widths.iter_mut().enumerate().take(m.columns()) {
            let mut w = text
                .shape_line(&m.header(c), &[], theme::TEXT.get(), &bold, scale)
                .width
                / scale
                + 18.0;
            for r in 0..m.rows().min(MEASURE_ROWS) {
                let t = m.cell(r, c);
                if t.is_empty() {
                    continue;
                }
                let lw = text
                    .shape_line(&t, &[], theme::TEXT.get(), &st, scale)
                    .width
                    / scale;
                w = w.max(lw);
            }
            *width = (w + 2.0 * PAD_X).clamp(MIN_COL, MAX_AUTO_COL);
        }
        self.measure = false;
    }
}

/// Numbers by value, else text without case.
fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

impl Widget for TableView {
    /// The I-beam over the cell being edited.
    fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let (at, _) = self.editing.as_ref()?;
        let body = self.body(frame);
        let over = |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        (over(body)
            && over(self.cell_rect(frame, *at))
            && !self.bars.hit(&self.geometry(frame), pos))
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
        let body = self.body(b);
        let g = self.gutter();
        cx.scene.quad(Quad::fill(b, theme::BG.get()));
        let m = self.model.clone();
        let m = m.borrow();
        let st = style();
        let first_row = (self.scroll.1 / ROW_H) as usize;
        let last_row = ((self.scroll.1 + body.h) / ROW_H).ceil() as usize + 1;
        let rows = first_row..last_row.min(self.order.len());
        let cols: Vec<usize> = (0..self.widths.len())
            .filter(|&c| {
                let x = body.x + self.col_x(c) - self.scroll.0;
                x + self.widths[c] > body.x && x < body.x + body.w
            })
            .collect();
        let grid = theme::TABLE_GRID.get();
        let focused = cx.is_focused() && cx.is_window_focused();
        let sel_fill = if focused {
            theme::SELECTION.get().with_alpha(0.35)
        } else {
            theme::SELECTION_INACTIVE.get().with_alpha(0.5)
        };
        let (sel_rows, sel_cols) = self.range();
        // ── The cells ──
        cx.scene.push_clip(body);
        for v in rows.clone() {
            let model_row = self.order[v];
            let y = body.y + v as f32 * ROW_H - self.scroll.1;
            let row_rect = Rect::new(body.x, y, body.w, ROW_H);
            if !cx.scene.shows(row_rect) {
                continue;
            }
            for &c in &cols {
                let r = self.cell_rect(b, At { row: v, col: c });
                if sel_rows.contains(&v) && sel_cols.contains(&c) {
                    cx.scene.quad(Quad::fill(r, sel_fill));
                }
                if self
                    .editing
                    .as_ref()
                    .is_some_and(|(at, _)| at.row == v && at.col == c)
                {
                    continue;
                }
                let line = self.shaped.entry((model_row, c)).or_insert_with(|| {
                    cx.text
                        .shape_line(&m.cell(model_row, c), &[], theme::TEXT.get(), &st, s)
                });
                let ty = ((r.y + (ROW_H - line.height / s) / 2.0) * s).round() / s;
                cx.scene
                    .push_clip(Rect::new(r.x + 1.0, r.y, (r.w - 2.0).max(0.0), r.h));
                cx.text.paint_line(cx.scene, line, (r.x + PAD_X, ty));
                cx.scene.pop_clip();
            }
            // The row's line under it.
            cx.scene.quad(Quad::fill(
                Rect::new(body.x, y + ROW_H - 1.0, body.w, 1.0),
                grid,
            ));
        }
        // Columns' lines.
        for &c in &cols {
            let x = body.x + self.col_x(c) + self.widths[c] - self.scroll.0 - 1.0;
            cx.scene
                .quad(Quad::fill(Rect::new(x, body.y, 1.0, body.h), grid));
        }
        // The active cell's frame, and the editor in it.
        if !self.order.is_empty() && !self.widths.is_empty() {
            let r = self.cell_rect(b, self.cursor);
            let editing_rect = self.editing.as_ref().map(|(at, _)| self.cell_rect(b, *at));
            if let (Some(r), Some((_, input))) = (editing_rect, self.editing.as_mut()) {
                cx.scene.quad(Quad::fill(r, theme::DIALOG.get()));
                let h = st.size * st.line_height;
                let origin = (r.x + PAD_X, ((r.y + (ROW_H - h) / 2.0) * s).round() / s);
                cx.scene.push_clip(r);
                let line = input.paint(cx.scene, cx.text, s, origin, &st, theme::TEXT.get());
                cx.scene.pop_clip();
                self.edit_line = Some((origin.0, s, line));
            }
            let accent = if focused {
                theme::ACCENT.get()
            } else {
                theme::TEXT_MUTED.get()
            };
            cx.scene
                .quad(Quad::fill(r, oxide_render::Color::TRANSPARENT).border(2.0, accent));
        }
        cx.scene.pop_clip();
        // ── The header ──
        let header = Rect::new(body.x, b.y, body.w, HEADER_H);
        cx.scene.quad(Quad::fill(
            Rect::new(b.x, b.y, b.w, HEADER_H),
            theme::TABLE_GRID_HEADER.get(),
        ));
        cx.scene.push_clip(header);
        let mut bold = st.clone();
        bold.weight = 600.0;
        for &c in &cols {
            let x = body.x + self.col_x(c) - self.scroll.0;
            let r = Rect::new(x, b.y, self.widths[c], HEADER_H);
            if sel_cols.contains(&c) && !self.order.is_empty() {
                cx.scene
                    .quad(Quad::fill(r, sel_fill.with_alpha(sel_fill.a * 0.6)));
            }
            let line = self.shaped_headers.entry(c).or_insert_with(|| {
                cx.text
                    .shape_line(&m.header(c), &[], theme::TEXT.get(), &bold, s)
            });
            let ty = ((r.y + (HEADER_H - line.height / s) / 2.0) * s).round() / s;
            cx.scene
                .push_clip(Rect::new(r.x, r.y, (r.w - 16.0).max(0.0), r.h));
            cx.text.paint_line(cx.scene, line, (r.x + PAD_X, ty));
            cx.scene.pop_clip();
            // The sort's arrow.
            if let Some((sc, asc)) = self.sort
                && sc == c
            {
                let icon = if asc {
                    crate::icons::chevron_up()
                } else {
                    crate::icons::chevron_down()
                };
                cx.text.paint_icon(
                    cx.scene,
                    icon,
                    (r.x + r.w - 16.0, r.y + (HEADER_H - 12.0) / 2.0),
                    12.0,
                    0.8,
                );
            }
            cx.scene.quad(Quad::fill(
                Rect::new(r.x + r.w - 1.0, r.y, 1.0, HEADER_H),
                grid,
            ));
        }
        cx.scene.pop_clip();
        cx.scene.quad(Quad::fill(
            Rect::new(b.x, b.y + HEADER_H - 1.0, b.w, 1.0),
            grid,
        ));
        // ── The row numbers ──
        let gutter = Rect::new(b.x, body.y, g, body.h);
        cx.scene
            .quad(Quad::fill(gutter, theme::TABLE_GRID_HEADER.get()));
        cx.scene.push_clip(gutter);
        let mut small = ui_style(theme::UI_FONT_SIZE - 1.0);
        small.weight = 400.0;
        for v in rows {
            let y = body.y + v as f32 * ROW_H - self.scroll.1;
            let r = Rect::new(b.x, y, g, ROW_H);
            if sel_rows.contains(&v) {
                cx.scene
                    .quad(Quad::fill(r, sel_fill.with_alpha(sel_fill.a * 0.6)));
            }
            let n = (self.order[v] + 1).to_string();
            let line = cx
                .text
                .shape_line(&n, &[], theme::UI_TEXT_SECONDARY.get(), &small, s);
            let tx = ((r.x + r.w - PAD_X - line.width / s) * s).round() / s;
            let ty = ((r.y + (ROW_H - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &line, (tx, ty));
        }
        cx.scene.pop_clip();
        cx.scene
            .quad(Quad::fill(Rect::new(b.x + g - 1.0, b.y, 1.0, b.h), grid));
        // An empty view says so.
        if self.order.is_empty() {
            let msg = if self.filter.is_empty() {
                "No rows"
            } else {
                "No rows match the filter"
            };
            let line = cx
                .text
                .shape_line(msg, &[], theme::UI_TEXT_SECONDARY.get(), &st, s);
            cx.text
                .paint_line(cx.scene, &line, (body.x + PAD_X, body.y + 8.0));
        }
        // The scrollbars, over the cells; repainted when they hide, so a
        // bar that no longer takes presses isn't left drawn (D-411).
        let geo = self.geometry(b);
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
        // Too many shaped cells: keep what's near the view.
        if self.shaped.len() > 4000 {
            let near = first_row.saturating_sub(200)..last_row + 200;
            let order = &self.order;
            self.shaped.retain(|(r, _), _| {
                order
                    .iter()
                    .skip(near.start)
                    .take(near.end - near.start)
                    .any(|x| x == r)
            });
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.sync();
        let b = cx.bounds();
        let body = self.body(b);
        match event {
            Event::MouseDown {
                pos,
                button,
                click_count,
            } => {
                cx.request_focus();
                let geo = self.geometry(b);
                // On a bar: the thumb is grabbed (`press` gives nothing to
                // scroll to yet), the track pages. Either way the bar has
                // the press, not the cells (D-411).
                if *button == MouseButton::Left && self.bars.hit(&geo, *pos) {
                    self.drag = Some(Drag::Bars);
                    if let Some(to) = self.bars.press(&geo, *pos) {
                        self.scroll_to(cx, to);
                    }
                    for r in [self.bars.v_track(&geo), self.bars.h_track(&geo)]
                        .into_iter()
                        .flatten()
                    {
                        cx.set_needs_display_in(r);
                    }
                    return true;
                }
                let in_header = pos.1 < b.y + HEADER_H;
                let in_gutter = pos.0 < body.x;
                if *button == MouseButton::Right {
                    let spot = if in_header {
                        self.col_at(body, pos.0)
                            .map_or(TableSpot::Empty, TableSpot::Header)
                    } else {
                        match (self.row_at(body, pos.1), self.col_at(body, pos.0)) {
                            (Some(r), Some(c)) => {
                                if !(self.range().0.contains(&r) && self.range().1.contains(&c)) {
                                    self.select_in(cx, At { row: r, col: c }, false);
                                }
                                self.cell_ref(At { row: r, col: c })
                                    .map_or(TableSpot::Empty, TableSpot::Cell)
                            }
                            _ => TableSpot::Empty,
                        }
                    };
                    if let Some(f) = &mut self.on_menu {
                        f(cx, *pos, spot);
                    }
                    return true;
                }
                if in_header {
                    if let Some(c) = self.grip_at(body, pos.0) {
                        self.drag = Some(Drag::Resize(c, self.widths[c], pos.0));
                        return true;
                    }
                    // A header cycles its sort: ascending, descending, off.
                    if let Some(c) = self.col_at(body, pos.0) {
                        self.commit(cx);
                        let next = match self.sort {
                            Some((sc, true)) if sc == c => Some((c, false)),
                            Some((sc, false)) if sc == c => None,
                            _ => Some((c, true)),
                        };
                        self.set_sort(next);
                        cx.set_needs_display();
                    }
                    return true;
                }
                let shift = cx.modifiers().shift_key();
                let Some(row) = self.row_at(body, pos.1) else {
                    self.commit(cx);
                    return true;
                };
                if in_gutter {
                    // Whole rows.
                    let last = self.widths.len().saturating_sub(1);
                    if !shift {
                        self.select_in(cx, At { row, col: 0 }, false);
                    }
                    self.select_in(cx, At { row, col: last }, true);
                    self.drag = Some(Drag::Rows);
                    return true;
                }
                if let Some(col) = self.col_at(body, pos.0) {
                    let at = At { row, col };
                    // In the cell being edited: the caret, a word or all
                    // of it, as a text field's (D-413).
                    if self.editing.as_ref().is_some_and(|(e, _)| *e == at) {
                        let shift = cx.modifiers().shift_key();
                        let byte = self.edit_byte_at(pos.0);
                        if let (Some(byte), Some((_, input))) = (byte, self.editing.as_mut())
                            && input.preedit.is_none()
                        {
                            self.text_mouse =
                                Some(input.mouse_down(byte, *pos, *click_count, shift));
                            self.drag = Some(Drag::Text);
                            let r = self.cell_rect(b, at);
                            cx.set_needs_display_in(r);
                        }
                        return true;
                    }
                    self.select_in(cx, at, shift);
                    if *click_count == 2 && !self.activate(cx, at.row) {
                        self.begin_edit(cx, None);
                    }
                    self.drag = Some(Drag::Cells);
                }
                true
            }
            Event::MouseDragged { pos } => {
                match self.drag {
                    Some(Drag::Text) => {
                        let byte = self.edit_byte_at(pos.0);
                        let changed = match (byte, self.text_mouse.as_mut(), self.editing.as_mut())
                        {
                            (Some(byte), Some(m), Some((at, input))) => {
                                input.mouse_drag(m, byte, *pos).then_some(*at)
                            }
                            _ => None,
                        };
                        if let Some(at) = changed {
                            let r = self.cell_rect(b, at);
                            cx.set_needs_display_in(r);
                        }
                    }
                    Some(Drag::Bars) => {
                        let geo = self.geometry(b);
                        if let Some(to) = self.bars.drag(&geo, *pos) {
                            self.scroll_to(cx, to);
                        }
                    }
                    Some(Drag::Resize(c, w0, x0)) => {
                        let w = (w0 + pos.0 - x0).max(MIN_COL);
                        if (w - self.widths[c]).abs() >= 0.5 {
                            self.widths[c] = w.round();
                            cx.set_needs_display();
                        }
                    }
                    Some(Drag::Cells) | Some(Drag::Rows) => {
                        let y = pos.1.clamp(body.y, body.y + body.h - 1.0);
                        if let Some(row) = self.row_at(body, y) {
                            let col = if self.drag == Some(Drag::Rows) {
                                self.widths.len().saturating_sub(1)
                            } else {
                                let x = pos.0.clamp(body.x, body.x + body.w - 1.0);
                                self.col_at(body, x).unwrap_or(self.cursor.col)
                            };
                            let at = At { row, col };
                            if at != self.cursor {
                                self.select_in(cx, at, true);
                            }
                        }
                    }
                    None => {}
                }
                true
            }
            Event::MouseUp { .. } => {
                if self.drag == Some(Drag::Bars) {
                    self.bars.release();
                    // The thumb back from its held colour.
                    let geo = self.geometry(b);
                    for r in [self.bars.v_track(&geo), self.bars.h_track(&geo)]
                        .into_iter()
                        .flatten()
                    {
                        cx.set_needs_display_in(r);
                    }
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
                let to = (self.scroll.0 + dx, self.scroll.1 + dy);
                self.scroll_to(cx, to);
                true
            }
            // Near the right edge the vertical bar shows, near the bottom
            // the horizontal one (as a scroll view's, D-240, D-411), so
            // they're there to grab; the move goes on.
            Event::MouseMoved { pos } => {
                let geo = self.geometry(b);
                let view = geo.view;
                let (mx, my) = (
                    (geo.content.0 - view.w).max(0.0),
                    (geo.content.1 - view.h).max(0.0),
                );
                let before = (self.bars.v_track(&geo), self.bars.h_track(&geo));
                if my > 0.0 && pos.0 >= view.x + view.w - 2.0 * BAR {
                    self.bars.wake_v();
                }
                if mx > 0.0 && pos.1 >= view.y + view.h - 2.0 * BAR {
                    self.bars.wake_h();
                }
                let after = (self.bars.v_track(&geo), self.bars.h_track(&geo));
                if after != before {
                    for r in [before.0, before.1, after.0, after.1].into_iter().flatten() {
                        cx.set_needs_display_in(r);
                    }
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
                // Typing over a cell starts editing it with what's typed.
                if self.editing.is_none() {
                    let typed = match event {
                        Event::Ime(winit::event::Ime::Commit(t)) => Some(t.clone()),
                        Event::KeyDown(k) => k
                            .text
                            .as_ref()
                            .map(|t| t.to_string())
                            .filter(|t| t.chars().all(|c| !c.is_control())),
                        _ => None,
                    };
                    let Some(t) = typed.filter(|t| !t.is_empty()) else {
                        return false;
                    };
                    return self.begin_edit(cx, Some(&t));
                }
                let Some((_, input)) = self.editing.as_mut() else {
                    return false;
                };
                if input.handle(&we) == InputResult::Ignored {
                    return false;
                }
                cx.set_needs_display();
                true
            }
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                true
            }
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        use actions::*;
        self.sync();
        let a = action;
        if self.editing.is_some() {
            if *a == INSERT_NEWLINE {
                self.commit(cx);
                let c = self.cursor;
                self.select_in(
                    cx,
                    At {
                        row: c.row + 1,
                        col: c.col,
                    },
                    false,
                );
                return true;
            }
            if *a == INSERT_TAB || *a == INSERT_BACKTAB {
                self.commit(cx);
                let c = self.cursor;
                let col = if *a == INSERT_TAB {
                    c.col + 1
                } else {
                    c.col.saturating_sub(1)
                };
                self.select_in(cx, At { row: c.row, col }, false);
                return true;
            }
            if *a == CANCEL {
                return self.cancel(cx);
            }
            if let Some((_, input)) = self.editing.as_mut() {
                return match input.perform(a) {
                    InputResult::Ignored => false,
                    _ => {
                        cx.set_needs_display();
                        true
                    }
                };
            }
        }
        let c = self.cursor;
        let page = ((self.body(cx.bounds()).h / ROW_H) as usize).max(1);
        let last_row = self.order.len().saturating_sub(1);
        let last_col = self.widths.len().saturating_sub(1);
        let mv = |row: usize, col: usize| At { row, col };
        let target = match a {
            x if *x == MOVE_UP || *x == MOVE_UP_SEL => Some(mv(c.row.saturating_sub(1), c.col)),
            x if *x == MOVE_DOWN || *x == MOVE_DOWN_SEL => {
                Some(mv((c.row + 1).min(last_row), c.col))
            }
            x if *x == MOVE_LEFT || *x == MOVE_LEFT_SEL || *x == INSERT_BACKTAB => {
                Some(mv(c.row, c.col.saturating_sub(1)))
            }
            x if *x == MOVE_RIGHT || *x == MOVE_RIGHT_SEL || *x == INSERT_TAB => {
                Some(mv(c.row, (c.col + 1).min(last_col)))
            }
            x if *x == PAGE_UP || *x == PAGE_UP_SEL => Some(mv(c.row.saturating_sub(page), c.col)),
            x if *x == PAGE_DOWN || *x == PAGE_DOWN_SEL => {
                Some(mv((c.row + page).min(last_row), c.col))
            }
            x if *x == MOVE_TO_BEGINNING_OF_LINE || *x == MOVE_TO_BEGINNING_OF_LINE_SEL => {
                Some(mv(c.row, 0))
            }
            x if *x == MOVE_TO_END_OF_LINE || *x == MOVE_TO_END_OF_LINE_SEL => {
                Some(mv(c.row, last_col))
            }
            x if *x == MOVE_TO_BEGINNING_OF_DOCUMENT || *x == MOVE_TO_BEGINNING_OF_DOCUMENT_SEL => {
                Some(mv(0, c.col))
            }
            x if *x == MOVE_TO_END_OF_DOCUMENT || *x == MOVE_TO_END_OF_DOCUMENT_SEL => {
                Some(mv(last_row, c.col))
            }
            _ => None,
        };
        if let Some(t) = target {
            let extend = [
                MOVE_UP_SEL,
                MOVE_DOWN_SEL,
                MOVE_LEFT_SEL,
                MOVE_RIGHT_SEL,
                PAGE_UP_SEL,
                PAGE_DOWN_SEL,
                MOVE_TO_BEGINNING_OF_LINE_SEL,
                MOVE_TO_END_OF_LINE_SEL,
                MOVE_TO_BEGINNING_OF_DOCUMENT_SEL,
                MOVE_TO_END_OF_DOCUMENT_SEL,
            ]
            .contains(a);
            self.select_in(cx, t, extend);
            return true;
        }
        if *a == INSERT_NEWLINE {
            let row = self.cursor.row;
            return self.activate(cx, row) || self.begin_edit(cx, None);
        }
        if *a == SELECT_ALL {
            self.anchor = At { row: 0, col: 0 };
            self.cursor = At {
                row: last_row,
                col: last_col,
            };
            cx.set_needs_display();
            return true;
        }
        if *a == COPY || *a == CUT {
            crate::clipboard::set(&self.copy_text());
            if *a == CUT {
                self.clear_selection();
                cx.set_needs_display();
            }
            return true;
        }
        if *a == PASTE {
            if let Some(t) = crate::clipboard::get() {
                self.paste_text(&t);
                cx.set_needs_display();
            }
            return true;
        }
        if *a == DELETE_BACKWARD || *a == DELETE_FORWARD {
            self.clear_selection();
            cx.set_needs_display();
            return true;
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
            MOVE_UP_SEL,
            MOVE_DOWN_SEL,
            MOVE_LEFT_SEL,
            MOVE_RIGHT_SEL,
            PAGE_UP,
            PAGE_DOWN,
            PAGE_UP_SEL,
            PAGE_DOWN_SEL,
            MOVE_TO_BEGINNING_OF_LINE,
            MOVE_TO_END_OF_LINE,
            MOVE_TO_BEGINNING_OF_LINE_SEL,
            MOVE_TO_END_OF_LINE_SEL,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_DOCUMENT,
            MOVE_TO_BEGINNING_OF_DOCUMENT_SEL,
            MOVE_TO_END_OF_DOCUMENT_SEL,
            INSERT_NEWLINE,
            INSERT_TAB,
            INSERT_BACKTAB,
            SELECT_ALL,
            COPY,
            CUT,
            PASTE,
            DELETE_BACKWARD,
            DELETE_FORWARD,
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
            Some((_, input)) => Some(input.caret_rect),
            None => Some(self.cell_rect(self.bounds, self.cursor)),
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Table);
        cx.node.set_label(self.label.as_str());
        let m = self.model.borrow();
        cx.node.set_row_count(self.order.len());
        cx.node.set_column_count(m.columns());
        // The rows in view as virtual children: each a row of cells' text.
        let first = (self.scroll.1 / ROW_H) as usize;
        for v in first..(first + 60).min(self.order.len()) {
            let r = self.order[v];
            let mut n = accesskit::Node::new(accesskit::Role::Row);
            let text: Vec<String> = (0..m.columns()).map(|c| m.cell(r, c)).collect();
            n.set_label(text.join(", "));
            n.set_row_index(v);
            n.set_selected(self.range().0.contains(&v));
            cx.add_virtual_child(v as u32, n);
        }
    }

    crate::impl_as_any!();
}

/// A table in memory: rows of strings under a header. The kitchen sink's,
/// tests', and a simple model for any owner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub version: u64,
}

impl MemoryTable {
    pub fn new(headers: Vec<String>, rows: Vec<Vec<String>>) -> Self {
        Self {
            headers,
            rows,
            version: 1,
        }
    }

    pub fn shared(self) -> SharedModel {
        Rc::new(RefCell::new(self))
    }
}

impl TableModel for MemoryTable {
    fn rows(&self) -> usize {
        self.rows.len()
    }
    fn columns(&self) -> usize {
        self.headers.len()
    }
    fn header(&self, column: usize) -> String {
        self.headers.get(column).cloned().unwrap_or_default()
    }
    fn cell(&self, row: usize, column: usize) -> String {
        self.rows
            .get(row)
            .and_then(|r| r.get(column))
            .cloned()
            .unwrap_or_default()
    }
    fn set_cell(&mut self, row: usize, column: usize, text: &str) {
        if let Some(r) = self.rows.get_mut(row) {
            if r.len() <= column {
                r.resize(column + 1, String::new());
            }
            r[column] = text.to_string();
            self.version += 1;
        }
    }
    fn set_header(&mut self, column: usize, text: &str) {
        if let Some(h) = self.headers.get_mut(column) {
            *h = text.to_string();
            self.version += 1;
        }
    }
    fn insert_rows(&mut self, at: usize, count: usize) {
        let at = at.min(self.rows.len());
        let cols = self.headers.len();
        for _ in 0..count {
            self.rows.insert(at, vec![String::new(); cols]);
        }
        self.version += 1;
    }
    fn remove_rows(&mut self, rows: &[usize]) {
        for &r in rows.iter().rev() {
            if r < self.rows.len() {
                self.rows.remove(r);
            }
        }
        self.version += 1;
    }
    fn insert_column(&mut self, at: usize, header: &str) {
        let at = at.min(self.headers.len());
        self.headers.insert(at, header.to_string());
        for r in &mut self.rows {
            let at = at.min(r.len());
            r.insert(at, String::new());
        }
        self.version += 1;
    }
    fn remove_column(&mut self, column: usize) {
        if column < self.headers.len() {
            self.headers.remove(column);
            for r in &mut self.rows {
                if column < r.len() {
                    r.remove(column);
                }
            }
            self.version += 1;
        }
    }
    fn version(&self) -> u64 {
        self.version
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;

    fn people() -> SharedModel {
        MemoryTable::new(
            vec!["name".into(), "age".into(), "city".into()],
            vec![
                vec!["Ada".into(), "36".into(), "London".into()],
                vec!["Grace".into(), "85".into(), "New York".into()],
                vec!["Alan".into(), "41".into(), "Wilmslow".into()],
                vec!["Linus".into(), "9".into(), "Helsinki".into()],
            ],
        )
        .shared()
    }

    fn table(model: SharedModel) -> (WidgetTree, crate::kit::WidgetId) {
        let mut tree = WidgetTree::new();
        let id = tree.add(TableView::new(model));
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((600.0, 300.0), 1.0, &mut text);
        tree.set_focus(Some(id));
        (tree, id)
    }

    fn view(tree: &mut WidgetTree, id: crate::kit::WidgetId) -> &mut TableView {
        tree.get_mut_quiet::<TableView>(id).unwrap()
    }

    /// In the cell being edited, clicks work as in a text field: one
    /// places the caret, two select a word, three everything, each kept
    /// through the pointer's twitch; ⌘Z undoes the typing.
    #[test]
    fn the_cell_editor_takes_clicks_and_undo() {
        use winit::event::MouseButton::Left;
        let model = MemoryTable::new(
            vec!["name".into(), "note".into()],
            vec![vec!["Ada".into(), "first of many".into()]],
        )
        .shared();
        let (mut tree, id) = table(model);
        let mut text = oxide_render::TextSystem::new();
        let mut paint = |tree: &mut WidgetTree| {
            tree.layout((600.0, 300.0), 1.0, &mut text);
            let mut scene = oxide_render::Scene::new(1.0);
            tree.invalidate_all();
            tree.paint(&mut scene, &mut text);
        };
        paint(&mut tree);
        let frame = tree.frame(id);
        let cell = view(&mut tree, id).cell_rect(frame, At { row: 0, col: 1 });
        let start = (cell.x + 10.0, cell.y + cell.h / 2.0);
        // Select the cell and start editing it (a double-click).
        tree.mouse_down(start, Left, 1);
        tree.mouse_up(start, Left);
        tree.mouse_down(start, Left, 2);
        tree.mouse_up(start, Left);
        assert!(view(&mut tree, id).is_editing());
        paint(&mut tree);
        // The x of byte 10 ("many") in the editor's line.
        let x = {
            let t = view(&mut tree, id);
            let (ox, s, line) = t.edit_line.as_ref().unwrap();
            ox + line.x_for_byte(10) / s + 2.0
        };
        let at = (x, start.1);
        let sel = |tree: &mut WidgetTree| view(tree, id).editing.as_ref().unwrap().1.selection();
        tree.mouse_down(at, Left, 1);
        tree.mouse_up(at, Left);
        assert_eq!(sel(&mut tree), None, "a click places the caret");
        assert_eq!(view(&mut tree, id).editing.as_ref().unwrap().1.caret, 10);
        tree.mouse_down(at, Left, 2);
        tree.mouse_moved((at.0 + 1.0, at.1));
        tree.mouse_up((at.0 + 1.0, at.1), Left);
        assert_eq!(sel(&mut tree), Some(9..13), "a double-click: the word");
        tree.mouse_down(at, Left, 3);
        tree.mouse_up(at, Left);
        assert_eq!(sel(&mut tree), Some(0..13), "a triple-click: all of it");
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("x".into())));
        tree.perform_action(&actions::UNDO);
        assert_eq!(
            view(&mut tree, id).editing.as_ref().unwrap().1.text,
            "first of many",
            "⌘Z"
        );
    }

    /// A long table's vertical bar shows when the mouse nears the right
    /// edge (as a scroll view's, D-240), so it can be grabbed: dragging its
    /// thumb scrolls the rows rather than selecting cells.
    #[test]
    fn its_scrollbar_wakes_near_the_edge_and_drags() {
        let rows = (0..500)
            .map(|i| vec![format!("row {i}"), i.to_string(), "x".into()])
            .collect();
        let model = MemoryTable::new(vec!["a".into(), "b".into(), "c".into()], rows).shared();
        let (mut tree, id) = table(model);
        let b = tree.frame(id);
        let x = b.x + b.w - super::super::scrollbars::BAR / 2.0;
        let y = b.y + HEADER_H + 20.0;
        tree.mouse_moved((x, y));
        tree.mouse_down((x, y), MouseButton::Left, 1);
        tree.mouse_moved((x, y + 120.0)); // held: a drag
        tree.mouse_up((x, y + 120.0), MouseButton::Left);
        let t = view(&mut tree, id);
        assert!(
            t.scroll.1 > 0.0,
            "the thumb dragged the rows: {:?}",
            t.scroll
        );
        assert_eq!(t.cursor.row, 0, "no cells selected by the drag");
    }

    /// Sorting is a view: numbers by value, then back to the file's order;
    /// filtering keeps the matching rows; the active cell stays on its
    /// row.
    #[test]
    fn sort_and_filter_are_views() {
        let m = people();
        let (mut tree, id) = table(m.clone());
        let t = view(&mut tree, id);
        t.set_sort(Some((1, true)));
        assert_eq!(t.order, [3, 0, 2, 1], "9, 36, 41, 85 as numbers");
        t.set_sort(Some((0, false)));
        assert_eq!(t.order, [3, 1, 2, 0]);
        t.set_sort(None);
        assert_eq!(t.order, [0, 1, 2, 3]);
        t.set_filter("lon");
        assert_eq!(t.order, [0], "London");
        t.set_filter("");
        assert_eq!(m.borrow().rows(), 4, "the model untouched");
    }

    /// Keys move the active cell; Enter edits, Enter again commits and
    /// goes down; typing replaces a cell; Escape cancels; Tab goes across.
    #[test]
    fn cells_are_edited_from_the_keyboard() {
        let m = people();
        let (mut tree, id) = table(m.clone());
        tree.perform_action(&actions::MOVE_RIGHT);
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(
            view(&mut tree, id).active(),
            Some(CellRef { row: 1, column: 1 })
        );
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert!(view(&mut tree, id).is_editing());
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("86".into())));
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(m.borrow().cell(1, 1), "86");
        assert_eq!(
            view(&mut tree, id).active(),
            Some(CellRef { row: 2, column: 1 })
        );
        // Typing starts an edit with what's typed.
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("4".into())));
        tree.perform_action(&actions::CANCEL);
        assert_eq!(m.borrow().cell(2, 1), "41", "cancelled");
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("42".into())));
        tree.perform_action(&actions::INSERT_TAB);
        assert_eq!(m.borrow().cell(2, 1), "42");
        assert_eq!(
            view(&mut tree, id).active(),
            Some(CellRef { row: 2, column: 2 })
        );
    }

    /// A range copies as tab-separated text; pasting it elsewhere fills as
    /// many cells (adding rows past the end); ⌫ clears.
    #[test]
    fn ranges_copy_paste_and_clear() {
        let m = people();
        let (mut tree, id) = table(m.clone());
        tree.perform_action(&actions::MOVE_RIGHT_SEL);
        tree.perform_action(&actions::MOVE_DOWN_SEL);
        let t = view(&mut tree, id);
        assert_eq!(t.copy_text(), "Ada\t36\nGrace\t85");
        t.select(At { row: 3, col: 1 }, false);
        t.paste_text("a\tb\nc\td\n");
        let mm = m.borrow();
        assert_eq!(mm.rows(), 5, "a row added");
        assert_eq!((mm.cell(3, 1), mm.cell(3, 2)), ("a".into(), "b".into()));
        assert_eq!((mm.cell(4, 1), mm.cell(4, 2)), ("c".into(), "d".into()));
        drop(mm);
        tree.perform_action(&actions::DELETE_BACKWARD);
        assert_eq!(m.borrow().cell(3, 1), "", "the active cell cleared");
    }

    /// Rows and columns go in and out through the view.
    #[test]
    fn rows_and_columns_insert_and_delete() {
        let m = people();
        let (mut tree, id) = table(m.clone());
        let t = view(&mut tree, id);
        t.insert_row(true);
        assert_eq!(m.borrow().rows(), 5);
        assert_eq!(t.active(), Some(CellRef { row: 1, column: 0 }));
        t.delete_rows();
        assert_eq!(m.borrow().rows(), 4);
        t.insert_column(true, "email");
        assert_eq!(m.borrow().header(1), "email");
        assert_eq!(t.widths.len(), 4);
        t.rename_column(1, "mail");
        assert_eq!(m.borrow().header(1), "mail");
        t.delete_column();
        assert_eq!(m.borrow().columns(), 3);
        assert_eq!(m.borrow().header(1), "age");
    }

    /// Wide tables scroll sideways as well as down.
    #[test]
    fn it_scrolls_both_ways() {
        let rows = (0..100)
            .map(|r| (0..12).map(|c| format!("r{r}c{c} text")).collect())
            .collect();
        let headers = (0..12).map(|c| format!("column {c}")).collect();
        let (mut tree, id) = table(MemoryTable::new(headers, rows).shared());
        tree.scroll((300.0, 150.0), 50.0, 0.0, false);
        tree.scroll((300.0, 150.0), 0.0, 40.0, false);
        let t = view(&mut tree, id);
        assert_eq!(t.scroll, (50.0, 40.0), "widths {:?}", t.widths);
    }
}
