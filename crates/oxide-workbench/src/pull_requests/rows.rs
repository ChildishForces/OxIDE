//! The Pull Requests window's list (D-1151): a rounded item for each pull
//! request, its state as a coloured dot, its title (cut with "…" when
//! it's too long) with the lines it adds and removes at the right, and
//! under them its number, author and when it last changed. It sits in a
//! `ScrollView`; selecting a row with the keys reveals it.

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, Size, Style};
use oxide_ui::kit::widgets::{elide, ui_style};
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, actions};
use oxide_ui::theme::{self, Token};

/// A row's height, and its item's inset within it.
const ROW: f32 = 54.0;
const INSET_X: f32 = 6.0;
const INSET_Y: f32 = 2.0;
/// The list's room above its first row and below its last.
const PAD: f32 = 4.0;
/// The text's start, after the state's dot.
const TEXT_X: f32 = 30.0;
const RIGHT_PAD: f32 = 12.0;

/// What a row shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub title: String,
    /// "#7 · ann · updated 3 days ago".
    pub sub: String,
    /// `Open`, `Draft`, `Merged` or `Closed`.
    pub status: &'static str,
    pub lines: Option<(u64, u64)>,
}

impl Item {
    fn dot(&self) -> Token {
        match self.status {
            "Merged" => theme::PR_MERGED,
            "Closed" => theme::PR_CLOSED,
            "Draft" => theme::PR_DRAFT,
            _ => theme::PR_OPEN,
        }
    }
}

type OnRow = Box<dyn FnMut(&mut EventCx, usize)>;

/// A row's text, shaped at a scale for a width: the title (cut to fit),
/// the line under it, and the counts.
struct Shaped {
    scale: f32,
    width: f32,
    title: ShapedLine,
    sub: ShapedLine,
    added: Option<ShapedLine>,
    removed: Option<ShapedLine>,
}

pub struct PrRows {
    items: Vec<Item>,
    pub selected: Option<usize>,
    hover: Option<usize>,
    on_select: Option<OnRow>,
    on_activate: Option<OnRow>,
    shaped: Vec<Option<Shaped>>,
}

impl PrRows {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            selected: None,
            hover: None,
            on_select: None,
            on_activate: None,
            shaped: Vec::new(),
        }
    }

    pub fn on_select(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_select = Some(Box::new(f));
        self
    }

    /// Enter or a double-click on a row.
    pub fn on_activate(mut self, f: impl FnMut(&mut EventCx, usize) + 'static) -> Self {
        self.on_activate = Some(Box::new(f));
        self
    }

    /// New rows (reached through `get_mut`, so it's measured again).
    pub fn set_items(&mut self, items: Vec<Item>) {
        if items != self.items {
            self.shaped = (0..items.len()).map(|_| None).collect();
            self.items = items;
        }
        self.hover = None;
    }

    fn row_rect(&self, b: Rect, i: usize) -> Rect {
        Rect::new(b.x, b.y + PAD + i as f32 * ROW, b.w, ROW)
    }

    fn item_rect(&self, b: Rect, i: usize) -> Rect {
        let r = self.row_rect(b, i);
        Rect::new(
            r.x + INSET_X,
            r.y + INSET_Y,
            (r.w - 2.0 * INSET_X).max(0.0),
            r.h - 2.0 * INSET_Y,
        )
    }

    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        let i = ((y - b.y - PAD) / ROW).floor();
        (i >= 0.0 && (i as usize) < self.items.len()).then_some(i as usize)
    }

    fn set_hover(&mut self, cx: &mut EventCx, row: Option<usize>) {
        if row == self.hover {
            return;
        }
        let b = cx.bounds();
        for r in [self.hover, row].into_iter().flatten() {
            cx.set_needs_display_in(self.row_rect(b, r));
        }
        self.hover = row;
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        let b = cx.bounds();
        if self.selected != Some(row) {
            for r in [self.selected, Some(row)].into_iter().flatten() {
                cx.set_needs_display_in(self.row_rect(b, r));
            }
            self.selected = Some(row);
            if let Some(f) = &mut self.on_select {
                f(cx, row);
            }
            cx.accessibility_changed();
        }
        cx.reveal_rect(self.row_rect(b, row));
    }

    /// Row `i`'s text, shaped for an item `w` wide.
    fn shape(&mut self, text: &mut oxide_render::TextSystem, i: usize, w: f32, s: f32) {
        if self.shaped[i]
            .as_ref()
            .is_some_and(|x| x.scale == s && x.width == w)
        {
            return;
        }
        let it = &self.items[i];
        let style = ui_style(theme::UI_FONT_SIZE);
        let small = ui_style(theme::UI_FONT_SIZE - 1.0);
        let (added, removed) = match it.lines {
            Some((a, d)) => (
                Some(text.shape_line(&format!("+{a}"), &[], theme::AGENT_ADDED.get(), &small, s)),
                Some(text.shape_line(
                    &format!("\u{2212}{d}"),
                    &[],
                    theme::AGENT_REMOVED.get(),
                    &small,
                    s,
                )),
            ),
            None => (None, None),
        };
        let counts = added.as_ref().map_or(0.0, |l| l.width / s)
            + removed.as_ref().map_or(0.0, |l| l.width / s + 6.0);
        let mut bold = style.clone();
        bold.weight = 600.0;
        let room =
            (w - TEXT_X - RIGHT_PAD - if counts > 0.0 { counts + 12.0 } else { 0.0 }).max(0.0);
        let title = fit(text, &it.title, room, theme::UI_TEXT.get(), &bold, s);
        let sub = fit(
            text,
            &it.sub,
            (w - TEXT_X - RIGHT_PAD).max(0.0),
            theme::TEXT_MUTED.get(),
            &small,
            s,
        );
        self.shaped[i] = Some(Shaped {
            scale: s,
            width: w,
            title,
            sub,
            added,
            removed,
        });
    }
}

/// `t` shaped, cut with "…" only if it's wider than `width`.
fn fit(
    text: &mut oxide_render::TextSystem,
    t: &str,
    width: f32,
    color: oxide_render::Color,
    style: &oxide_render::TextStyle,
    s: f32,
) -> ShapedLine {
    let whole = text.shape_line(t, &[], color, style, s);
    if whole.width / s <= width {
        whole
    } else {
        elide(text, t, width, color, false, style, s)
    }
}

impl Widget for PrRows {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        (
            width.unwrap_or(0.0),
            2.0 * PAD + self.items.len() as f32 * ROW,
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let focused = cx.is_focused() && cx.is_window_focused();
        let snap = |v: f32| (v * s).round() / s;
        for i in 0..self.items.len() {
            let row = self.row_rect(b, i);
            if !cx.scene.shows(row) {
                continue;
            }
            let r = self.item_rect(b, i);
            let fill = if self.selected == Some(i) {
                Some(if focused {
                    theme::TREE_SELECTION
                } else {
                    theme::TREE_SELECTION_INACTIVE
                })
            } else if self.hover == Some(i) {
                Some(theme::LIST_HOVER)
            } else {
                None
            };
            if let Some(f) = fill {
                cx.scene.quad(Quad::fill(r, f.get()).rounded(6.0));
            }
            self.shape(cx.text, i, r.w, s);
            let Some(sh) = &self.shaped[i] else { continue };
            let line1 = r.y + 17.0;
            let line2 = r.y + r.h - 16.0;
            // The state: a dot level with the title.
            let dot = 8.0;
            cx.scene.quad(
                Quad::fill(
                    Rect::new(r.x + 12.0, snap(line1 - dot / 2.0), dot, dot),
                    self.items[i].dot().get(),
                )
                .rounded(dot / 2.0),
            );
            let mid = |l: &ShapedLine, y: f32| snap(y - l.height / s / 2.0);
            cx.text
                .paint_line(cx.scene, &sh.title, (r.x + TEXT_X, mid(&sh.title, line1)));
            cx.text
                .paint_line(cx.scene, &sh.sub, (r.x + TEXT_X, mid(&sh.sub, line2)));
            // The counts at the right, level with the title.
            let mut x = r.x + r.w - RIGHT_PAD;
            if let Some(l) = &sh.removed {
                x -= l.width / s;
                cx.text.paint_line(cx.scene, l, (snap(x), mid(l, line1)));
                x -= 6.0;
            }
            if let Some(l) = &sh.added {
                x -= l.width / s;
                cx.text.paint_line(cx.scene, l, (snap(x), mid(l, line1)));
            }
        }
    }

    fn theme_changed(&mut self) {
        self.shaped.iter_mut().for_each(|x| *x = None);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseDown {
                pos, click_count, ..
            } => {
                cx.request_focus();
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
        use actions::*;
        let n = self.items.len();
        if *action == INSERT_NEWLINE {
            if let (Some(row), Some(f)) = (self.selected, &mut self.on_activate) {
                f(cx, row);
                return true;
            }
            return false;
        }
        if n == 0 {
            return false;
        }
        let (last, cur) = (n - 1, self.selected.unwrap_or(0));
        let page = ((cx.bounds().h / ROW) as usize).clamp(1, 10);
        let target = if *action == MOVE_DOWN {
            if self.selected.is_none() {
                0
            } else {
                (cur + 1).min(last)
            }
        } else if *action == MOVE_UP {
            cur.saturating_sub(1)
        } else if *action == PAGE_DOWN {
            (cur + page).min(last)
        } else if *action == PAGE_UP {
            cur.saturating_sub(page)
        } else if *action == MOVE_TO_BEGINNING_OF_DOCUMENT {
            0
        } else if *action == MOVE_TO_END_OF_DOCUMENT {
            last
        } else {
            return false;
        };
        self.select(cx, target);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        use actions::*;
        if *action == INSERT_NEWLINE {
            return self.on_activate.is_some() && self.selected.is_some();
        }
        [
            MOVE_DOWN,
            MOVE_UP,
            PAGE_DOWN,
            PAGE_UP,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_DOCUMENT,
        ]
        .contains(action)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        cx.node.set_label("Pull requests");
        cx.node.set_size_of_set(self.items.len());
        cx.node.add_action(accesskit::Action::Focus);
        for (i, it) in self.items.iter().enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            let lines = it
                .lines
                .map(|(a, d)| format!(", {a} lines added, {d} removed"))
                .unwrap_or_default();
            n.set_label(format!("{}, {}, {}{lines}", it.title, it.status, it.sub));
            n.set_selected(self.selected == Some(i));
            n.set_position_in_set(i + 1);
            n.set_size_of_set(self.items.len());
            n.add_action(accesskit::Action::Click);
            cx.add_virtual_child(i as u32, n);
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

    oxide_ui::impl_as_any!();
}
