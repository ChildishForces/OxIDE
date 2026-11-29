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
use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget};
use crate::theme;

pub const ROW_HEIGHT: f32 = 24.0;

pub type RowText = Box<dyn Fn(usize) -> String>;
pub type OnSelect = Box<dyn FnMut(&mut EventCx, usize)>;

/// A styled row: its text, styled spans (gaps in default text), and how
/// far it's indented (logical px).
#[derive(Clone, Debug, Default)]
pub struct StyledRow {
    pub text: String,
    pub spans: Vec<(Range<usize>, SpanStyle)>,
    pub indent: f32,
}

pub type RowStyled = Box<dyn Fn(usize) -> StyledRow>;

pub struct ListView {
    rows: usize,
    row_text: RowText,
    row_styled: Option<RowStyled>,
    on_select: Option<OnSelect>,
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
}

impl ListView {
    pub fn new(rows: usize, row_text: impl Fn(usize) -> String + 'static) -> Self {
        Self {
            rows,
            row_text: Box::new(row_text),
            row_styled: None,
            on_select: None,
            on_activate: None,
            selected: None,
            hover: None,
            scroll: 0.0,
            momentum: Momentum { velocity: 0.0 },
            wheel_rest: Default::default(),
            labels: HashMap::new(),
            label_scale: 0.0,
            label: "List".into(),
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

    /// Called with the row on Enter or a double-click.
    pub fn on_activate(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_activate = Some(Box::new(f));
        self
    }

    pub fn labeled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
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
        self.labels.clear();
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
        self.labels.clear();
    }

    fn row_rect(&self, b: Rect, row: usize) -> Rect {
        Rect::new(
            b.x,
            b.y + row as f32 * ROW_HEIGHT - self.scroll,
            b.w,
            ROW_HEIGHT,
        )
    }

    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        let row = ((y - b.y + self.scroll) / ROW_HEIGHT).floor();
        (row >= 0.0 && (row as usize) < self.rows).then_some(row as usize)
    }

    fn max_scroll(&self, b: Rect) -> f32 {
        (self.rows as f32 * ROW_HEIGHT - b.h).max(0.0)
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
        let top = row as f32 * ROW_HEIGHT;
        if top < self.scroll {
            self.scroll_to(cx, top);
        } else if top + ROW_HEIGHT > self.scroll + b.h {
            self.scroll_to(cx, top + ROW_HEIGHT - b.h);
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
        self.labels.clear();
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
            self.labels.clear();
            self.label_scale = s;
        }
        cx.scene.quad(Quad::fill(b, theme::PANEL.get()));
        let first = (self.scroll / ROW_HEIGHT) as usize;
        let count = (b.h / ROW_HEIGHT) as usize + 2;
        let style = ui_style(theme::UI_FONT_SIZE);
        for row in first..(first + count).min(self.rows) {
            let r = self.row_rect(b, row);
            if self.selected == Some(row) {
                let color = if cx.is_focused() && cx.is_window_focused() {
                    theme::SELECTION
                } else {
                    theme::SELECTION_INACTIVE
                };
                cx.scene.quad(Quad::fill(r, color.get()));
            } else if self.hover == Some(row) {
                cx.scene.quad(Quad::fill(r, theme::LIST_HOVER.get()));
            }
            let (row_text, row_styled) = (&self.row_text, &self.row_styled);
            let mut indent = 0.0;
            if let Some(f) = row_styled {
                indent = f(row).indent;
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
            let y = r.y + (ROW_HEIGHT - line.height / s) / 2.0;
            cx.scene.push_clip(r);
            cx.text.paint_line(cx.scene, line, (r.x + 12.0 + indent, y));
            cx.scene.pop_clip();
        }
        if self.labels.len() > 4 * count + 128 {
            self.labels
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
        let page = ((b.h / ROW_HEIGHT) as usize).max(1);
        let last = self.rows.saturating_sub(1);
        let cur = self.selected.unwrap_or(0);
        let a = action;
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
        cx.node.add_action(accesskit::Action::Focus);
        // Rows on screen, plus the selection, as virtual children.
        let first = (self.scroll / ROW_HEIGHT) as usize;
        let mut rows: Vec<usize> = (first..(first + 60).min(self.rows)).collect();
        if let Some(s) = self.selected
            && !rows.contains(&s)
        {
            rows.push(s);
        }
        for row in rows {
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            n.set_label((self.row_text)(row));
            n.set_selected(self.selected == Some(row));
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
