//! Virtualized list (`NSTableView` with one column). Draws only visible
//! rows; selection and hover changes redraw only the affected rows. Rows
//! are plain text, or styled (spans with their own font and colour, and
//! an indent: Find Usages' file headers and code lines).

use std::collections::HashMap;
use std::ops::Range;

use oxide_render::{Quad, Rect, ShapedLine, SpanStyle};
use taffy::{Dimension, Style};

use crate::anim::Momentum;
use crate::kit::widgets::basic::ui_style;
use crate::kit::widgets::cards::{self, CARD_RADIUS, CARD_ROW, CardLines, CardRow};
use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget};
use crate::theme;

pub const ROW_HEIGHT: f32 = 24.0;
/// A row with a second line ([`ListView::details`]).
pub const DETAIL_ROW_HEIGHT: f32 = 44.0;
/// Between a row's edges and its text.
const PAD_X: f32 = 12.0;
/// A second line's size, and the room over it.
const DETAIL_FONT_SIZE: f32 = 11.0;
const DETAIL_GAP: f32 = 2.0;

pub type RowText = Box<dyn Fn(usize) -> String>;
pub type OnSelect = Box<dyn FnMut(&mut EventCx, usize)>;

/// An action performed on the list, with its selected row.
pub type OnAction = Box<dyn FnMut(&mut EventCx, &Action, Option<usize>)>;

/// A styled row: its text, styled spans (gaps in default text), and how
/// far it's indented (logical px).
#[derive(Clone, Debug, Default)]
pub struct StyledRow {
    pub text: String,
    pub spans: Vec<(Range<usize>, SpanStyle)>,
    pub indent: f32,
    /// A checkbox before the text (D-647: Live Templates' groups and
    /// templates), checked or not; a click on it calls `on_check`.
    pub check: Option<bool>,
    /// The box shows a dash: some of what it stands for are checked (a
    /// group's, IntelliJ's mixed state).
    pub mixed: bool,
}

/// Where a row's checkbox is, from its indent.
const CHECK_GAP: f32 = 6.0;

pub type RowStyled = Box<dyn Fn(usize) -> StyledRow>;

pub struct ListView {
    rows: usize,
    row_text: RowText,
    row_styled: Option<RowStyled>,
    /// Each row's second line, and the lines as shaped.
    row_detail: Option<RowText>,
    details: HashMap<usize, ShapedLine>,
    /// Rows that are cards, and their lines as shaped.
    card: Option<Box<dyn Fn(usize) -> CardRow>>,
    card_lines: HashMap<usize, CardLines>,
    /// The two-line row shaped to read on the focused selection.
    on_accent: Option<usize>,
    row_h: f32,
    /// The width two-line rows were cut to.
    cut_w: f32,
    on_select: Option<OnSelect>,
    /// A click on a row's checkbox (D-647).
    on_check: Option<OnSelect>,
    /// Other actions its owner takes while it's focused (D-647: Copy and
    /// Paste in Live Templates), and which.
    on_action: Option<(Vec<Action>, OnAction)>,
    /// Enter or a double-click on a row.
    on_activate: Option<OnSelect>,
    pub selected: Option<usize>,
    hover: Option<usize>,
    pub scroll: f32,
    momentum: Momentum,
    /// What pixel snapping dropped from the wheel's last steps (D-140).
    wheel_rest: crate::anim::SubpixelRest,
    labels: HashMap<usize, ShapedLine>,
    label_scale: f32,
    label: String,
    /// Said in its middle while it has no rows.
    empty: String,
    /// Its selection is drawn as if it had the focus.
    led: bool,
    /// Scroll to the selected row at the next draw.
    reveal: bool,
}

impl ListView {
    pub fn new(rows: usize, row_text: impl Fn(usize) -> String + 'static) -> Self {
        Self {
            rows,
            row_text: Box::new(row_text),
            row_styled: None,
            row_detail: None,
            details: HashMap::new(),
            card: None,
            card_lines: HashMap::new(),
            on_accent: None,
            row_h: ROW_HEIGHT,
            cut_w: 0.0,
            on_select: None,
            on_check: None,
            on_action: None,
            on_activate: None,
            selected: None,
            hover: None,
            scroll: 0.0,
            momentum: Momentum { velocity: 0.0 },
            wheel_rest: Default::default(),
            labels: HashMap::new(),
            label_scale: 0.0,
            label: "List".into(),
            empty: String::new(),
            led: false,
            reveal: false,
        }
    }

    /// A list of styled rows (`row` gives each one; its text also serves
    /// accessibility).
    pub fn styled(rows: usize, row: impl Fn(usize) -> StyledRow + 'static) -> Self {
        let row = std::rc::Rc::new(row);
        let text = row.clone();
        let mut list = Self::new(rows, move |i| text(i).text);
        list.row_styled = Some(Box::new(move |i| row(i)));
        list
    }

    /// Two-line rows: `detail` gives each row's second line, smaller and
    /// secondary (where and when an error was). Both lines are cut with "…"
    /// where they're wider than the list.
    pub fn details(mut self, detail: impl Fn(usize) -> String + 'static) -> Self {
        self.row_detail = Some(Box::new(detail));
        self.row_h = DETAIL_ROW_HEIGHT;
        self
    }

    /// Rows that are cards ([`CardRow`]): an icon, tags, a second line, a
    /// note. The selection is rounded, so give the list a few pixels of
    /// room inside a rounded frame.
    pub fn cards(rows: usize, card: impl Fn(usize) -> CardRow + 'static) -> Self {
        let card = std::rc::Rc::new(card);
        let (spoken, check) = (card.clone(), card.clone());
        let mut list = Self::new(rows, move |i| spoken(i).spoken());
        list.row_styled = Some(Box::new(move |i| StyledRow {
            check: check(i).check,
            ..Default::default()
        }));
        list.card = Some(Box::new(move |i| card(i)));
        list.row_h = CARD_ROW;
        list
    }

    /// The shaped rows dropped (their text, colors, scale or room changed).
    fn clear_shaped(&mut self) {
        self.labels.clear();
        self.details.clear();
        self.card_lines.clear();
    }

    /// Called with the row on Enter or a double-click.
    pub fn on_activate(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_activate = Some(Box::new(f));
        self
    }

    /// A field over it leads it (a filter whose arrows move in it): its
    /// selection is drawn as if it had the focus.
    pub fn led(mut self) -> Self {
        self.led = true;
        self
    }

    /// Select `row` and scroll to it, without `on_select`. Through
    /// `tree.get_mut`, which repaints it.
    pub fn choose(&mut self, row: Option<usize>) {
        self.selected = row.filter(|r| *r < self.rows);
        self.reveal = true;
    }

    /// What it says while it has no rows ("No remotes yet").
    pub fn empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty = crate::i18n::tr_owned(text.into());
        self
    }

    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Called with a row whose checkbox was clicked (D-647); the row's
    /// owner flips it and refreshes.
    pub fn on_check(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_check = Some(Box::new(f));
        self
    }

    /// Its owner takes these actions while it's focused (D-647), with the
    /// selected row; a row with a checkbox takes Space as a click on it.
    pub fn on_actions(
        mut self,
        actions: Vec<Action>,
        f: impl FnMut(&mut EventCx, &Action, Option<usize>) + 'static,
    ) -> Self {
        self.set_on_actions(actions, f);
        self
    }

    /// [`on_actions`](Self::on_actions) after it's built.
    pub fn set_on_actions(
        &mut self,
        actions: Vec<Action>,
        f: impl FnMut(&mut EventCx, &Action, Option<usize>) + 'static,
    ) {
        self.on_action = Some((actions, Box::new(f)));
    }

    /// A row's checkbox, if it has one (window px).
    fn check_rect(&self, b: Rect, row: usize) -> Option<Rect> {
        let r = self.row_styled.as_ref().map(|f| f(row))?;
        r.check?;
        let rr = self.row_rect(b, row);
        let bs = super::CHECK_BOX;
        Some(Rect::new(
            rr.x + PAD_X + r.indent,
            rr.y + (self.row_h - bs) / 2.0,
            bs,
            bs,
        ))
    }

    pub fn on_select(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_select = Some(Box::new(f));
        self
    }

    /// Set the selection handler after construction (e.g. once the widgets
    /// it updates exist).
    pub fn set_on_select(&mut self, f: impl FnMut(&mut EventCx, usize) + 'static) {
        self.on_select = Some(Box::new(f));
    }

    /// Replace the data: `rows` rows, text from the same `row_text`
    /// closure (which typically reads shared, now-updated data).
    pub fn set_rows(&mut self, rows: usize) {
        self.rows = rows;
        self.clear_shaped();
        self.selected = None;
        self.hover = None;
        self.scroll = 0.0;
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The rows' text changed (their colours, D-592): shaped again, the
    /// selection and scroll kept. Repaint the list after.
    pub fn refresh(&mut self) {
        self.clear_shaped();
    }

    fn row_rect(&self, b: Rect, row: usize) -> Rect {
        Rect::new(
            b.x,
            b.y + row as f32 * self.row_h - self.scroll,
            b.w,
            self.row_h,
        )
    }

    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        let row = ((y - b.y + self.scroll) / self.row_h).floor();
        (row >= 0.0 && (row as usize) < self.rows).then_some(row as usize)
    }

    fn max_scroll(&self, b: Rect) -> f32 {
        (self.rows as f32 * self.row_h - b.h).max(0.0)
    }

    fn scroll_to(&mut self, cx: &mut EventCx, y: f32) {
        let b = cx.bounds();
        // Whole device pixels, so moved pixels match a fresh render.
        let s = cx.scale();
        let y = (y.clamp(0.0, self.max_scroll(b)) * s).round() / s;
        if y != self.scroll {
            // Move what's drawn; only the exposed rows repaint.
            cx.scroll_rect(b, 0.0, self.scroll - y);
            self.scroll = y;
            cx.accessibility_changed();
        }
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        let b = cx.bounds();
        let row = row.min(self.rows.saturating_sub(1));
        if self.selected == Some(row) {
            return;
        }
        // Only the old and new rows change.
        if let Some(old) = self.selected {
            cx.set_needs_display_in(self.row_rect(b, old));
        }
        cx.set_needs_display_in(self.row_rect(b, row));
        self.selected = Some(row);
        // Keep it visible.
        let top = row as f32 * self.row_h;
        if top < self.scroll {
            self.scroll_to(cx, top);
        } else if top + self.row_h > self.scroll + b.h {
            self.scroll_to(cx, top + self.row_h - b.h);
        }
        cx.accessibility_changed();
        if let Some(f) = &mut self.on_select {
            f(cx, row);
        }
    }

    fn set_hover(&mut self, cx: &mut EventCx, row: Option<usize>) {
        if row != self.hover {
            let b = cx.bounds();
            for r in [self.hover, row].into_iter().flatten() {
                cx.set_needs_display_in(self.row_rect(b, r));
            }
            self.hover = row;
        }
    }
}

impl Widget for ListView {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.clear_shaped();
    }

    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(0.0),
                height: taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.label_scale != s {
            self.clear_shaped();
            self.label_scale = s;
        }
        if self.row_detail.is_some() && self.cut_w != b.w {
            self.clear_shaped();
            self.cut_w = b.w;
        }
        // The secondary color is too faint on the focused selection.
        let on_accent = self
            .selected
            .filter(|_| self.row_detail.is_some() && cx.is_focused() && cx.is_window_focused());
        if self.on_accent != on_accent {
            for row in [self.on_accent, on_accent].into_iter().flatten() {
                self.labels.remove(&row);
                self.details.remove(&row);
            }
            self.on_accent = on_accent;
        }
        cx.scene.quad(Quad::fill(b, theme::PANEL.get()));
        if std::mem::take(&mut self.reveal)
            && let Some(row) = self.selected
        {
            let top = row as f32 * self.row_h;
            let y = self.scroll.min(top).max(top + self.row_h - b.h);
            self.scroll = (y.clamp(0.0, self.max_scroll(b)) * s).round() / s;
        }
        if self.rows == 0 && !self.empty.is_empty() {
            let (quiet, style) = (theme::UI_TEXT_MUTED.get(), ui_style(theme::UI_FONT_SIZE));
            let line = cx.text.shape_line(&self.empty, &[], quiet, &style, s);
            let snap = |v: f32| (v * s).round() / s;
            let at = (
                snap(b.x + (b.w - line.width / s) / 2.0),
                snap(b.y + (b.h - line.height / s) / 2.0),
            );
            cx.text.paint_line(cx.scene, &line, at);
        }
        let first = (self.scroll / self.row_h) as usize;
        let count = (b.h / self.row_h) as usize + 2;
        let style = ui_style(theme::UI_FONT_SIZE);
        let focused = (cx.is_focused() || self.led) && cx.is_window_focused();
        for row in first..(first + count).min(self.rows) {
            let r = self.row_rect(b, row);
            if self.selected == Some(row) {
                let color = if focused {
                    theme::SELECTION
                } else {
                    theme::SELECTION_INACTIVE
                };
                let (color, round) = match (&self.card, focused) {
                    (None, _) => (color, 0.0),
                    (Some(_), true) => (theme::TREE_SELECTION, CARD_RADIUS),
                    (Some(_), false) => (theme::TREE_SELECTION_INACTIVE, CARD_RADIUS),
                };
                cx.scene.quad(Quad::fill(r, color.get()).rounded(round));
            } else if self.hover == Some(row) {
                let round = self.card.as_ref().map_or(0.0, |_| CARD_RADIUS);
                let hover = Quad::fill(r, theme::LIST_HOVER.get());
                cx.scene.quad(hover.rounded(round));
            }
            let check = self.check_rect(b, row);
            let (row_text, row_styled) = (&self.row_text, &self.row_styled);
            let mut indent = 0.0;
            let mut checked = false;
            let mut mixed = false;
            if let Some(f) = row_styled {
                let r = f(row);
                indent = r.indent;
                checked = r.check == Some(true);
                mixed = r.mixed;
            }
            // The box (D-647), as a checkable tree draws its own; mixed:
            // the accent with a dash.
            if let Some(cr) = check {
                if mixed {
                    cx.scene
                        .quad(Quad::fill(cr, theme::CHECKED.get()).rounded(3.0));
                    let w = (cr.w * 0.5).round();
                    cx.scene.quad(Quad::fill(
                        Rect::new(cr.x + (cr.w - w) / 2.0, cr.y + cr.h / 2.0 - 1.0, w, 2.0),
                        theme::TEXT_ON_ACCENT.get(),
                    ));
                } else {
                    super::draw_check_box(cx, cr, checked);
                }
                if !checked && !mixed {
                    cx.scene.quad(
                        Quad::fill(cr, oxide_render::Color::TRANSPARENT)
                            .rounded(3.0)
                            .border(1.0, theme::CHECKBOX_BORDER.get()),
                    );
                }
                indent += super::CHECK_BOX + CHECK_GAP;
                // A card's icon needs more room beside the box than text.
                indent += self.card.as_ref().map_or(0.0, |_| 4.0);
            }
            if let Some(card) = &self.card {
                let strong = focused && self.selected == Some(row);
                let lines = self.card_lines.entry(row).or_default();
                cards::draw_card(cx, r, indent, &card(row), lines, strong);
                continue;
            }
            if let Some(detail) = &self.row_detail {
                let room = (r.w - 2.0 * PAD_X - indent).max(0.0);
                let small = ui_style(DETAIL_FONT_SIZE);
                let (accent, bright) = (on_accent == Some(row), theme::UI_TEXT.get());
                let title = self.labels.entry(row).or_insert_with(|| {
                    let (t, c) = (
                        row_text(row),
                        if accent { bright } else { theme::TEXT.get() },
                    );
                    let line = cx.text.shape_line(&t, &[], c, &style, s);
                    if line.width / s > room {
                        super::popup::elide(cx.text, &t, room, c, false, &style, s)
                    } else {
                        line
                    }
                });
                let under = self.details.entry(row).or_insert_with(|| {
                    let quiet = theme::UI_TEXT_SECONDARY.get();
                    let (t, c) = (detail(row), if accent { bright } else { quiet });
                    let line = cx.text.shape_line(&t, &[], c, &small, s);
                    if line.width / s > room {
                        super::popup::elide(cx.text, &t, room, c, false, &small, s)
                    } else {
                        line
                    }
                });
                let (th, uh) = (title.height / s, under.height / s);
                let y = r.y + (r.h - th - uh - DETAIL_GAP) / 2.0;
                let x = r.x + PAD_X + indent;
                cx.scene.push_clip(r);
                cx.text.paint_line(cx.scene, title, (x, y));
                cx.text
                    .paint_line(cx.scene, under, (x, y + th + DETAIL_GAP));
                cx.scene.pop_clip();
                continue;
            }
            let line = self.labels.entry(row).or_insert_with(|| match row_styled {
                Some(f) => {
                    let r = f(row);
                    cx.text
                        .shape_line_styled(&r.text, &r.spans, theme::TEXT.get(), &style, s)
                }
                None => cx
                    .text
                    .shape_line(&row_text(row), &[], theme::TEXT.get(), &style, s),
            });
            let y = r.y + (self.row_h - line.height / s) / 2.0;
            cx.scene.push_clip(r);
            cx.text
                .paint_line(cx.scene, line, (r.x + PAD_X + indent, y));
            cx.scene.pop_clip();
        }
        if self.card_lines.len() > 4 * count + 128 {
            self.card_lines
                .retain(|&k, _| k + 2 * count >= first && k <= first + 3 * count);
        }
        if self.labels.len() > 4 * count + 128 {
            self.labels
                .retain(|&k, _| k + 2 * count >= first && k <= first + 3 * count);
            self.details
                .retain(|&k, _| k + 2 * count >= first && k <= first + 3 * count);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseDown {
                pos, click_count, ..
            } => {
                if let Some(row) = self.row_at(b, pos.1) {
                    self.select(cx, row);
                    if let Some(cr) = self.check_rect(b, row)
                        && pos.0 >= cr.x - 2.0
                        && pos.0 < cr.x + cr.w + 2.0
                        && let Some(f) = &mut self.on_check
                    {
                        f(cx, row);
                        self.labels.remove(&row);
                        self.card_lines.remove(&row);
                        cx.set_needs_display_in(self.row_rect(b, row));
                        return true;
                    }
                    if *click_count == 2
                        && let Some(f) = &mut self.on_activate
                    {
                        f(cx, row);
                    }
                }
                true
            }
            Event::MouseDragged { pos } => {
                if let Some(row) = self.row_at(b, pos.1.clamp(b.y, b.y + b.h - 1.0)) {
                    self.select(cx, row);
                }
                true
            }
            Event::MouseUp { .. } => true,
            Event::MouseMoved { pos } => {
                let row = self.row_at(b, pos.1);
                self.set_hover(cx, row);
                true
            }
            Event::MouseExited => {
                self.set_hover(cx, None);
                true
            }
            Event::Scroll { dy, precise, .. } => {
                if *precise {
                    self.scroll_to(cx, self.scroll + dy);
                } else {
                    self.momentum.wheel(*dy);
                    cx.request_animation();
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                if let Some(r) = self.selected {
                    cx.set_needs_display_in(self.row_rect(b, r));
                }
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        use crate::kit::actions::*;
        let b = cx.bounds();
        let page = ((b.h / self.row_h) as usize).max(1);
        let last = self.rows.saturating_sub(1);
        let cur = self.selected.unwrap_or(0);
        let a = action;
        if let Some((list, f)) = &mut self.on_action
            && list.contains(a)
        {
            f(cx, a, self.selected);
            return true;
        }
        if *a == INSERT_NEWLINE {
            if let (Some(row), Some(f)) = (self.selected, &mut self.on_activate) {
                f(cx, row);
                return true;
            }
            return false;
        }
        let target = if *a == MOVE_DOWN {
            (cur + 1).min(last)
        } else if *a == MOVE_UP {
            cur.saturating_sub(1)
        } else if *a == PAGE_DOWN {
            (cur + page).min(last)
        } else if *a == PAGE_UP {
            cur.saturating_sub(page)
        } else if *a == MOVE_TO_BEGINNING_OF_LINE || *a == MOVE_TO_BEGINNING_OF_DOCUMENT {
            0
        } else if *a == MOVE_TO_END_OF_LINE || *a == MOVE_TO_END_OF_DOCUMENT {
            last
        } else {
            return false;
        };
        if self.rows > 0 {
            self.select(cx, target);
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        use crate::kit::actions::*;
        if *action == INSERT_NEWLINE {
            return self.on_activate.is_some() && self.selected.is_some();
        }
        if self
            .on_action
            .as_ref()
            .is_some_and(|(l, _)| l.contains(action))
        {
            return true;
        }
        [
            MOVE_DOWN,
            MOVE_UP,
            PAGE_DOWN,
            PAGE_UP,
            MOVE_TO_BEGINNING_OF_LINE,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_LINE,
            MOVE_TO_END_OF_DOCUMENT,
        ]
        .contains(action)
    }

    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let d = self
            .wheel_rest
            .take(self.momentum.step_at(dt, crate::anim::WHEEL_RATE));
        if d != 0.0 {
            let before = self.scroll;
            self.scroll_to(cx, self.scroll + d);
            self.wheel_rest.keep(d, self.scroll - before);
        }
        self.momentum.velocity != 0.0
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        cx.node.set_label(self.label.as_str());
        cx.node.set_size_of_set(self.rows);
        if self.rows == 0 && !self.empty.is_empty() {
            cx.node.set_description(self.empty.as_str());
        }
        cx.node.add_action(accesskit::Action::Focus);
        // Rows on screen, plus the selection, as virtual children.
        let first = (self.scroll / self.row_h) as usize;
        let mut rows: Vec<usize> = (first..(first + 60).min(self.rows)).collect();
        if let Some(s) = self.selected
            && !rows.contains(&s)
        {
            rows.push(s);
        }
        for row in rows {
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            let text = (self.row_text)(row);
            n.set_label(match &self.row_detail {
                Some(d) => format!("{text}, {}", d(row)),
                None => text,
            });
            n.set_selected(self.selected == Some(row));
            if let Some(r) = self.row_styled.as_ref().map(|f| f(row))
                && let Some(on) = r.check
            {
                n.set_toggled(if r.mixed {
                    accesskit::Toggled::Mixed
                } else if on {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                });
            }
            n.set_position_in_set(row + 1);
            n.set_size_of_set(self.rows);
            n.add_action(accesskit::Action::Click);
            cx.add_virtual_child(row as u32, n);
        }
        if let Some(s) = self.selected {
            cx.set_virtual_focus(s as u32);
        }
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        match (action, virtual_child) {
            (accesskit::Action::Click | accesskit::Action::Focus, Some(row)) => {
                cx.request_focus();
                self.select(cx, row as usize);
                true
            }
            _ => false,
        }
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::WidgetTree;

    /// Cards: as tall as they say, read out whole, ticked on their box.
    #[test]
    fn cards_are_listed() {
        use crate::kit::widgets::{Lead, Tag};
        let mut tree = WidgetTree::new();
        let ticked = std::rc::Rc::new(std::cell::Cell::new(None));
        let t = ticked.clone();
        let card = |i: usize| CardRow {
            lead: Lead::Tile('G', theme::ACCENT.into()),
            title: format!("Card {i}"),
            tags: vec![Tag::new("main", theme::ACCENT)],
            detail: "a detail".into(),
            check: Some(i == 1),
            ..Default::default()
        };
        assert_eq!(card(2).spoken(), "Card 2, main, a detail");
        let id = tree.add(ListView::cards(9, card).on_check(move |_, i| t.set(Some(i))));
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 3.0 * CARD_ROW), 1.0, &mut text);
        for (x, ticks) in [(150.0, None), (17.0, Some(2))] {
            let at = (x, 2.5 * CARD_ROW);
            tree.mouse_down(at, crate::kit::MouseButton::Left, 1);
            tree.mouse_up(at, crate::kit::MouseButton::Left);
            let list = tree.get_mut_quiet::<ListView>(id).unwrap();
            assert_eq!((list.selected, ticked.get()), (Some(2), ticks));
        }
    }

    /// A row with a second line is taller: the row under the mouse, the
    /// paging and the scrolling all go by its height.
    #[test]
    fn two_line_rows_are_hit_and_scrolled_by_their_height() {
        let mut tree = WidgetTree::new();
        let id =
            tree.add(ListView::new(20, |i| format!("Row {i}")).details(|i| format!("under {i}")));
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((200.0, 4.0 * DETAIL_ROW_HEIGHT), 1.0, &mut text);
        let at = (20.0, 2.5 * DETAIL_ROW_HEIGHT);
        tree.mouse_down(at, crate::kit::MouseButton::Left, 1);
        tree.mouse_up(at, crate::kit::MouseButton::Left);
        let list = |t: &mut WidgetTree| {
            let l = t.get_mut_quiet::<ListView>(id).unwrap();
            (l.selected, l.scroll)
        };
        assert_eq!(list(&mut tree), (Some(2), 0.0));
        tree.set_focus(Some(id));
        tree.perform_action(&crate::kit::actions::PAGE_DOWN);
        assert_eq!(list(&mut tree), (Some(6), 3.0 * DETAIL_ROW_HEIGHT));
        tree.perform_action(&crate::kit::actions::MOVE_TO_END_OF_DOCUMENT);
        assert_eq!(list(&mut tree), (Some(19), 16.0 * DETAIL_ROW_HEIGHT));
    }
}
