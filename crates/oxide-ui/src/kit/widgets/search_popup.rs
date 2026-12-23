//! A tabbed search popup in the style of IntelliJ's New UI Search
//! Everywhere (D-081): tabs, a query field, and a virtualized list of
//! results in titled sections.
//!
//! It knows nothing about files or symbols. Its owner opens it with an
//! outbox, reads [`SearchEvent`]s from it (the query or tab changed, an
//! item was chosen, it closed) and answers with [`SearchPopup::set_results`]
//! whenever results arrive, on any later frame. Results carry the
//! generation of the query they answer; stale ones are dropped.
//!
//! Drawing: the list only shapes rows when results change; moving the
//! selection repaints two rows, scrolling blits (`scroll_rect`) and draws
//! the exposed rows.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use oxide_render::{Color, Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::event::WindowEvent;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

pub const WIDTH: f32 = 670.0;
pub const TABS_H: f32 = 34.0;
pub const FIELD_H: f32 = 38.0;
pub const ROW: f32 = 26.0;
pub const HEADER: f32 = 24.0;
/// Visible list height.
pub const LIST_H: f32 = 14.0 * ROW;
const PAD: f32 = 6.0;
const SHADOW: f32 = 18.0;

/// Which tab a search starts on (the window's ⇧⇧ / ⇧⌘O / ⌘O / ⌥⌘O / ⇧⌘A).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    All,
    Classes,
    Files,
    Symbols,
    Actions,
    /// The project's text (D-904).
    Text,
    /// Version control's commits, branches and tags (S23, IntelliJ's Git
    /// tab).
    Git,
}

impl SearchScope {
    pub const ALL: [SearchScope; 7] = [
        SearchScope::All,
        SearchScope::Classes,
        SearchScope::Files,
        SearchScope::Symbols,
        SearchScope::Actions,
        SearchScope::Text,
        SearchScope::Git,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SearchScope::All => "All",
            SearchScope::Classes => "Classes",
            SearchScope::Files => "Files",
            SearchScope::Symbols => "Symbols",
            SearchScope::Actions => "Actions",
            SearchScope::Text => "Text",
            SearchScope::Git => "Git",
        }
    }

    /// The popup's check box on this tab (D-904): what it widens the
    /// search to.
    pub fn widen_title(self) -> &'static str {
        match self {
            SearchScope::Actions => "Include disabled actions",
            // Nothing to widen.
            SearchScope::Git => "",
            _ => "Include non-project items",
        }
    }
}

/// One result.
#[derive(Clone, Debug, Default)]
pub struct SearchItem {
    /// The owner's id for it (reported back on accept).
    pub id: u64,
    pub title: String,
    /// Matched bytes of `title`, highlighted.
    pub matches: Vec<Range<usize>>,
    /// Shown muted after the title (a location, a container).
    pub detail: String,
    /// Shown muted at the right (a shortcut, a path).
    pub hint: String,
    /// A one-letter badge and its colour (a stand-in for file-type and
    /// symbol-kind icons).
    pub badge: Option<(char, Color)>,
    pub enabled: bool,
    /// If set, accepting the item dispatches this action through the
    /// responder chain (Find Action's behaviour).
    pub action: Option<Action>,
    /// The row's background (a file's colour by scope), under the
    /// selection.
    pub tint: Option<crate::theme::Paint>,
}

#[derive(Clone, Debug, Default)]
pub struct SearchSection {
    /// Shown as a header in the All tab; empty for none.
    pub title: String,
    pub items: Vec<SearchItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SearchEvent {
    /// Search again: the query or tab changed.
    Query {
        generation: u64,
        tab: usize,
        text: String,
        /// The check box: non-project items (disabled actions on the
        /// Actions tab) included.
        everywhere: bool,
    },
    /// An item was chosen (the popup has closed).
    Accept { tab: usize, id: u64 },
    /// Closed without a choice.
    Closed,
    /// The filter button (S23): the owner shows what can be filtered out,
    /// under `at` (window px).
    Filter { tab: usize, at: Rect },
    /// Open in Find Tool Window (S23): the results there; the popup has
    /// closed.
    ToFindWindow { tab: usize },
}

pub type SearchOutbox = Rc<RefCell<Vec<SearchEvent>>>;

/// Show the popup near the top of a `window_width`-wide window on tab
/// `tab`, take focus, remember `restore_focus`. Its first event is a
/// `Query` for the empty text.
pub fn open(
    tree: &mut WidgetTree,
    tabs: Vec<String>,
    tab: usize,
    outbox: SearchOutbox,
    window_width: f32,
    restore_focus: Option<WidgetId>,
) -> WidgetId {
    let x = ((window_width - WIDTH) / 2.0).max(0.0).round();
    // The check box's title per tab, where the tabs are the scopes'.
    let widen = tabs
        .iter()
        .map(|t| {
            SearchScope::ALL
                .iter()
                .find(|s| s.title() == t)
                .map_or_else(String::new, |s| s.widen_title().to_string())
        })
        .collect();
    let popup = SearchPopup::new(tabs, tab, outbox, restore_focus).with_widen_titles(widen);
    let id = tree.show_overlay(
        popup,
        Rect::new(x, 60.0, WIDTH, 0.0),
        OverlayOptions {
            placement: Placement::Below,
            gap: 0.0,
            takes_keys_first: false,
            dismiss_on_outside_click: true,
            window: Default::default(),
        },
    );
    tree.set_focus(Some(id));
    id
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Header(usize),
    Item(usize, usize),
}

/// Shaped text for a row, made when results change.
struct Shaped {
    title: Option<ShapedLine>,
    detail: Option<ShapedLine>,
    hint: Option<ShapedLine>,
    badge: Option<ShapedLine>,
}

pub struct SearchPopup {
    tabs: Vec<String>,
    tab: usize,
    input: TextInput,
    outbox: SearchOutbox,
    generation: u64,
    sections: Vec<SearchSection>,
    rows: Vec<Row>,
    /// Row y offsets within the list (headers are shorter than items).
    tops: Vec<f32>,
    /// Each row's text, shaped when it's first drawn (D-210).
    shaped: Vec<Option<Shaped>>,
    shaped_scale: f32,
    /// Index into `rows` (always an item when there are any).
    selected: Option<usize>,
    /// The user moved the selection since the query changed: keep it
    /// through result updates. Otherwise the best result stays selected
    /// as slower results arrive above it.
    user_selected: bool,
    /// List scroll offset (logical px, whole rows' worth of pixels).
    scroll: f32,
    /// Shown when there are no results.
    pub empty_text: String,
    restore_focus: Option<WidgetId>,
    bounds: Rect,
    tab_rects: Vec<Rect>,
    /// The check box at the tabs' right (D-904), and where it was drawn;
    /// its title per tab.
    everywhere: bool,
    everywhere_rect: Rect,
    /// Its buttons at the query field's right (S23): the filter (shown
    /// active while something's filtered out) and Open in Find Tool
    /// Window.
    pub filtered: bool,
    pub filterable: Vec<bool>,
    widen_titles: Vec<String>,
}

impl SearchPopup {
    pub fn new(
        tabs: Vec<String>,
        tab: usize,
        outbox: SearchOutbox,
        restore_focus: Option<WidgetId>,
    ) -> Self {
        let this = Self {
            tabs,
            tab,
            input: TextInput::default(),
            outbox,
            generation: 1,
            sections: Vec::new(),
            rows: Vec::new(),
            tops: Vec::new(),
            shaped: Vec::new(),
            shaped_scale: 0.0,
            selected: None,
            user_selected: false,
            scroll: 0.0,
            empty_text: String::new(),
            restore_focus,
            bounds: Rect::default(),
            tab_rects: Vec::new(),
            everywhere: false,
            everywhere_rect: Rect::default(),
            filtered: false,
            filterable: Vec::new(),
            widen_titles: Vec::new(),
        };
        this.send_query();
        this
    }

    pub fn query(&self) -> &str {
        &self.input.text
    }

    pub fn tab(&self) -> usize {
        self.tab
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The check box's titles, a tab each (none: no check box).
    pub fn with_widen_titles(mut self, titles: Vec<String>) -> Self {
        self.widen_titles = titles;
        self
    }

    /// Whether the check box is ticked.
    pub fn everywhere(&self) -> bool {
        self.everywhere
    }

    /// Tick or untick the check box (a click): search again.
    fn toggle_everywhere(&mut self, cx: &mut EventCx) {
        let r = self.flip_everywhere();
        cx.set_needs_display_in(r);
        cx.accessibility_changed();
    }

    /// Tick or untick the check box and search again (its shortcut pressed
    /// again, as IntelliJ's ⌘O twice): the rect to repaint.
    pub fn flip_everywhere(&mut self) -> Rect {
        self.everywhere = !self.everywhere;
        self.generation += 1;
        self.user_selected = false;
        self.send_query();
        self.tabs_rect()
    }

    /// Titles of the selectable items, in order (for tests).
    pub fn item_titles(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter_map(|r| match *r {
                Row::Item(s, i) => Some(self.sections[s].items[i].title.as_str()),
                Row::Header(_) => None,
            })
            .collect()
    }

    /// The selected item's title (for tests).
    pub fn selected_title(&self) -> Option<&str> {
        match self.rows.get(self.selected?)? {
            Row::Item(s, i) => Some(&self.sections[*s].items[*i].title),
            Row::Header(_) => None,
        }
    }

    fn send_query(&self) {
        self.outbox.borrow_mut().push(SearchEvent::Query {
            generation: self.generation,
            tab: self.tab,
            text: self.input.text.clone(),
            everywhere: self.everywhere,
        });
    }

    /// Results for `generation` (older ones are ignored). Keeps the
    /// selected item if it's still there, else selects the first. Returns
    /// the rect to repaint (the list), or `None` if stale.
    pub fn set_results(&mut self, generation: u64, sections: Vec<SearchSection>) -> Option<Rect> {
        if generation != self.generation {
            return None;
        }
        let keep = self
            .selected
            .filter(|_| self.user_selected)
            .and_then(|r| self.rows.get(r))
            .and_then(|r| match *r {
                Row::Item(s, i) => Some(self.sections[s].items[i].id),
                Row::Header(_) => None,
            });
        let titled = self.tab == 0;
        self.rows.clear();
        self.tops.clear();
        let mut y = 0.0;
        for (s, section) in sections.iter().enumerate() {
            if section.items.is_empty() {
                continue;
            }
            if titled && !section.title.is_empty() {
                self.rows.push(Row::Header(s));
                self.tops.push(y);
                y += HEADER;
            }
            for i in 0..section.items.len() {
                self.rows.push(Row::Item(s, i));
                self.tops.push(y);
                y += ROW;
            }
        }
        self.sections = sections;
        self.shaped.clear();
        self.selected = keep
            .and_then(|id| {
                self.rows.iter().position(|r| match *r {
                    Row::Item(s, i) => self.sections[s].items[i].id == id,
                    Row::Header(_) => false,
                })
            })
            .or_else(|| self.rows.iter().position(|r| matches!(r, Row::Item(..))));
        if keep.is_none() {
            self.scroll = 0.0;
        }
        self.scroll = self.scroll.min(self.max_scroll());
        Some(self.list_rect())
    }

    fn content_h(&self) -> f32 {
        match self.rows.last() {
            Some(Row::Header(_)) => self.tops.last().unwrap() + HEADER,
            Some(Row::Item(..)) => self.tops.last().unwrap() + ROW,
            None => 0.0,
        }
    }

    fn max_scroll(&self) -> f32 {
        (self.content_h() - LIST_H).max(0.0)
    }

    /// The scrolling list. Inset from the sides so blits never carry the
    /// panel's rounded corners and border along.
    fn list_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x + 4.0, b.y + TABS_H + FIELD_H, b.w - 8.0, LIST_H)
    }

    /// The field's buttons (S23): the filter (where this tab can be
    /// filtered), then Open in Find Tool Window.
    fn filter_rect(&self) -> Option<Rect> {
        if !self.filterable.get(self.tab).copied().unwrap_or(false) {
            return None;
        }
        let f = self.field_rect();
        Some(Rect::new(
            f.x + f.w - 58.0,
            f.y + (f.h - 24.0) / 2.0,
            24.0,
            24.0,
        ))
    }

    fn find_window_rect(&self) -> Rect {
        let f = self.field_rect();
        Rect::new(f.x + f.w - 32.0, f.y + (f.h - 24.0) / 2.0, 24.0, 24.0)
    }

    fn field_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y + TABS_H, b.w, FIELD_H)
    }

    fn tabs_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y, b.w, TABS_H)
    }

    fn row_h(&self, row: usize) -> f32 {
        match self.rows[row] {
            Row::Header(_) => HEADER,
            Row::Item(..) => ROW,
        }
    }

    fn row_rect(&self, row: usize) -> Rect {
        let l = self.list_rect();
        Rect::new(
            l.x + PAD - 4.0,
            l.y + self.tops[row] - self.scroll,
            l.w - 2.0 * PAD + 8.0,
            self.row_h(row),
        )
    }

    /// Rows at least partly inside the list.
    fn visible(&self) -> Range<usize> {
        let first = self.tops.partition_point(|&t| t + ROW <= self.scroll);
        let last = self.tops.partition_point(|&t| t < self.scroll + LIST_H);
        first..last
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        self.user_selected = true;
        if Some(row) == self.selected {
            return;
        }
        let old = self.selected.replace(row);
        // Scroll so the row is fully visible (whole pixels: rows are).
        let (top, h) = (self.tops[row], self.row_h(row));
        // Keep a section's header in view above its first item.
        let top = if row > 0 && matches!(self.rows[row - 1], Row::Header(_)) {
            self.tops[row - 1]
        } else {
            top
        };
        let target = if top < self.scroll {
            top
        } else if self.tops[row] + h > self.scroll + LIST_H {
            self.tops[row] + h - LIST_H
        } else {
            self.scroll
        };
        if target != self.scroll {
            let dy = self.scroll - target;
            self.scroll = target;
            cx.scroll_rect(self.list_rect(), 0.0, dy);
        }
        if let Some(o) = old {
            cx.set_needs_display_in(self.row_rect(o).intersect(&self.list_rect()));
        }
        cx.set_needs_display_in(self.row_rect(row).intersect(&self.list_rect()));
        cx.accessibility_changed();
    }

    /// The next item from `row` in direction `dir` (wrapping).
    fn step(&self, dir: isize) -> Option<usize> {
        let items: Vec<usize> = (0..self.rows.len())
            .filter(|&r| matches!(self.rows[r], Row::Item(..)))
            .collect();
        if items.is_empty() {
            return None;
        }
        let at = self
            .selected
            .and_then(|s| items.iter().position(|&r| r == s))
            .unwrap_or(0) as isize;
        let n = items.len() as isize;
        Some(items[((at + dir) % n + n) as usize % items.len()])
    }

    fn page(&self, down: bool) -> Option<usize> {
        let items: Vec<usize> = (0..self.rows.len())
            .filter(|&r| matches!(self.rows[r], Row::Item(..)))
            .collect();
        let at = items.iter().position(|&r| Some(r) == self.selected)?;
        let per_page = (LIST_H / ROW) as usize - 1;
        let to = if down {
            (at + per_page).min(items.len() - 1)
        } else {
            at.saturating_sub(per_page)
        };
        Some(items[to])
    }

    fn close(&mut self, cx: &mut EventCx) {
        cx.close_overlay(cx.id());
        if let Some(f) = self.restore_focus {
            cx.focus(f);
        }
    }

    fn accept(&mut self, cx: &mut EventCx) {
        let Some(Row::Item(s, i)) = self.selected.and_then(|r| self.rows.get(r)).copied() else {
            return;
        };
        let item = &self.sections[s].items[i];
        if !item.enabled {
            return;
        }
        let (id, action) = (item.id, item.action.clone());
        self.outbox
            .borrow_mut()
            .push(SearchEvent::Accept { tab: self.tab, id });
        self.close(cx);
        if let Some(a) = action {
            cx.dispatch_action(a);
        }
    }

    /// Show tab `tab` as the one searched, without asking again (S23: a
    /// `/files` prefix typed). Returns what to repaint.
    pub fn show_tab(&mut self, tab: usize) -> Rect {
        if tab == self.tab || tab >= self.tabs.len() {
            return Rect::default();
        }
        self.tab = tab;
        self.tabs_rect()
    }

    fn set_tab(&mut self, cx: &mut EventCx, tab: usize) {
        if tab == self.tab || tab >= self.tabs.len() {
            return;
        }
        self.tab = tab;
        self.requery(cx);
        cx.set_needs_display_in(self.tabs_rect());
        cx.set_needs_display_in(self.field_rect());
    }

    /// The query or tab changed: ask again. The old results stay on screen
    /// until new ones arrive (no flicker while typing).
    fn requery(&mut self, cx: &mut EventCx) {
        self.generation += 1;
        self.user_selected = false;
        self.send_query();
        cx.accessibility_changed();
    }

    fn edited(&mut self, cx: &mut EventCx, result: InputResult) -> bool {
        if result == InputResult::Ignored {
            return false;
        }
        if result == InputResult::Edited {
            self.requery(cx);
        }
        cx.set_needs_display_in(self.field_rect());
        true
    }

    /// Shape the rows in view that aren't yet: only those, since a list
    /// can hold thousands (shaping them all took 8-13 ms a change).
    fn shape_rows(&mut self, cx: &mut DrawCx) {
        let s = cx.scale;
        if self.shaped_scale != s || self.shaped.len() != self.rows.len() {
            self.shaped.clear();
            self.shaped.resize_with(self.rows.len(), || None);
            self.shaped_scale = s;
        }
        let style = ui_style(theme::UI_FONT_SIZE);
        let small = ui_style(11.0);
        for row in self.visible() {
            if self.shaped[row].is_some() {
                continue;
            }
            let shaped = match self.rows[row] {
                Row::Header(sec) => Shaped {
                    title: Some(cx.text.shape_line(
                        &self.sections[sec].title,
                        &[],
                        theme::TEXT_MUTED.get(),
                        &small,
                        s,
                    )),
                    detail: None,
                    hint: None,
                    badge: None,
                },
                Row::Item(sec, i) => {
                    let it = &self.sections[sec].items[i];
                    let color = if it.enabled {
                        theme::TEXT
                    } else {
                        theme::TEXT_MUTED
                    };
                    let spans: Vec<(Range<usize>, Color)> = it
                        .matches
                        .iter()
                        .map(|r| (r.clone(), theme::syntax_fg("function")))
                        .collect();
                    let muted = |t: &str, cx: &mut DrawCx| {
                        (!t.is_empty()).then(|| {
                            cx.text
                                .shape_line(t, &[], theme::TEXT_MUTED.get(), &style, s)
                        })
                    };
                    Shaped {
                        title: Some(
                            cx.text
                                .shape_line(&it.title, &spans, color.get(), &style, s),
                        ),
                        detail: muted(&it.detail, cx),
                        hint: muted(&it.hint, cx),
                        badge: it.badge.map(|(c, _)| {
                            cx.text
                                .shape_line(&c.to_string(), &[], theme::BG.get(), &small, s)
                        }),
                    }
                }
            };
            self.shaped[row] = Some(shaped);
        }
    }

    fn row_at(&self, y: f32) -> Option<usize> {
        let l = self.list_rect();
        if y < l.y || y >= l.y + l.h {
            return None;
        }
        let at = y - l.y + self.scroll;
        let r = self.tops.partition_point(|&t| t <= at).checked_sub(1)?;
        matches!(self.rows[r], Row::Item(..)).then_some(r)
    }
}

impl Widget for SearchPopup {
    /// The I-beam over its field, but for the buttons in it.
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let inside =
            |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        (inside(self.field_rect())
            && !inside(self.find_window_rect())
            && !self.filter_rect().is_some_and(inside))
        .then_some(winit::window::CursorIcon::Text)
    }

    /// The field's buttons (S23).
    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let inside =
            |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        if self.filter_rect().is_some_and(inside) {
            return Some("Filter".into());
        }
        inside(self.find_window_rect()).then(|| "Open in Find Tool Window".into())
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::length(WIDTH),
                height: Dimension::length(TABS_H + FIELD_H + LIST_H + PAD),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (WIDTH, TABS_H + FIELD_H + LIST_H + PAD)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(
                Rect::new(b.x, b.y + 4.0, b.w, b.h),
                theme::SHADOW_STRONG.get(),
            )
            .rounded(10.0)
            .blur(SHADOW * 0.7),
        );
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(10.0)
                .border(1.0, theme::MENU_BORDER.get()),
        );

        // Tabs.
        let style = ui_style(theme::UI_FONT_SIZE);
        self.tab_rects.clear();
        let mut x = b.x + 12.0;
        for (i, t) in self.tabs.iter().enumerate() {
            let color = if i == self.tab {
                theme::TEXT
            } else {
                theme::TEXT_MUTED
            };
            let label = cx.text.shape_line(t, &[], color.get(), &style, s);
            let w = label.width / s + 20.0;
            let r = Rect::new(x, b.y + 4.0, w, TABS_H - 4.0);
            if i == self.tab {
                cx.scene.quad(Quad::fill(
                    Rect::new(r.x + 4.0, b.y + TABS_H - 3.0, w - 8.0, 2.0),
                    theme::SELECTION.get(),
                ));
            }
            let y = r.y + (r.h - label.height / s) / 2.0 - 1.0;
            cx.text.paint_line(cx.scene, &label, (r.x + 10.0, y));
            self.tab_rects.push(r);
            x += w;
        }
        // The check box, at the right (D-904).
        self.everywhere_rect = Rect::default();
        if let Some(title) = self.widen_titles.get(self.tab).filter(|t| !t.is_empty()) {
            let small = ui_style(12.0);
            let label = cx
                .text
                .shape_line(title, &[], theme::TEXT_MUTED.get(), &small, s);
            let w = 16.0 + 6.0 + label.width / s;
            let right = b.x + b.w - 14.0;
            let r = Rect::new(right - w, b.y + 4.0, w, TABS_H - 4.0);
            if r.x > x {
                let bx = Rect::new(r.x, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0);
                if self.everywhere {
                    cx.scene
                        .quad(Quad::fill(bx, theme::CHECKED.get()).rounded(3.0));
                    let mark = cx
                        .text
                        .shape_line("✓", &[], theme::TEXT_ON_ACCENT.get(), &small, s);
                    cx.text.paint_line(
                        cx.scene,
                        &mark,
                        (
                            bx.x + (14.0 - mark.width / s) / 2.0,
                            bx.y + (14.0 - mark.height / s) / 2.0,
                        ),
                    );
                } else {
                    cx.scene.quad(
                        Quad::fill(bx, theme::CHECKBOX.get())
                            .rounded(3.0)
                            .border(1.0, theme::CHECKBOX_BORDER.get()),
                    );
                }
                let y = r.y + (r.h - label.height / s) / 2.0 - 1.0;
                cx.text.paint_line(cx.scene, &label, (bx.x + 20.0, y));
                self.everywhere_rect = r;
            }
        }
        cx.scene.quad(Quad::fill(
            Rect::new(b.x + 1.0, b.y + TABS_H - 1.0, b.w - 2.0, 1.0),
            theme::MENU_BORDER.get(),
        ));

        // The field's buttons (S23).
        {
            let icon_at = |r: Rect| (((r.x + 4.0) * s).round() / s, ((r.y + 4.0) * s).round() / s);
            if let Some(r) = self.filter_rect() {
                if self.filtered {
                    cx.scene
                        .quad(Quad::fill(r, theme::HOVER.get()).rounded(4.0));
                }
                cx.text.paint_icon(
                    cx.scene,
                    crate::icons::general_filter(),
                    icon_at(r),
                    16.0,
                    1.0,
                );
            }
            let r = self.find_window_rect();
            cx.text.paint_icon(
                cx.scene,
                crate::icons::tool_window_find(),
                icon_at(r),
                16.0,
                1.0,
            );
        }
        // Query field.
        let field = self.field_rect();
        let qstyle = ui_style(14.0);
        let ty = field.y + 10.0;
        if self.input.text.is_empty() && self.input.preedit.is_none() {
            let hint = format!("Search {}", self.tabs[self.tab].to_lowercase());
            let hint = if self.tab == 0 {
                "Search everywhere".to_string()
            } else {
                hint
            };
            let h = cx
                .text
                .shape_line(&hint, &[], theme::TEXT_MUTED.get(), &qstyle, s);
            cx.text.paint_line(cx.scene, &h, (field.x + 14.0, ty));
            self.input.caret_rect = Rect::new(field.x + 14.0, ty + 2.0, 1.5, 16.0);
            cx.scene
                .quad(Quad::fill(self.input.caret_rect, theme::CARET.get()));
        } else {
            self.input.paint(
                cx.scene,
                cx.text,
                s,
                (field.x + 14.0, ty),
                &qstyle,
                theme::TEXT.get(),
            );
        }
        cx.scene.quad(Quad::fill(
            Rect::new(b.x + 1.0, field.y + FIELD_H - 1.0, b.w - 2.0, 1.0),
            theme::MENU_BORDER.get(),
        ));

        // Results.
        let list = self.list_rect();
        cx.scene.push_clip(list);
        if self.rows.is_empty() {
            let t = if self.empty_text.is_empty() {
                "Nothing found"
            } else {
                &self.empty_text
            };
            let l = cx
                .text
                .shape_line(t, &[], theme::TEXT_MUTED.get(), &style, s);
            cx.text
                .paint_line(cx.scene, &l, (list.x + 16.0, list.y + 6.0));
        }
        self.shape_rows(cx);
        for row in self.visible() {
            let r = self.row_rect(row);
            let Some(sh) = &self.shaped[row] else {
                continue;
            };
            match self.rows[row] {
                Row::Header(_) => {
                    if let Some(t) = &sh.title {
                        let y = r.y + (HEADER - t.height / s) / 2.0 + 1.0;
                        cx.text.paint_line(cx.scene, t, (r.x + 10.0, y));
                        let lx = r.x + 18.0 + t.width / s;
                        cx.scene.quad(Quad::fill(
                            Rect::new(lx, r.y + HEADER / 2.0 + 1.0, r.x + r.w - 10.0 - lx, 1.0),
                            theme::MENU_BORDER.get(),
                        ));
                    }
                }
                Row::Item(sec, i) => {
                    let selected = Some(row) == self.selected;
                    if let Some(t) = self.sections[sec].items[i].tint {
                        cx.scene.quad(Quad::fill(r, t.get()).rounded(4.0));
                    }
                    if selected {
                        cx.scene
                            .quad(Quad::fill(r, theme::SELECTION.get()).rounded(4.0));
                    }
                    // Muted text is too dim on the selection: lighter there.
                    let lit;
                    let sh = if selected {
                        let it = &self.sections[sec].items[i];
                        let light = |t: &str, cx: &mut DrawCx| {
                            (!t.is_empty()).then(|| {
                                cx.text.shape_line(
                                    t,
                                    &[],
                                    theme::TEXT.get(),
                                    &ui_style(theme::UI_FONT_SIZE),
                                    s,
                                )
                            })
                        };
                        lit = Shaped {
                            title: sh.title.clone(),
                            detail: light(&it.detail, cx),
                            hint: light(&it.hint, cx),
                            badge: sh.badge.clone(),
                        };
                        &lit
                    } else {
                        sh
                    };
                    let mut x = r.x + 10.0;
                    if let (Some((_, color)), Some(letter)) =
                        (self.sections[sec].items[i].badge, &sh.badge)
                    {
                        let br = Rect::new(x, r.y + (ROW - 16.0) / 2.0, 16.0, 16.0);
                        cx.scene.quad(Quad::fill(br, color).rounded(3.0));
                        let lx = br.x + (16.0 - letter.width / s) / 2.0;
                        let ly = br.y + (16.0 - letter.height / s) / 2.0;
                        cx.text.paint_line(cx.scene, letter, (lx, ly));
                        x += 24.0;
                    }
                    // The title always shows; the hint (right-aligned) gets
                    // what's left after it, cut from the left so a path's
                    // end (file and line) stays; the detail gets the gap.
                    let right = r.x + r.w - 10.0;
                    if let Some(t) = &sh.title {
                        let y = r.y + (ROW - t.height / s) / 2.0;
                        cx.text.paint_line(cx.scene, t, (x, y));
                        x += t.width / s + 8.0;
                    }
                    let hint_x = sh.hint.as_ref().map_or(right, |h| {
                        let at = (right - h.width / s).max(x + 16.0);
                        let y = r.y + (ROW - h.height / s) / 2.0;
                        cx.scene
                            .push_clip(Rect::new(at, r.y, (right - at).max(0.0), r.h));
                        cx.text.paint_line(cx.scene, h, (right - h.width / s, y));
                        cx.scene.pop_clip();
                        at
                    });
                    if let Some(d) = &sh.detail {
                        let end = hint_x - 16.0;
                        if end > x {
                            cx.scene.push_clip(Rect::new(x, r.y, end - x, r.h));
                            let y = r.y + (ROW - d.height / s) / 2.0;
                            cx.text.paint_line(cx.scene, d, (x, y));
                            cx.scene.pop_clip();
                        }
                    }
                }
            }
        }
        cx.scene.pop_clip();
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        match event {
            Event::KeyDown(key) => {
                let m = cx.modifiers();
                if m.super_key() || m.control_key() {
                    return false;
                }
                let we = WindowEvent::KeyboardInput {
                    device_id: winit::event::DeviceId::dummy(),
                    event: key.clone(),
                    is_synthetic: false,
                };
                let r = self.input.handle(&we);
                self.edited(cx, r)
            }
            Event::Ime(ime) => {
                let r = self.input.handle(&WindowEvent::Ime(ime.clone()));
                self.edited(cx, r)
            }
            Event::MouseDown { pos, .. } => {
                let inside = |r: Rect| {
                    pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
                };
                // The field's buttons (S23).
                if let Some(r) = self.filter_rect().filter(|r| inside(*r)) {
                    self.outbox.borrow_mut().push(SearchEvent::Filter {
                        tab: self.tab,
                        at: r,
                    });
                    cx.set_needs_display_in(r);
                    return true;
                }
                if inside(self.find_window_rect()) {
                    self.outbox
                        .borrow_mut()
                        .push(SearchEvent::ToFindWindow { tab: self.tab });
                    self.close(cx);
                    return true;
                }
                let e = self.everywhere_rect;
                if let Some(t) = self.tab_rects.iter().position(|r| {
                    pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
                }) {
                    self.set_tab(cx, t);
                } else if e.w > 0.0
                    && pos.0 >= e.x
                    && pos.0 < e.x + e.w
                    && pos.1 >= e.y
                    && pos.1 < e.y + e.h
                {
                    self.toggle_everywhere(cx);
                } else if let Some(row) = self.row_at(pos.1) {
                    self.select(cx, row);
                    self.accept(cx);
                }
                true
            }
            Event::Scroll { dy, .. } => {
                // Whole rows, so blits stay on device pixels.
                let rows = (dy / ROW).round();
                let step = if rows == 0.0 { dy.signum() } else { rows };
                let target = (self.scroll + step * ROW).clamp(0.0, self.max_scroll());
                if target != self.scroll {
                    let d = self.scroll - target;
                    self.scroll = target;
                    cx.scroll_rect(self.list_rect(), 0.0, d);
                    cx.accessibility_changed();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        self.bounds = cx.bounds();
        let a = action;
        if *a == actions::MOVE_DOWN {
            if let Some(r) = self.step(1) {
                self.select(cx, r);
            }
        } else if *a == actions::MOVE_UP {
            if let Some(r) = self.step(-1) {
                self.select(cx, r);
            }
        } else if *a == actions::PAGE_DOWN || *a == actions::PAGE_UP {
            if let Some(r) = self.page(*a == actions::PAGE_DOWN) {
                self.select(cx, r);
            }
        } else if *a == actions::INSERT_TAB {
            self.set_tab(cx, (self.tab + 1) % self.tabs.len());
        } else if *a == actions::INSERT_BACKTAB {
            self.set_tab(cx, (self.tab + self.tabs.len() - 1) % self.tabs.len());
        } else if *a == actions::INSERT_NEWLINE && cx.modifiers().alt_key() {
            // ⌥⏎ on an action (S19, IntelliJ's): record a shortcut for it.
            if let Some(Row::Item(s, i)) = self.selected.and_then(|r| self.rows.get(r)).copied()
                && let Some(action) = self.sections[s].items[i].action.clone()
            {
                self.outbox.borrow_mut().push(SearchEvent::Closed);
                self.close(cx);
                cx.dispatch_action(Action(
                    format!("ide.assignShortcut:{}", action.as_str()).into(),
                ));
            }
        } else if *a == actions::INSERT_NEWLINE {
            self.accept(cx);
        } else if *a == actions::CANCEL {
            self.outbox.borrow_mut().push(SearchEvent::Closed);
            self.close(cx);
        } else {
            let r = self.input.perform(a);
            return self.edited(cx, r);
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::PAGE_DOWN,
            actions::PAGE_UP,
            actions::INSERT_TAB,
            actions::INSERT_BACKTAB,
            actions::INSERT_NEWLINE,
            actions::CANCEL,
        ]
        .contains(action)
            || TextInput::validates(action)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        Some(self.input.caret_rect)
    }

    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        SHADOW + 6.0
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        self.bounds = cx.bounds;
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label("Search Everywhere");
        let mut tabs = accesskit::Node::new(accesskit::Role::TabList);
        tabs.set_label(self.tabs[self.tab].clone());
        cx.add_virtual_child(u32::MAX - 1, tabs);
        let mut field = accesskit::Node::new(accesskit::Role::SearchInput);
        field.set_label(format!("Search {}", self.tabs[self.tab]));
        field.set_value(self.input.display().0);
        cx.add_virtual_child(u32::MAX, field);
        for row in self.visible() {
            let Row::Item(s, i) = self.rows[row] else {
                continue;
            };
            let it = &self.sections[s].items[i];
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            n.set_label(
                format!("{} {} {}", it.title, it.detail, it.hint)
                    .trim()
                    .to_string(),
            );
            n.set_selected(Some(row) == self.selected);
            if !it.enabled {
                n.set_disabled();
            }
            n.set_bounds(cx.rect(self.row_rect(row).intersect(&self.list_rect())));
            cx.add_virtual_child(row as u32, n);
        }
        cx.set_virtual_focus(u32::MAX);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::Ime;

    fn item(id: u64, title: &str) -> SearchItem {
        SearchItem {
            id,
            title: title.into(),
            enabled: true,
            ..Default::default()
        }
    }

    fn setup() -> (WidgetTree, WidgetId, SearchOutbox) {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let outbox: SearchOutbox = Rc::default();
        let tabs = SearchScope::ALL
            .iter()
            .map(|s| s.title().to_string())
            .collect();
        let id = open(&mut tree, tabs, 0, outbox.clone(), 1200.0, None);
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        (tree, id, outbox)
    }

    fn results(gen_: u64) -> Vec<SearchSection> {
        vec![
            SearchSection {
                title: "Files".into(),
                items: (0..3).map(|i| item(i, &format!("file{i}.rs"))).collect(),
            },
            SearchSection {
                title: "Symbols".into(),
                items: (10..40)
                    .map(|i| item(i + gen_ * 100, &format!("sym{i}")))
                    .collect(),
            },
        ]
    }

    #[test]
    fn asks_on_open_typing_and_tab_changes() {
        let (mut tree, id, outbox) = setup();
        assert_eq!(
            outbox.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![SearchEvent::Query {
                generation: 1,
                tab: 0,
                text: String::new(),
                everywhere: false,
            }]
        );
        tree.key_event(&Event::Ime(Ime::Commit("ma".into())));
        tree.perform_action(&actions::INSERT_TAB);
        let events: Vec<_> = outbox.borrow_mut().drain(..).collect();
        assert_eq!(
            events.last(),
            Some(&SearchEvent::Query {
                generation: 3,
                tab: 1,
                text: "ma".into(),
                everywhere: false,
            })
        );
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        assert_eq!((p.tab(), p.generation()), (1, 3));
        // The check box (D-904): flipped, it asks again with it.
        let p = tree.get_mut::<SearchPopup>(id).unwrap();
        p.flip_everywhere();
        assert!(p.everywhere());
        assert_eq!(
            outbox.borrow_mut().drain(..).next_back(),
            Some(SearchEvent::Query {
                generation: 4,
                tab: 1,
                text: "ma".into(),
                everywhere: true,
            })
        );
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        // Results for an older query are dropped.
        assert!(p.set_results(3, results(3)).is_none());
        assert!(p.item_titles().is_empty());
    }

    #[test]
    fn arrows_skip_headers_wrap_and_scroll() {
        let (mut tree, id, _) = setup();
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        p.set_results(1, results(1)).unwrap();
        assert_eq!(p.selected_title(), Some("file0.rs"));
        for _ in 0..3 {
            tree.perform_action(&actions::MOVE_DOWN);
        }
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        assert_eq!(p.selected_title(), Some("sym10"), "skipped the header");
        tree.perform_action(&actions::MOVE_UP);
        tree.perform_action(&actions::MOVE_UP);
        tree.perform_action(&actions::MOVE_UP);
        tree.perform_action(&actions::MOVE_UP);
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        assert_eq!(p.selected_title(), Some("sym39"), "wrapped to the last");
        assert_eq!(p.scroll, p.max_scroll(), "scrolled to show it");
        assert_eq!(p.scroll % 1.0, 0.0);
    }

    #[test]
    fn the_best_result_stays_selected_until_the_user_moves() {
        let (mut tree, id, _) = setup();
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        // Fast results first, slower ones arriving above them.
        p.set_results(1, results(1)[1..].to_vec()).unwrap();
        p.set_results(1, results(1)).unwrap();
        assert_eq!(p.selected_title(), Some("file0.rs"));
    }

    #[test]
    fn new_results_keep_the_selected_item() {
        let (mut tree, id, _) = setup();
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        p.set_results(1, results(1)).unwrap();
        tree.perform_action(&actions::MOVE_DOWN);
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        // More results for the same query (a slower contributor).
        let mut more = results(1);
        more.insert(
            0,
            SearchSection {
                title: "Classes".into(),
                items: vec![item(99, "Todo")],
            },
        );
        p.set_results(1, more).unwrap();
        assert_eq!(p.selected_title(), Some("file1.rs"));
    }

    #[test]
    fn enter_accepts_and_escape_closes() {
        let (mut tree, id, outbox) = setup();
        let p = tree.get_mut_quiet::<SearchPopup>(id).unwrap();
        let mut r = results(1);
        r[0].items[0].action = Some(actions::SAVE_ALL);
        p.set_results(1, r).unwrap();
        outbox.borrow_mut().clear();
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(
            outbox.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![SearchEvent::Accept { tab: 0, id: 0 }]
        );
        assert!(tree.overlays().is_empty());
        assert_eq!(tree.take_pending_actions(), vec![actions::SAVE_ALL]);

        let (mut tree, _, outbox) = setup();
        outbox.borrow_mut().clear();
        tree.perform_action(&actions::CANCEL);
        assert!(tree.overlays().is_empty());
        assert_eq!(outbox.borrow().as_slice(), &[SearchEvent::Closed]);
    }
}
