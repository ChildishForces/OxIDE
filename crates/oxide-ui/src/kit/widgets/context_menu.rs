//! A context menu (D-231), as IntelliJ's popup menus: rows with an icon
//! column, a title and right-aligned keys, separators, disabled rows, and
//! submenus that open beside their row on hover (or →). The mouse or the
//! arrow keys move the highlight; a click or Enter chooses a row, which
//! sets the shared `chosen` cell to its `id` for the owner, who closes the
//! menu. Escape (or ← in a submenu) closes just that menu. Submenus are
//! overlays the menu opens itself, owned by it (`show_overlay_from`), so a
//! click in one doesn't dismiss the menu, and closing the menu closes them.
//!
//! `searchable(placeholder)` (D-426) puts a search line at the top, as
//! IntelliJ's New menu ("Search file type"): typing filters the rows to
//! those whose title has it (any case), the first lit; Backspace takes a
//! character back.
//!
//! `heading(text)` (D-1150) puts a muted title over the rows (and over
//! the search line), as GitHub's "Apply labels to this pull request"; a
//! row's `mark` is a second icon before its title (a label's colour); and
//! `ticking(icon)` ticks and unticks rows as they're chosen, the menu
//! staying open for its owner to read each choice.
//!
//! `footer(text)` (D-436) puts a muted hint under the rows, as IntelliJ's
//! "Press ⌫ to clear the filter"; `on_delete(id)` makes ⌫ or ⌦ choose
//! `id`, as if a row had been.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use oxide_render::{Icon, Quad, Rect, ShapedLine};
use taffy::Style;
use winit::event::MouseButton;

use crate::kit::widgets::basic::ui_style;
use crate::kit::widgets::popup::draw_popup;
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, actions,
};
use crate::theme;

const PAD_Y: f32 = 6.0;
const ROW_H: f32 = 24.0;
const SEP_H: f32 = 9.0;
const ICON: f32 = 16.0;
const ICON_X: f32 = 12.0;
const TEXT_X: f32 = 36.0;
const KEYS_GAP: f32 = 40.0;
const PAD_RIGHT: f32 = 14.0;
const MIN_W: f32 = 220.0;
/// The highlight's inset from the menu's sides.
const INSET: f32 = 6.0;
const FONT: f32 = 13.0;
/// A searchable menu's search line, above its rows.
const SEARCH_H: f32 = 32.0;
const HIGHLIGHT: crate::theme::Token = theme::TREE_SELECTION;
/// A heading's height (D-1150).
const HEADING_H: f32 = 30.0;
/// A row's mark before its title, and the gap after it.
const MARK_W: f32 = ICON + 6.0;
/// A footer's height and font size (D-436).
const FOOTER_H: f32 = 28.0;
const FOOTER_FONT: f32 = 12.0;

/// A row or a separator.
#[derive(Clone)]
pub enum MenuEntry {
    Item(MenuRow),
    Separator,
}

/// A menu row: what it says and does.
#[derive(Clone, Default)]
pub struct MenuRow {
    pub title: String,
    pub icon: Option<Icon>,
    /// Its shortcut, as shown (`⌘W`).
    pub keys: String,
    pub enabled: bool,
    /// What the owner gets when it's chosen.
    pub id: usize,
    /// Rows of its submenu, if it has one (then it has no `id` of its own).
    pub submenu: Vec<MenuEntry>,
    /// Destructive (Delete): its title red (D-317).
    pub danger: bool,
    /// An icon before its title (a label's colour, D-1150).
    pub mark: Option<Icon>,
}

impl MenuRow {
    pub fn new(title: impl Into<String>, id: usize) -> Self {
        Self {
            title: crate::i18n::tr_owned(title.into()),
            enabled: true,
            id,
            ..Default::default()
        }
    }

    pub fn icon(mut self, icon: &Icon) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    pub fn keys(mut self, keys: impl Into<String>) -> Self {
        self.keys = keys.into();
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// An icon before its title, after the icon column (a label's
    /// colour; D-1150).
    pub fn mark(mut self, icon: Icon) -> Self {
        self.mark = Some(icon);
        self
    }

    /// Destructive: its title red (OpenIDEA's `--danger`, D-317).
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// A row opening a submenu.
    pub fn submenu(title: impl Into<String>, rows: Vec<MenuEntry>) -> Self {
        Self {
            title: title.into(),
            enabled: true,
            submenu: rows,
            ..Default::default()
        }
    }
}

impl From<MenuRow> for MenuEntry {
    fn from(r: MenuRow) -> Self {
        MenuEntry::Item(r)
    }
}

/// A heading's text: small and bold.
fn heading_style() -> oxide_render::TextStyle {
    let mut st = ui_style(12.0);
    st.weight = 600.0;
    st
}

/// A row's title and keys, shaped.
type ShapedRow = (ShapedLine, ShapedLine);

/// A searchable menu's search line (D-426).
struct Search {
    placeholder: String,
    query: String,
    /// Every row, unfiltered (`entries` is what the query leaves).
    all: Vec<MenuEntry>,
    /// The query, or the placeholder, shaped at a scale.
    shaped: Option<(f32, String, ShapedLine)>,
}

pub struct ContextMenu {
    entries: Vec<MenuEntry>,
    search: Option<Search>,
    hover: Option<usize>,
    chosen: Rc<Cell<Option<usize>>>,
    /// The submenu open: its row and overlay.
    sub: Option<(usize, WidgetId)>,
    /// Each row's title and keys, shaped at a scale.
    shaped: Option<(f32, Vec<Option<ShapedRow>>)>,
    bounds: Rect,
    /// Not a submenu (← doesn't close it).
    root: bool,
    /// A hint under the rows (D-436), shaped at a scale.
    footer: Option<(String, Option<(f32, ShapedLine)>)>,
    /// What ⌫ or ⌦ chooses (D-436).
    delete_id: Option<usize>,
    /// A title over the rows (D-1150), shaped at a scale.
    heading: Option<(String, Option<(f32, ShapedLine)>)>,
    /// Rows tick as they're chosen, with this (D-1150).
    tick: Option<Icon>,
}

impl ContextMenu {
    /// A menu whose choice lands in `chosen` (the row's `id`).
    pub fn new(entries: Vec<MenuEntry>, chosen: Rc<Cell<Option<usize>>>) -> Self {
        Self {
            entries,
            search: None,
            hover: None,
            chosen,
            sub: None,
            shaped: None,
            bounds: Rect::default(),
            root: true,
            footer: None,
            delete_id: None,
            heading: None,
            tick: None,
        }
    }

    /// A muted title over the rows and the search line (D-1150), as
    /// GitHub's "Apply labels to this pull request".
    pub fn heading(mut self, text: impl Into<String>) -> Self {
        self.heading = Some((text.into(), None));
        self
    }

    /// Rows tick and untick (their icon `tick` or none) as they're
    /// chosen, and the menu stays open (D-1150): its owner reads each
    /// choice, closing it when it likes (GitHub's label and people
    /// pickers).
    pub fn ticking(mut self, tick: &Icon) -> Self {
        self.tick = Some(tick.clone());
        self
    }

    /// Row `id` ticked or unticked, in place.
    fn toggle_tick(&mut self, id: usize) {
        let Some(tick) = self.tick.clone() else {
            return;
        };
        let flip = |entries: &mut Vec<MenuEntry>| {
            for e in entries {
                if let MenuEntry::Item(r) = e
                    && r.id == id
                    && r.submenu.is_empty()
                {
                    r.icon = if r.icon.is_some() {
                        None
                    } else {
                        Some(tick.clone())
                    };
                }
            }
        };
        flip(&mut self.entries);
        if let Some(search) = &mut self.search {
            flip(&mut search.all);
        }
    }

    /// A muted hint under the rows (D-436), as IntelliJ's filter menus'
    /// "Press ⌫ to clear the filter".
    pub fn footer(mut self, text: impl Into<String>) -> Self {
        self.footer = Some((text.into(), None));
        self
    }

    /// ⌫ or ⌦ chooses `id` (D-436): a filter menu's clear. Not with a
    /// search line, whose ⌫ takes a character back.
    pub fn on_delete(mut self, id: usize) -> Self {
        self.delete_id = Some(id);
        self
    }

    /// The footer's height (none without one).
    fn footer_h(&self) -> f32 {
        if self.footer.is_some() { FOOTER_H } else { 0.0 }
    }

    /// How a menu is shown as an overlay (for an owner showing one from
    /// an event, `EventCx::show_overlay`): at a point, taking keys first,
    /// gone on a click outside.
    pub fn overlay_options() -> OverlayOptions {
        Self::options()
    }

    /// A search line at the top (D-426): typing filters the rows, the
    /// first match lit. `placeholder` says what's searched ("Search file
    /// type").
    pub fn searchable(mut self, placeholder: impl Into<String>) -> Self {
        self.search = Some(Search {
            placeholder: placeholder.into(),
            query: String::new(),
            all: self.entries.clone(),
            shaped: None,
        });
        self
    }

    /// Show `menu` (built with `new`, maybe `searchable`) at `at`, as
    /// [`show`](Self::show) does.
    pub fn show_menu(
        tree: &mut crate::kit::WidgetTree,
        menu: ContextMenu,
        at: (f32, f32),
    ) -> WidgetId {
        tree.show_overlay(menu, Rect::new(at.0, at.1, 1.0, 1.0), Self::options())
    }

    /// The query typed so far (a searchable menu's).
    pub fn query(&self) -> &str {
        self.search.as_ref().map_or("", |s| s.query.as_str())
    }

    /// Search for `query` (as typed): the rows it leaves, the first lit.
    pub fn set_query(&mut self, query: impl Into<String>) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.query = query.into();
        search.shaped = None;
        let q = search.query.to_lowercase();
        self.entries = if q.is_empty() {
            search.all.clone()
        } else {
            // Matching rows (a submenu's own rows count), no separators.
            search
                .all
                .iter()
                .filter(|e| match e {
                    MenuEntry::Item(r) => {
                        r.title.to_lowercase().contains(&q)
                            || r.submenu.iter().any(|s| {
                                matches!(s, MenuEntry::Item(r) if r.title.to_lowercase().contains(&q))
                            })
                    }
                    MenuEntry::Separator => false,
                })
                .cloned()
                .collect()
        };
        self.shaped = None;
        self.hover = if q.is_empty() {
            None
        } else {
            self.step(None, true)
        };
    }

    /// The search line's height (none without one).
    fn header(&self) -> f32 {
        self.heading_h() + if self.search.is_some() { SEARCH_H } else { 0.0 }
    }

    /// The heading's height (none without one).
    fn heading_h(&self) -> f32 {
        if self.heading.is_some() {
            HEADING_H
        } else {
            0.0
        }
    }

    /// Where a row's title starts: after its mark, if it has one.
    fn title_x(row: &MenuRow) -> f32 {
        TEXT_X + if row.mark.is_some() { MARK_W } else { 0.0 }
    }

    /// The query changed: measured again, repainted.
    fn searched(&mut self, cx: &mut EventCx, query: String) {
        self.close_sub(cx);
        self.set_query(query);
        cx.set_needs_measure();
        cx.set_needs_display();
        cx.accessibility_changed();
    }

    /// [`show`](Self::show) for a list's row (the Branches popup's branch
    /// submenu, D-319): its first enabled row highlighted so the keys work
    /// at once, and ← closing it as a submenu's does.
    pub fn show_from_list(
        tree: &mut crate::kit::WidgetTree,
        entries: Vec<MenuEntry>,
        at: (f32, f32),
        chosen: Rc<Cell<Option<usize>>>,
    ) -> WidgetId {
        let first = entries
            .iter()
            .position(|e| matches!(e, MenuEntry::Item(r) if r.enabled));
        let mut menu = ContextMenu::new(entries, chosen);
        menu.hover = first;
        menu.root = false;
        tree.show_overlay(menu, Rect::new(at.0, at.1, 1.0, 1.0), Self::options())
    }

    /// Show a menu at `at` (window px; its top left, kept in the window).
    /// Returns its overlay, to close it once something's chosen.
    pub fn show(
        tree: &mut crate::kit::WidgetTree,
        entries: Vec<MenuEntry>,
        at: (f32, f32),
        chosen: Rc<Cell<Option<usize>>>,
    ) -> WidgetId {
        tree.show_overlay(
            ContextMenu::new(entries, chosen),
            Rect::new(at.0, at.1, 1.0, 1.0),
            Self::options(),
        )
    }

    fn options() -> OverlayOptions {
        OverlayOptions {
            placement: Placement::At,
            gap: 0.0,
            takes_keys_first: true,
            dismiss_on_outside_click: true,
            window: Default::default(),
        }
    }

    fn row_h(e: &MenuEntry) -> f32 {
        match e {
            MenuEntry::Item(_) => ROW_H,
            MenuEntry::Separator => SEP_H,
        }
    }

    /// Row `i`'s top, from the menu's top.
    fn row_top(&self, i: usize) -> f32 {
        self.header() + PAD_Y + self.entries[..i].iter().map(Self::row_h).sum::<f32>()
    }

    fn row_rect(&self, i: usize) -> Rect {
        let b = self.bounds;
        Rect::new(
            b.x,
            b.y + self.row_top(i),
            b.w,
            Self::row_h(&self.entries[i]),
        )
    }

    fn row_at(&self, pos: (f32, f32)) -> Option<usize> {
        (0..self.entries.len()).find(|&i| {
            let r = self.row_rect(i);
            pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
        })
    }

    fn item(&self, i: usize) -> Option<&MenuRow> {
        match self.entries.get(i)? {
            MenuEntry::Item(r) if r.enabled => Some(r),
            _ => None,
        }
    }

    /// The next row that can be highlighted from `from`, wrapping.
    fn step(&self, from: Option<usize>, down: bool) -> Option<usize> {
        let n = self.entries.len();
        let mut i = from;
        for _ in 0..n {
            let next = match (i, down) {
                (None, true) => 0,
                (None, false) => n - 1,
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
            };
            if self.item(next).is_some() {
                return Some(next);
            }
            i = Some(next);
        }
        None
    }

    fn set_hover(&mut self, cx: &mut EventCx, hover: Option<usize>) {
        if hover != self.hover {
            for i in [self.hover, hover].into_iter().flatten() {
                cx.set_needs_display_in(self.row_rect(i));
            }
            self.hover = hover;
        }
    }

    /// Forget a submenu that closed itself (Escape, ←).
    fn sub_alive(&mut self, cx: &EventCx) {
        if let Some((_, id)) = self.sub
            && !cx.is_overlay(id)
        {
            self.sub = None;
        }
    }

    fn close_sub(&mut self, cx: &mut EventCx) {
        if let Some((_, id)) = self.sub.take() {
            cx.close_overlay(id);
        }
    }

    /// Open row `i`'s submenu beside it (if it has one; else close any),
    /// its first row highlighted when opened by keys.
    fn open_sub(&mut self, cx: &mut EventCx, i: usize, by_keys: bool) {
        if self.sub.is_some_and(|(row, _)| row == i) {
            return;
        }
        self.close_sub(cx);
        let Some(row) = self.item(i) else { return };
        if row.submenu.is_empty() {
            return;
        }
        let mut menu = ContextMenu::new(row.submenu.clone(), self.chosen.clone());
        menu.root = false;
        if by_keys {
            menu.hover = menu.step(None, true);
        }
        // Beside this menu, overlapping it 4 px, its first row level with
        // this one: on the right, or the left without room (D-289).
        let (r, b) = (self.row_rect(i), cx.bounds());
        let at = Rect::new(b.x, r.y - PAD_Y, b.w, r.h);
        let me = cx.id();
        let id = cx.show_overlay_from(
            me,
            menu,
            at,
            OverlayOptions {
                placement: Placement::Cascade,
                gap: -4.0,
                ..Self::options()
            },
        );
        self.sub = Some((i, id));
    }

    /// Choose row `i`: its submenu, or its id for the owner.
    fn choose(&mut self, cx: &mut EventCx, i: usize) {
        let Some(row) = self.item(i) else { return };
        if row.submenu.is_empty() {
            let id = row.id;
            self.chosen.set(Some(id));
            if self.tick.is_some() {
                self.toggle_tick(id);
                cx.set_needs_display();
                cx.accessibility_changed();
            }
        } else {
            self.open_sub(cx, i, true);
        }
    }

    fn shaped(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.shaped.as_ref().is_some_and(|(s, _)| *s == scale) {
            return;
        }
        let style = ui_style(FONT);
        let rows = self
            .entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(r) => {
                    let color = if r.enabled && r.danger {
                        theme::ERROR_TEXT
                    } else if r.enabled {
                        theme::UI_TEXT
                    } else {
                        theme::TEXT_MUTED
                    }
                    .get();
                    Some((
                        text.shape_line(&r.title, &[], color, &style, scale),
                        text.shape_line(
                            &r.keys,
                            &[],
                            theme::UI_TEXT_SECONDARY.get(),
                            &style,
                            scale,
                        ),
                    ))
                }
                MenuEntry::Separator => None,
            })
            .collect();
        self.shaped = Some((scale, rows));
    }
}

impl Widget for ContextMenu {
    /// A menu scales and fades in and out; a submenu shows at once, so
    /// moving down a menu doesn't leave submenus fading (D-1139).
    fn animates_as_overlay(&self) -> bool {
        self.root
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        self.shaped(cx.text, cx.scale);
        let s = cx.scale;
        let rows = &self.shaped.as_ref().unwrap().1;
        let has_sub = self
            .entries
            .iter()
            .any(|e| matches!(e, MenuEntry::Item(r) if !r.submenu.is_empty()));
        let title = rows
            .iter()
            .zip(&self.entries)
            .filter_map(|(r, e)| match (r, e) {
                (Some((t, _)), MenuEntry::Item(row)) => {
                    Some(t.width / s + Self::title_x(row) - TEXT_X)
                }
                _ => None,
            })
            .fold(0.0, f32::max);
        let keys = rows
            .iter()
            .flatten()
            .map(|(_, k)| k.width / s)
            .fold(0.0, f32::max);
        let right = if has_sub { keys.max(ICON) } else { keys };
        let mut w = (TEXT_X + title + KEYS_GAP + right + PAD_RIGHT).max(MIN_W);
        // A searchable menu keeps its unfiltered width as rows go.
        if let Some(search) = &self.search {
            let style = ui_style(FONT);
            let widest = search
                .all
                .iter()
                .filter_map(|e| match e {
                    MenuEntry::Item(r) => Some(
                        cx.text
                            .shape_line(&r.title, &[], theme::UI_TEXT.get(), &style, s)
                            .width
                            / s
                            + Self::title_x(r)
                            - TEXT_X
                            + cx.text
                                .shape_line(&r.keys, &[], theme::UI_TEXT.get(), &style, s)
                                .width
                                / s,
                    ),
                    MenuEntry::Separator => None,
                })
                .fold(0.0, f32::max);
            w = w.max(TEXT_X + widest + KEYS_GAP + PAD_RIGHT);
        }
        let rows: f32 = self.entries.iter().map(Self::row_h).sum();
        // With nothing found, room for the search line alone.
        let h = self.header() + 2.0 * PAD_Y + rows + self.footer_h();
        if let Some((text, _)) = &self.heading {
            let hw = cx
                .text
                .shape_line(text, &[], theme::TEXT_MUTED.get(), &heading_style(), s)
                .width
                / s;
            w = w.max(ICON_X + hw + PAD_RIGHT);
        }
        if let Some((text, _)) = &self.footer {
            let fw = cx
                .text
                .shape_line(
                    text,
                    &[],
                    theme::TEXT_MUTED.get(),
                    &ui_style(FOOTER_FONT),
                    s,
                )
                .width
                / s;
            w = w.max(TEXT_X + fw + PAD_RIGHT);
        }
        (w.ceil(), h)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        self.shaped(cx.text, s);
        draw_popup(cx.scene, b);
        let snap = |v: f32| (v * s).round() / s;
        if let Some((text, shaped)) = &mut self.heading {
            if shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
                let line =
                    cx.text
                        .shape_line(text, &[], theme::TEXT_MUTED.get(), &heading_style(), s);
                *shaped = Some((s, line));
            }
            let line = &shaped.as_ref().unwrap().1;
            let ty = snap(b.y + 2.0 + (HEADING_H - line.height / s) / 2.0);
            cx.text.paint_line(cx.scene, line, (b.x + ICON_X, ty));
            cx.scene.quad(Quad::fill(
                Rect::new(b.x + 8.0, snap(b.y + HEADING_H), b.w - 16.0, 1.0),
                theme::MENU_BORDER.get(),
            ));
        }
        let top = b.y + self.heading_h();
        if let Some(search) = &mut self.search {
            // The glass, the query (or the placeholder, muted) and a caret,
            // a line under them.
            let iy = top + (SEARCH_H - ICON) / 2.0 + 2.0;
            cx.text.paint_icon(
                cx.scene,
                crate::icons::general_search(),
                (b.x + ICON_X, iy),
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
                let line = cx.text.shape_line(&text, &[], color, &ui_style(FONT), s);
                search.shaped = Some((s, text, line));
            }
            let line = &search.shaped.as_ref().unwrap().2;
            let ty = snap(top + 2.0 + (SEARCH_H - line.height / s) / 2.0);
            cx.text.paint_line(cx.scene, line, (b.x + TEXT_X, ty));
            let caret_x = if search.query.is_empty() {
                b.x + TEXT_X
            } else {
                b.x + TEXT_X + line.width / s + 1.0
            };
            cx.scene.quad(Quad::fill(
                Rect::new(snap(caret_x), iy, 1.0, ICON),
                theme::UI_TEXT.get(),
            ));
            cx.scene.quad(Quad::fill(
                Rect::new(b.x + 8.0, snap(top + SEARCH_H), b.w - 16.0, 1.0),
                theme::MENU_BORDER.get(),
            ));
        }
        for i in 0..self.entries.len() {
            let r = self.row_rect(i);
            match &self.entries[i] {
                // In line with the rows' highlight (D-446).
                MenuEntry::Separator => {
                    cx.scene.quad(Quad::fill(
                        Rect::new(b.x + INSET, snap(r.y + SEP_H / 2.0), b.w - 2.0 * INSET, 1.0),
                        theme::MENU_BORDER.get(),
                    ));
                }
                MenuEntry::Item(row) => {
                    let lit = self.hover == Some(i) || self.sub.is_some_and(|(j, _)| j == i);
                    if lit && row.enabled {
                        cx.scene.quad(
                            Quad::fill(
                                Rect::new(b.x + INSET, r.y, b.w - 2.0 * INSET, r.h),
                                HIGHLIGHT.get(),
                            )
                            .rounded(4.0),
                        );
                    }
                    let iy = r.y + (r.h - ICON) / 2.0;
                    if let Some(icon) = &row.icon {
                        let alpha = if row.enabled { 1.0 } else { 0.5 };
                        cx.text
                            .paint_icon(cx.scene, icon, (b.x + ICON_X, iy), ICON, alpha);
                    }
                    let Some(Some((title, keys))) =
                        self.shaped.as_ref().map(|(_, rows)| rows[i].clone())
                    else {
                        continue;
                    };
                    if let Some(mark) = &row.mark {
                        cx.text
                            .paint_icon(cx.scene, mark, (b.x + TEXT_X, iy), ICON, 1.0);
                    }
                    let ty = snap(r.y + (r.h - title.height / s) / 2.0);
                    cx.text
                        .paint_line(cx.scene, &title, (b.x + Self::title_x(row), ty));
                    if !row.submenu.is_empty() {
                        cx.text.paint_icon(
                            cx.scene,
                            crate::icons::chevron_right(),
                            (b.x + b.w - PAD_RIGHT - ICON + 4.0, iy),
                            ICON,
                            1.0,
                        );
                    } else if !row.keys.is_empty() {
                        let kx = snap(b.x + b.w - PAD_RIGHT - keys.width / s);
                        cx.text.paint_line(cx.scene, &keys, (kx, ty));
                    }
                }
            }
        }
        if let Some((text, shaped)) = &mut self.footer {
            if shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
                let line = cx.text.shape_line(
                    text,
                    &[],
                    theme::TEXT_MUTED.get(),
                    &ui_style(FOOTER_FONT),
                    s,
                );
                *shaped = Some((s, line));
            }
            let line = &shaped.as_ref().unwrap().1;
            let top = b.y + b.h - PAD_Y - FOOTER_H;
            let ty = snap(top + (FOOTER_H - line.height / s) / 2.0);
            cx.text.paint_line(cx.scene, line, (b.x + TEXT_X, ty));
        }
    }

    /// The shadow draws outside the frame.
    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        24.0
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        self.sub_alive(cx);
        match event {
            Event::MouseMoved { pos } | Event::MouseDragged { pos } => {
                let row = self.row_at(*pos).filter(|&i| self.item(i).is_some());
                if let Some(i) = row {
                    self.set_hover(cx, Some(i));
                    self.open_sub(cx, i, false);
                    if self.item(i).is_some_and(|r| r.submenu.is_empty()) {
                        self.close_sub(cx);
                    }
                }
                true
            }
            Event::MouseExited => {
                // Keep the row whose submenu is open lit.
                if self.sub.is_none() {
                    self.set_hover(cx, None);
                }
                true
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(i) = self.row_at(*pos) {
                    self.choose(cx, i);
                }
                true
            }
            Event::MouseDown { .. } | Event::MouseUp { .. } => true,
            // Typing searches a searchable menu (D-426): keys, or text an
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
        self.bounds = cx.bounds();
        self.sub_alive(cx);
        if *action == actions::MOVE_DOWN || *action == actions::MOVE_UP {
            let next = self.step(self.hover, *action == actions::MOVE_DOWN);
            self.close_sub(cx);
            self.set_hover(cx, next);
        } else if *action == actions::MOVE_RIGHT {
            if let Some(i) = self.hover {
                self.open_sub(cx, i, true);
            }
        } else if *action == actions::INSERT_NEWLINE {
            if let Some(i) = self.hover {
                self.choose(cx, i);
            }
        } else if let Some(id) = self.delete_id.filter(|_| {
            self.search.is_none()
                && (*action == actions::DELETE_BACKWARD || *action == actions::DELETE_FORWARD)
        }) {
            self.chosen.set(Some(id));
        } else if *action == actions::DELETE_BACKWARD && self.search.is_some() {
            let mut query = self.query().to_string();
            query.pop();
            self.searched(cx, query);
        } else if *action == actions::CANCEL || *action == actions::MOVE_LEFT {
            // ← closes a submenu only; Escape any menu.
            if *action == actions::MOVE_LEFT && self.root {
                return true;
            }
            let me = cx.id();
            cx.close_overlay(me);
        } else {
            return false;
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        if *action == actions::DELETE_BACKWARD || *action == actions::DELETE_FORWARD {
            return self.search.is_some() && *action == actions::DELETE_BACKWARD
                || self.delete_id.is_some();
        }
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::MOVE_RIGHT,
            actions::MOVE_LEFT,
            actions::INSERT_NEWLINE,
            actions::CANCEL,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(Role::Menu);
        for (i, e) in self.entries.iter().enumerate() {
            let MenuEntry::Item(row) = e else { continue };
            let mut n = accesskit::Node::new(Role::MenuItem);
            n.set_label(row.title.as_str());
            if !row.enabled {
                n.set_disabled();
            }
            if !row.submenu.is_empty() {
                n.set_has_popup(accesskit::HasPopup::Menu);
            }
            n.set_bounds(cx.rect(self.row_rect(i)));
            cx.add_virtual_child(i as u32, n);
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;
    use crate::kit::widgets::Panel;

    fn menu() -> Vec<MenuEntry> {
        vec![
            MenuRow::new("Close", 0).keys("⌘W").into(),
            MenuRow::new("Close Other Tabs", 1).enabled(false).into(),
            MenuEntry::Separator,
            MenuRow::submenu(
                "Copy Path",
                vec![
                    MenuRow::new("Absolute Path", 2).into(),
                    MenuRow::new("File Name", 3).into(),
                ],
            )
            .into(),
        ]
    }

    fn open() -> (
        WidgetTree,
        WidgetId,
        Rc<Cell<Option<usize>>>,
        oxide_render::TextSystem,
    ) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let id = ContextMenu::show(&mut tree, menu(), (20.0, 20.0), chosen.clone());
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        (tree, id, chosen, text)
    }

    /// A submenu opens to its menu's right, overlapping it 4 px, its first
    /// row level with its row; near the window's right edge it opens to
    /// the left instead of over its menu (D-289).
    #[test]
    fn submenus_cascade_left_without_room_on_the_right() {
        let frames = |at: (f32, f32)| {
            let mut tree = WidgetTree::new();
            let root = tree.add(Panel::new(Style::default()));
            tree.set_root(root);
            let id = ContextMenu::show(&mut tree, menu(), at, Rc::default());
            let mut text = oxide_render::TextSystem::new();
            tree.layout((800.0, 600.0), 1.0, &mut text);
            tree.perform_action(&actions::MOVE_DOWN);
            tree.perform_action(&actions::MOVE_DOWN);
            tree.perform_action(&actions::MOVE_RIGHT);
            let sub = tree
                .get_mut_quiet::<ContextMenu>(id)
                .unwrap()
                .sub
                .unwrap()
                .1;
            tree.layout((800.0, 600.0), 1.0, &mut text);
            (tree.frame(id), tree.frame(sub))
        };
        let (m, s) = frames((20.0, 20.0));
        assert_eq!(s.x, m.x + m.w - 4.0, "to the right: {m:?} {s:?}");
        let (m, s) = frames((800.0 - 10.0, 20.0));
        assert!(m.x + m.w <= 800.0, "the menu kept inside");
        assert_eq!(s.x + s.w, m.x + 4.0, "to the left: {m:?} {s:?}");
        assert!(s.x >= 0.0);
    }

    /// Keys skip separators and disabled rows; → opens a submenu with its
    /// first row lit, Enter there chooses it; Escape closes only the
    /// submenu.
    #[test]
    fn keys_move_open_submenus_and_choose() {
        let (mut tree, id, chosen, mut text) = open();
        let hover = |t: &mut WidgetTree| t.get_mut_quiet::<ContextMenu>(id).unwrap().hover;
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(hover(&mut tree), Some(0));
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(
            hover(&mut tree),
            Some(3),
            "past the disabled row and the line"
        );
        tree.perform_action(&actions::MOVE_RIGHT);
        let sub = tree
            .get_mut_quiet::<ContextMenu>(id)
            .unwrap()
            .sub
            .unwrap()
            .1;
        assert!(tree.is_overlay(sub));
        assert_eq!(
            tree.get_mut_quiet::<ContextMenu>(sub).unwrap().hover,
            Some(0)
        );
        tree.layout((800.0, 600.0), 1.0, &mut text);
        // The submenu takes the keys now.
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::CANCEL);
        assert!(!tree.is_overlay(sub), "Escape closed the submenu");
        assert!(tree.is_overlay(id), "not the menu");
        assert_eq!(chosen.get(), None);
        tree.perform_action(&actions::MOVE_RIGHT);
        let sub = tree
            .get_mut_quiet::<ContextMenu>(id)
            .unwrap()
            .sub
            .unwrap()
            .1;
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(chosen.get(), Some(3), "File Name");
        // Closing the menu closes its submenu.
        tree.close_overlay(id);
        assert!(!tree.is_overlay(sub));
    }

    /// A searchable menu (D-426): a query leaves the rows whose title has
    /// it (any case), no separators, the first lit, and the menu shorter;
    /// Backspace takes a character back; an empty query brings all back.
    #[test]
    fn a_searchable_menu_filters_as_you_type() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let rows = vec![
            MenuRow::new("File", 0).into(),
            MenuRow::new("Directory", 1).into(),
            MenuEntry::Separator,
            MenuRow::new("Rust File", 2).into(),
            MenuRow::new("Shell Script", 3).into(),
        ];
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::new(rows, chosen.clone()).searchable("Search file type");
        let id = ContextMenu::show_menu(&mut tree, menu, (20.0, 20.0));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let full = tree.frame(id).h;
        tree.get_mut::<ContextMenu>(id).unwrap().set_query("FILE");
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let m = tree.get_mut_quiet::<ContextMenu>(id).unwrap();
        let titles: Vec<String> = m
            .entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(r) => r.title.clone(),
                MenuEntry::Separator => "-".into(),
            })
            .collect();
        assert_eq!(titles, ["File", "Rust File"]);
        assert_eq!(m.hover, Some(0), "the first lit");
        assert!(tree.frame(id).h < full, "shorter");
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(chosen.get(), Some(0));
        // The mouse chooses as in any menu: below the search line.
        tree.get_mut::<ContextMenu>(id).unwrap().set_query("");
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let r = tree.get_mut_quiet::<ContextMenu>(id).unwrap().row_rect(3);
        let at = (r.x + 40.0, r.y + r.h / 2.0);
        tree.mouse_moved(at);
        tree.mouse_down(at, MouseButton::Left, 1);
        assert_eq!(chosen.get(), Some(2), "Rust File, clicked");
        tree.get_mut::<ContextMenu>(id).unwrap().set_query("x");
        tree.perform_action(&actions::DELETE_BACKWARD);
        let m = tree.get_mut_quiet::<ContextMenu>(id).unwrap();
        assert_eq!(m.query(), "");
        assert_eq!(m.entries.len(), 5, "all back");
    }

    /// Hovering a submenu's row opens it; a click in it chooses without
    /// the menu being dismissed as an outside click; a disabled row does
    /// nothing.
    #[test]
    fn the_mouse_opens_submenus_and_chooses() {
        let (mut tree, id, chosen, mut text) = open();
        let m = tree.get_mut_quiet::<ContextMenu>(id).unwrap();
        let row = |m: &ContextMenu, i: usize| {
            let r = m.row_rect(i);
            (r.x + 40.0, r.y + r.h / 2.0)
        };
        let (disabled, sub_row) = (row(m, 1), row(m, 3));
        tree.mouse_down(disabled, MouseButton::Left, 1);
        tree.mouse_up(disabled, MouseButton::Left);
        assert_eq!(chosen.get(), None, "disabled");
        tree.mouse_moved(sub_row);
        let sub = tree
            .get_mut_quiet::<ContextMenu>(id)
            .unwrap()
            .sub
            .unwrap()
            .1;
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let at = row(tree.get_mut_quiet::<ContextMenu>(sub).unwrap(), 0);
        assert!(at.0 > sub_row.0, "beside the menu");
        tree.mouse_down(at, MouseButton::Left, 1);
        assert_eq!(chosen.get(), Some(2));
        assert!(tree.is_overlay(id), "a click in the submenu keeps the menu");
    }
}
