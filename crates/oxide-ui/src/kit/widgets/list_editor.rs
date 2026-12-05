//! A list of strings to add to, remove from and edit (IntelliJ's
//! `ToolbarDecorator` over a list, as Settings ▸ Build, Execution,
//! Deployment ▸ Trusted Locations has; D-782): a bordered box with a
//! toolbar (+ Add, − Remove, Edit, and Move Up and Down if the order
//! matters) over its rows.
//!
//! - **Add:** a list of folders asks for one with the system's panel (a
//!   sheet on the window), shown as `~/…` under the home folder; a list of
//!   text adds an empty row and edits it. ⌘N (IntelliJ's New in dialogs)
//!   adds too. A row already there is selected rather than added twice.
//! - **Remove:** the selected rows (− or ⌫/⌦); the row after them is
//!   selected.
//! - **Edit:** in place (Edit, Enter or a double-click): Enter keeps it,
//!   Escape or a click elsewhere drops it; emptied, the row is kept as it
//!   was (an added text row left empty goes).
//! - **Select:** a click, ⌘-click to add or take away a row, ⇧-click or
//!   ⇧↑/⇧↓ for a range, ↑/↓, ⌘↑/⌘↓ for the ends, ⌘A for all.
//!
//! It grows with its rows (at least `min_rows` tall): the page around it
//! scrolls. Focus shows through the selection's colour, as a list's does.
//! Its accessibility node holds a toolbar of buttons and a list box of
//! rows. `view::list_editor` binds it to a `State<Vec<String>>`.

use std::collections::BTreeSet;
use std::time::Instant;

use oxide_render::{Icon, Quad, Rect};
use taffy::{Dimension, Style};

use crate::kit::widgets::InlineEdit;
use crate::kit::widgets::basic::ui_style;
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, actions,
};
use crate::theme;

/// What the rows are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListItems {
    /// Folders: Add asks for one with the system's panel.
    Folders,
    /// Free text: Add adds an empty row to type in.
    Text,
}

/// The list as it is now, after each change made in it.
pub type OnChange = Box<dyn FnMut(&[String])>;

const TOOLBAR_H: f32 = 28.0;
const BTN: f32 = 22.0;
const BTN_GAP: f32 = 2.0;
const ROW_H: f32 = 24.0;
const PAD_X: f32 = 8.0;
const ICON: f32 = 16.0;
/// Without a width from its parent.
const MIN_W: f32 = 320.0;

/// Accessibility's virtual children: rows are their index; these sit
/// at the top of the range.
const A11Y_TOOLBAR: u32 = u32::MAX - 1;
const A11Y_LIST: u32 = u32::MAX - 2;
const A11Y_BUTTON: u32 = u32::MAX - 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Add,
    Remove,
    Edit,
    Up,
    Down,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Add => "Add",
            Tool::Remove => "Remove",
            Tool::Edit => "Edit",
            Tool::Up => "Move Up",
            Tool::Down => "Move Down",
        }
    }

    fn icon(self) -> &'static Icon {
        match self {
            Tool::Add => crate::icons::general_add(),
            Tool::Remove => crate::icons::general_remove(),
            Tool::Edit => crate::icons::edit(),
            Tool::Up => crate::icons::general_move_up(),
            Tool::Down => crate::icons::general_move_down(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Tool(usize),
    Row(usize),
}

/// A row being edited in place.
struct Editing {
    overlay: WidgetId,
    row: usize,
    /// Added for it: dropped if the edit is.
    fresh: bool,
}

pub struct ListEditor {
    items: Vec<String>,
    kind: ListItems,
    label: String,
    empty: String,
    prompt: String,
    min_rows: usize,
    reorder: bool,
    selected: BTreeSet<usize>,
    /// The row the keys move from (the last clicked or moved to).
    lead: Option<usize>,
    /// Where a ⇧ range starts.
    anchor: Option<usize>,
    hover: Option<Spot>,
    on_change: Option<OnChange>,
    editing: Option<Editing>,
    /// Rows came or went outside an event (an edit ended by a click
    /// elsewhere): measured again when next drawn.
    resized: bool,
}

impl ListEditor {
    pub fn new(items: Vec<String>, kind: ListItems) -> Self {
        Self {
            items,
            kind,
            label: String::new(),
            empty: "Nothing added".into(),
            prompt: "Add".into(),
            min_rows: 4,
            reorder: false,
            selected: BTreeSet::new(),
            lead: None,
            anchor: None,
            hover: None,
            on_change: None,
            editing: None,
            resized: false,
        }
    }

    /// What it's called (for accessibility).
    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// What it shows without rows ("No trusted locations").
    pub fn empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty = text.into();
        self
    }

    /// The folder panel's button.
    pub fn prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = prompt.into();
        self
    }

    /// At least this many rows tall.
    pub fn min_rows(mut self, rows: usize) -> Self {
        self.min_rows = rows;
        self
    }

    /// The order matters: Move Up and Move Down.
    pub fn reorderable(mut self) -> Self {
        self.reorder = true;
        self
    }

    pub fn on_change(mut self, f: impl FnMut(&[String]) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn set_on_change(&mut self, f: impl FnMut(&[String]) + 'static) {
        self.on_change = Some(Box::new(f));
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }

    /// Replace the rows (from its owner; `on_change` isn't called). Reach
    /// it through `tree.get_mut`: its height may change.
    pub fn set_items(&mut self, items: Vec<String>) {
        if items == self.items {
            return;
        }
        self.items = items;
        let n = self.items.len();
        self.selected.retain(|&r| r < n);
        self.lead = self.lead.filter(|&r| r < n);
        self.anchor = self.anchor.filter(|&r| r < n);
        self.hover = None;
    }

    pub fn set_kind(&mut self, kind: ListItems) {
        self.kind = kind;
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
    }

    pub fn set_empty_text(&mut self, text: impl Into<String>) {
        self.empty = text.into();
    }

    pub fn set_min_rows(&mut self, rows: usize) {
        self.min_rows = rows;
    }

    /// Whether the order matters (Move Up and Move Down on the toolbar).
    /// Reach it through `tree.get_mut`: the toolbar changes.
    pub fn set_reorderable(&mut self, on: bool) {
        self.reorder = on;
    }

    /// The selected rows, in order.
    pub fn selected(&self) -> Vec<usize> {
        self.selected.iter().copied().collect()
    }

    /// Select exactly these rows (the last is the lead).
    pub fn select_rows(&mut self, rows: &[usize]) {
        self.selected = rows
            .iter()
            .copied()
            .filter(|&r| r < self.items.len())
            .collect();
        self.lead = rows.last().copied().filter(|&r| r < self.items.len());
        self.anchor = rows.first().copied().filter(|&r| r < self.items.len());
    }

    /// Whether a row is being edited in place.
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Its height for this many rows.
    pub fn height_for(&self, rows: usize) -> f32 {
        1.0 + TOOLBAR_H + 1.0 + rows.max(self.min_rows) as f32 * ROW_H + 1.0
    }

    fn tools(&self) -> &'static [Tool] {
        if self.reorder {
            &[Tool::Add, Tool::Remove, Tool::Edit, Tool::Up, Tool::Down]
        } else {
            &[Tool::Add, Tool::Remove, Tool::Edit]
        }
    }

    fn enabled(&self, t: Tool) -> bool {
        let first = self.selected.first().copied();
        let last = self.selected.last().copied();
        match t {
            Tool::Add => self.editing.is_none(),
            Tool::Remove => !self.selected.is_empty(),
            Tool::Edit => self.selected.len() == 1,
            Tool::Up => first.is_some_and(|r| r > 0),
            Tool::Down => last.is_some_and(|r| r + 1 < self.items.len()),
        }
    }

    fn tool_rect(b: Rect, i: usize) -> Rect {
        Rect::new(
            b.x + 4.0 + i as f32 * (BTN + BTN_GAP),
            b.y + 1.0 + (TOOLBAR_H - BTN) / 2.0,
            BTN,
            BTN,
        )
    }

    fn toolbar_rect(b: Rect) -> Rect {
        Rect::new(b.x + 1.0, b.y + 1.0, (b.w - 2.0).max(0.0), TOOLBAR_H)
    }

    /// The rows' area, under the toolbar's line.
    fn list_rect(b: Rect) -> Rect {
        let top = b.y + 2.0 + TOOLBAR_H;
        Rect::new(
            b.x + 1.0,
            top,
            (b.w - 2.0).max(0.0),
            (b.y + b.h - 1.0 - top).max(0.0),
        )
    }

    fn row_rect(b: Rect, row: usize) -> Rect {
        let l = Self::list_rect(b);
        Rect::new(l.x, l.y + row as f32 * ROW_H, l.w, ROW_H)
    }

    /// Where a row's text starts, from the row's left.
    fn text_x(&self) -> f32 {
        match self.kind {
            ListItems::Folders => PAD_X + ICON + 6.0,
            ListItems::Text => PAD_X,
        }
    }

    fn spot_at(&self, b: Rect, pos: (f32, f32)) -> Option<Spot> {
        let inside =
            |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        if let Some(i) = (0..self.tools().len()).find(|&i| inside(Self::tool_rect(b, i))) {
            return Some(Spot::Tool(i));
        }
        let l = Self::list_rect(b);
        if !inside(l) {
            return None;
        }
        let row = ((pos.1 - l.y) / ROW_H).floor() as usize;
        (row < self.items.len()).then_some(Spot::Row(row))
    }

    fn spot_rect(b: Rect, s: Spot) -> Rect {
        match s {
            Spot::Tool(i) => Self::tool_rect(b, i),
            Spot::Row(r) => Self::row_rect(b, r),
        }
    }

    fn notify(&mut self) {
        if let Some(f) = &mut self.on_change {
            f(&self.items);
        }
    }

    /// Repaint these rows (their selection changed).
    fn repaint_rows(cx: &mut EventCx, rows: impl IntoIterator<Item = usize>) {
        let b = cx.bounds();
        for r in rows {
            cx.set_needs_display_in(Self::row_rect(b, r));
        }
    }

    /// Repaint the toolbar (what's enabled follows the selection).
    fn repaint_toolbar(cx: &mut EventCx) {
        let b = cx.bounds();
        cx.set_needs_display_in(Self::toolbar_rect(b));
    }

    /// Select `rows`, with `lead` the row the keys move from; repaints
    /// what changed.
    fn select(&mut self, cx: &mut EventCx, rows: BTreeSet<usize>, lead: Option<usize>) {
        let changed: Vec<usize> = self.selected.symmetric_difference(&rows).copied().collect();
        let tools_before: Vec<bool> = self.tools().iter().map(|&t| self.enabled(t)).collect();
        self.selected = rows;
        self.lead = lead;
        Self::repaint_rows(cx, changed);
        let tools_after: Vec<bool> = self.tools().iter().map(|&t| self.enabled(t)).collect();
        if tools_before != tools_after {
            Self::repaint_toolbar(cx);
        }
        if let Some(l) = lead {
            let b = cx.bounds();
            cx.reveal_rect(Self::row_rect(b, l));
        }
        cx.accessibility_changed();
    }

    fn select_one(&mut self, cx: &mut EventCx, row: usize) {
        self.anchor = Some(row);
        self.select(cx, BTreeSet::from([row]), Some(row));
    }

    /// Rows came or went: measured again, all repainted.
    fn rows_changed(&mut self, cx: &mut EventCx) {
        cx.set_needs_measure();
        cx.set_needs_display();
        cx.accessibility_changed();
    }

    fn press(&mut self, cx: &mut EventCx, t: Tool) {
        if !self.enabled(t) {
            return;
        }
        match t {
            Tool::Add => self.add(cx),
            Tool::Remove => self.remove_selected(cx),
            Tool::Edit => {
                if let Some(&r) = self.selected.first() {
                    self.edit(cx, r, false);
                }
            }
            Tool::Up => self.move_selected(cx, -1),
            Tool::Down => self.move_selected(cx, 1),
        }
    }

    fn add(&mut self, cx: &mut EventCx) {
        match self.kind {
            ListItems::Folders => {
                let prompt = self.prompt.clone();
                cx.choose_folder(&prompt, |l: &mut ListEditor, cx, folder| {
                    if let Some(f) = folder {
                        l.add_item(cx, home_relative(&f));
                        cx.request_focus();
                    }
                });
            }
            ListItems::Text => {
                self.items.push(String::new());
                let row = self.items.len() - 1;
                self.rows_changed(cx);
                self.select_one(cx, row);
                self.edit(cx, row, true);
            }
        }
    }

    /// Add `text` (selecting it if it's there already).
    pub fn add_item(&mut self, cx: &mut EventCx, text: String) {
        let row = match self.items.iter().position(|i| *i == text) {
            Some(r) => r,
            None => {
                self.items.push(text);
                self.notify();
                self.rows_changed(cx);
                self.items.len() - 1
            }
        };
        self.select_one(cx, row);
    }

    fn remove_selected(&mut self, cx: &mut EventCx) {
        let Some(&first) = self.selected.first() else {
            return;
        };
        for &r in self.selected.iter().rev() {
            self.items.remove(r);
        }
        self.selected.clear();
        self.notify();
        self.rows_changed(cx);
        if self.items.is_empty() {
            self.lead = None;
            self.anchor = None;
        } else {
            self.select_one(cx, first.min(self.items.len() - 1));
        }
    }

    fn move_selected(&mut self, cx: &mut EventCx, by: isize) {
        let rows: Vec<usize> = self.selected.iter().copied().collect();
        let order: Vec<usize> = if by < 0 {
            rows.clone()
        } else {
            rows.iter().rev().copied().collect()
        };
        for r in order {
            let to = (r as isize + by) as usize;
            self.items.swap(r, to);
        }
        let moved: BTreeSet<usize> = rows.iter().map(|&r| (r as isize + by) as usize).collect();
        self.notify();
        let lead = self.lead.map(|l| (l as isize + by) as usize);
        self.anchor = self.anchor.map(|a| (a as isize + by) as usize);
        self.selected = moved.clone();
        // The rows moved: all of them repaint (their text changed).
        cx.set_needs_display();
        self.select(cx, moved, lead);
    }

    /// Edit `row` in place.
    fn edit(&mut self, cx: &mut EventCx, row: usize, fresh: bool) {
        let Some(text) = self.items.get(row) else {
            return;
        };
        let b = cx.bounds();
        let r = Self::row_rect(b, row);
        let x = r.x + self.text_x() - 4.0;
        let at = Rect::new(x, r.y + 2.0, (r.x + r.w - 4.0 - x).max(40.0), ROW_H - 4.0);
        let list = cx.id();
        let edit = InlineEdit::new(text, theme::ui_font(), theme::UI_FONT_SIZE, ROW_H - 4.0)
            .min_width(at.w)
            .on_done(move |cx, text| {
                let resized = cx
                    .widget_mut::<ListEditor>(list)
                    .is_some_and(|l| l.end_edit(text));
                if resized {
                    cx.tree.measure_again(list);
                }
                cx.focus(list);
            });
        let overlay = cx.show_overlay(
            edit,
            at,
            OverlayOptions {
                placement: Placement::At,
                gap: 0.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        cx.focus(overlay);
        self.editing = Some(Editing {
            overlay,
            row,
            fresh,
        });
        Self::repaint_toolbar(cx);
    }

    /// The edit ended: `Some(text)` kept, `None` dropped. Returns whether
    /// rows came or went.
    fn end_edit(&mut self, text: Option<&str>) -> bool {
        let Some(e) = self.editing.take() else {
            return false;
        };
        let text = text.map(str::trim).filter(|t| !t.is_empty());
        let taken = |t: &str| {
            self.items
                .iter()
                .enumerate()
                .any(|(i, x)| i != e.row && x == t)
        };
        match text {
            Some(t) if !taken(t) => {
                if self.items.get(e.row).is_some_and(|x| x != t) {
                    self.items[e.row] = t.to_string();
                    self.notify();
                }
                false
            }
            // Dropped, emptied, or there already: an added row goes.
            _ if e.fresh && e.row < self.items.len() => {
                self.items.remove(e.row);
                self.selected.clear();
                self.lead = None;
                self.anchor = None;
                self.notify();
                true
            }
            _ => false,
        }
    }
}

/// `p` as `~/…` under the home folder.
fn home_relative(p: &std::path::Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from)
        && !home.as_os_str().is_empty()
        && let Ok(rest) = p.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", rest.display())
        };
    }
    p.display().to_string()
}

impl Widget for ListEditor {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, w: Option<f32>) -> (f32, f32) {
        (w.unwrap_or(MIN_W), self.height_for(self.items.len()))
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        match self.hover {
            Some(Spot::Tool(i)) => self.tools().get(i).map(|t| t.name().to_string()),
            _ => None,
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if std::mem::take(&mut self.resized) {
            cx.set_needs_measure();
            cx.set_needs_display_in_at(b, Instant::now());
        }
        cx.scene
            .quad(Quad::fill(b, theme::FIELD.get()).border(1.0, theme::CONTROL_BORDER.get()));
        // The toolbar, and its line.
        for (i, &t) in self.tools().iter().enumerate() {
            let r = Self::tool_rect(b, i);
            let on = self.enabled(t);
            if on && self.hover == Some(Spot::Tool(i)) {
                cx.scene
                    .quad(Quad::fill(r, theme::ICON_HOVER.get()).rounded(4.0));
            }
            cx.text.paint_icon(
                cx.scene,
                t.icon(),
                (r.x + (r.w - ICON) / 2.0, r.y + (r.h - ICON) / 2.0),
                ICON,
                if on { 1.0 } else { 0.35 },
            );
        }
        cx.scene.quad(Quad::fill(
            Rect::new(b.x + 1.0, b.y + 1.0 + TOOLBAR_H, (b.w - 2.0).max(0.0), 1.0),
            theme::CONTROL_BORDER.get(),
        ));
        // The rows.
        let list = Self::list_rect(b);
        let style = ui_style(theme::UI_FONT_SIZE);
        if self.items.is_empty() {
            let line = cx
                .text
                .shape_line(&self.empty, &[], theme::UI_TEXT_MUTED.get(), &style, s);
            let x = list.x + ((list.w - line.width / s) / 2.0).max(PAD_X);
            let y = list.y + ((list.h - line.height / s) / 2.0);
            let (x, y) = ((x * s).round() / s, (y * s).round() / s);
            cx.scene.push_clip(list);
            cx.text.paint_line(cx.scene, &line, (x, y));
            cx.scene.pop_clip();
            return;
        }
        let active = cx.is_focused() && cx.is_window_focused();
        cx.scene.push_clip(list);
        for (row, text) in self.items.iter().enumerate() {
            let r = Self::row_rect(b, row);
            if !cx.scene.shows(r) {
                continue;
            }
            if self.selected.contains(&row) {
                let c = if active {
                    theme::SELECTION
                } else {
                    theme::SELECTION_INACTIVE
                };
                cx.scene.quad(Quad::fill(r, c.get()));
            } else if self.hover == Some(Spot::Row(row)) {
                cx.scene.quad(Quad::fill(r, theme::LIST_HOVER.get()));
            }
            if self.kind == ListItems::Folders {
                cx.text.paint_icon(
                    cx.scene,
                    crate::icons::folder(),
                    (r.x + PAD_X, r.y + (ROW_H - ICON) / 2.0),
                    ICON,
                    1.0,
                );
            }
            let line = cx.text.shape_line(text, &[], theme::TEXT.get(), &style, s);
            let y = ((r.y + (ROW_H - line.height / s) / 2.0) * s).round() / s;
            cx.scene
                .push_clip(Rect::new(r.x, r.y, (r.w - 4.0).max(0.0), r.h));
            cx.text
                .paint_line(cx.scene, &line, (r.x + self.text_x(), y));
            cx.scene.pop_clip();
        }
        cx.scene.pop_clip();
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseDown {
                pos,
                button,
                click_count,
            } => {
                if *button != winit::event::MouseButton::Left {
                    return false;
                }
                match self.spot_at(b, *pos) {
                    Some(Spot::Tool(i)) => {
                        let t = self.tools()[i];
                        cx.request_focus();
                        self.press(cx, t);
                    }
                    Some(Spot::Row(row)) => {
                        cx.request_focus();
                        let m = cx.modifiers();
                        if m.super_key() {
                            let mut rows = self.selected.clone();
                            if !rows.remove(&row) {
                                rows.insert(row);
                            }
                            self.anchor = Some(row);
                            self.select(cx, rows, Some(row));
                        } else if m.shift_key() {
                            let a = self.anchor.unwrap_or(row);
                            let rows = (a.min(row)..=a.max(row)).collect();
                            self.select(cx, rows, Some(row));
                        } else {
                            self.select_one(cx, row);
                            if *click_count == 2 {
                                self.edit(cx, row, false);
                            }
                        }
                    }
                    None => {
                        cx.request_focus();
                        if Self::list_rect(b).y <= pos.1 && !self.selected.is_empty() {
                            self.anchor = None;
                            self.select(cx, BTreeSet::new(), None);
                        }
                    }
                }
                true
            }
            Event::MouseMoved { pos } => {
                let h = self.spot_at(b, *pos);
                if h != self.hover {
                    for s in [self.hover, h].into_iter().flatten() {
                        cx.set_needs_display_in(Self::spot_rect(b, s));
                    }
                    self.hover = h;
                }
                true
            }
            Event::MouseExited => {
                if let Some(h) = self.hover.take() {
                    cx.set_needs_display_in(Self::spot_rect(b, h));
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            Event::FocusGained | Event::FocusLost => {
                Self::repaint_rows(cx, self.selected.clone());
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        use actions::*;
        if !self.validate(action) {
            return false;
        }
        let a = action;
        let n = self.items.len();
        let last = n.saturating_sub(1);
        let moved = |by: isize, from: Option<usize>| match from {
            Some(r) => (r as isize + by).clamp(0, last as isize) as usize,
            None if by < 0 => last,
            None => 0,
        };
        if *a == MOVE_UP || *a == MOVE_DOWN {
            let to = moved(if *a == MOVE_UP { -1 } else { 1 }, self.lead);
            self.select_one(cx, to);
        } else if *a == MOVE_TO_BEGINNING_OF_DOCUMENT {
            self.select_one(cx, 0);
        } else if *a == MOVE_TO_END_OF_DOCUMENT {
            self.select_one(cx, last);
        } else if *a == MOVE_UP_SEL || *a == MOVE_DOWN_SEL {
            let to = moved(if *a == MOVE_UP_SEL { -1 } else { 1 }, self.lead);
            let from = *self.anchor.get_or_insert(self.lead.unwrap_or(to));
            self.select(cx, (from.min(to)..=from.max(to)).collect(), Some(to));
        } else if *a == SELECT_ALL {
            self.anchor = Some(0);
            self.select(cx, (0..n).collect(), Some(last));
        } else if *a == DELETE_BACKWARD || *a == DELETE_FORWARD {
            self.remove_selected(cx);
        } else if *a == INSERT_NEWLINE {
            if let Some(r) = self.lead.filter(|r| self.selected.contains(r)) {
                self.edit(cx, r, false);
            }
        } else if *a == GENERATE {
            self.add(cx);
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        use actions::*;
        let a = action;
        let n = self.items.len();
        if *a == GENERATE {
            return self.enabled(Tool::Add);
        }
        if *a == DELETE_BACKWARD || *a == DELETE_FORWARD {
            return !self.selected.is_empty();
        }
        if *a == INSERT_NEWLINE {
            return self.lead.is_some_and(|r| self.selected.contains(&r));
        }
        n > 0
            && [
                MOVE_UP,
                MOVE_DOWN,
                MOVE_UP_SEL,
                MOVE_DOWN_SEL,
                MOVE_TO_BEGINNING_OF_DOCUMENT,
                MOVE_TO_END_OF_DOCUMENT,
                SELECT_ALL,
            ]
            .contains(a)
    }

    fn overlay_closed(&mut self, overlay: WidgetId) {
        // Closed by a click elsewhere (Enter and Escape ended it already).
        if self.editing.as_ref().is_some_and(|e| e.overlay == overlay) && self.end_edit(None) {
            self.resized = true;
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        use accesskit::{Node, Role};
        let b = cx.bounds;
        cx.node.set_role(Role::Group);
        cx.node.set_label(self.label.as_str());
        // The toolbar and its buttons.
        let mut bar = Node::new(Role::Toolbar);
        bar.set_bounds(cx.rect(Self::toolbar_rect(b)));
        let mut buttons = Vec::new();
        for (i, &t) in self.tools().iter().enumerate() {
            let local = A11Y_BUTTON - i as u32;
            let mut n = Node::new(Role::Button);
            n.set_label(t.name());
            n.set_bounds(cx.rect(Self::tool_rect(b, i)));
            if self.enabled(t) {
                n.add_action(accesskit::Action::Click);
            } else {
                n.set_disabled();
            }
            buttons.push(cx.virtual_node_id(local));
            cx.add_virtual_child(local, n);
        }
        bar.set_children(buttons);
        cx.add_virtual_child(A11Y_TOOLBAR, bar);
        // The list and its rows.
        let mut list = Node::new(Role::ListBox);
        list.set_label(self.label.as_str());
        list.set_bounds(cx.rect(Self::list_rect(b)));
        list.set_multiselectable();
        list.add_action(accesskit::Action::Focus);
        if self.items.is_empty() {
            list.set_description(self.empty.as_str());
        }
        let mut rows = Vec::new();
        for (i, text) in self.items.iter().enumerate() {
            let mut n = Node::new(Role::ListBoxOption);
            n.set_label(text.as_str());
            n.set_selected(self.selected.contains(&i));
            n.set_position_in_set(i + 1);
            n.set_size_of_set(self.items.len());
            n.set_bounds(cx.rect(Self::row_rect(b, i)));
            n.add_action(accesskit::Action::Click);
            n.add_action(accesskit::Action::Focus);
            rows.push(cx.virtual_node_id(i as u32));
            cx.add_virtual_child(i as u32, n);
        }
        list.set_children(rows);
        cx.add_virtual_child(A11Y_LIST, list);
        cx.set_virtual_focus(match self.lead {
            Some(r) if r < self.items.len() => r as u32,
            _ => A11Y_LIST,
        });
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        use accesskit::Action as A;
        match (action, virtual_child) {
            (A::Click, Some(v)) if v <= A11Y_BUTTON && v > A11Y_BUTTON - 8 => {
                let i = (A11Y_BUTTON - v) as usize;
                if let Some(&t) = self.tools().get(i) {
                    self.press(cx, t);
                }
                true
            }
            (A::Click | A::Focus, Some(row)) if (row as usize) < self.items.len() => {
                cx.request_focus();
                self.select_one(cx, row as usize);
                true
            }
            (A::Focus, _) => {
                cx.request_focus();
                true
            }
            _ => false,
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests;
