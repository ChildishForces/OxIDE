//! OpenIDEA's Sync Commits popup (D-320), and the same list for Compare
//! with… and Show Diff with Working Tree: a popup under the branch widget
//! with a header ("Incoming commits"), the rows (sections with a count;
//! commits as their short hash, subject, author and time; or files as
//! their status and path), and a footer button (Open in Git Log). ↑/↓
//! move, Enter or a double-click chooses, Escape closes.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_render::{Color, Icon, Quad, Rect, TextStyle};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage, Style,
};
use oxide_ui::kit::widgets::{Button, Hairline, Label, Panel, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, actions,
};
use oxide_ui::theme;

const BG: oxide_ui::theme::Token = oxide_ui::theme::MENU;
const BORDER: oxide_ui::theme::Token = oxide_ui::theme::MENU_BORDER;
const STRONG: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT;
const MUTED: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_MUTED;
const SUBTLE: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_SUBTLE;
const SELECTED: oxide_ui::theme::Token = oxide_ui::theme::LIST_SELECTION;
const HOVER: oxide_ui::theme::Token = oxide_ui::theme::HOVER;
const LIST_MAX: f32 = 320.0;

fn row_h() -> f32 {
    if theme::compact() { 20.0 } else { 22.0 }
}

/// A row.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A heading: incoming (`Some(true)`), outgoing, or neither; its
    /// title and how many rows it heads.
    Section {
        incoming: Option<bool>,
        title: String,
        count: usize,
    },
    Commit(oxide_git::Commit),
    /// A file's status letter and path.
    File {
        status: char,
        path: String,
    },
}

impl Item {
    fn selectable(&self) -> bool {
        !matches!(self, Item::Section { .. })
    }
}

/// What the popup reports.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A row chosen (Enter, a double-click), or the footer's button
    /// pressed with it selected.
    Chosen(usize),
    Footer(Option<usize>),
}

#[derive(Default)]
struct Shared {
    items: Vec<Item>,
    active: Option<usize>,
    chosen: Option<usize>,
    footer: bool,
    close: bool,
    now: i64,
    /// The list, whose scroll view follows the keys (D-1141).
    list: Option<WidgetId>,
}

/// The box: OpenIDEA's surface, and the keys.
struct CommitsBox {
    shared: Rc<RefCell<Shared>>,
    width: f32,
}

impl Widget for CommitsBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(self.width),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(
            Quad::fill(
                Rect::new(b.x, b.y + 6.0, b.w, b.h),
                oxide_ui::theme::SHADOW.get(),
            )
            .rounded(10.0)
            .blur(14.0),
        );
        cx.scene.quad(
            Quad::fill(b, BG.get())
                .rounded(10.0)
                .border(1.0, BORDER.get()),
        );
    }

    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        30.0
    }

    /// With no rows to focus, the box takes the keys (Escape).
    fn accepts_focus(&self) -> bool {
        true
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let mut s = self.shared.borrow_mut();
        let sel: Vec<usize> = (0..s.items.len())
            .filter(|&i| s.items[i].selectable())
            .collect();
        let at = s.active.and_then(|a| sel.iter().position(|&x| x == a));
        if *action == actions::MOVE_DOWN || *action == actions::MOVE_UP {
            if !sel.is_empty() {
                let n = sel.len() as i32;
                let d = if *action == actions::MOVE_DOWN { 1 } else { -1 };
                let to = at.map_or(0, |a| (a as i32 + d).rem_euclid(n));
                s.active = Some(sel[to as usize]);
                // The row shown in the list's scroll view (D-1141).
                if let Some(list) = s.list
                    && let Some(f) = cx.widget_frame(list)
                {
                    let h = row_h();
                    let y = f.y + sel[to as usize] as f32 * h;
                    cx.reveal_rect_in(list, Rect::new(f.x, y, 1.0, h));
                }
            }
        } else if *action == actions::INSERT_NEWLINE {
            s.chosen = s.active;
        } else if *action == actions::CANCEL {
            s.close = true;
        } else {
            return false;
        }
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_UP,
            actions::MOVE_DOWN,
            actions::INSERT_NEWLINE,
            actions::CANCEL,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
    }

    oxide_ui::impl_as_any!();
}

/// The rows.
struct CommitList {
    shared: Rc<RefCell<Shared>>,
    hover: Option<usize>,
    bounds: Rect,
}

fn status_color(c: char) -> Color {
    match c {
        'A' => oxide_ui::theme::VCS_ADDED.get(),
        'D' => oxide_ui::theme::VCS_DELETED.get(),
        _ => oxide_ui::theme::VCS_MODIFIED.get(),
    }
}

impl Widget for CommitList {
    fn style(&self) -> Style {
        let n = self.shared.borrow().items.len() as f32;
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(n * row_h()),
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = self.shared.borrow();
        let scale = cx.scale;
        let clip = cx.scene.current_clip();
        let h = row_h();
        let ui = ui_style(13.0);
        let mono = TextStyle {
            family: theme::MONO_FONT.into(),
            size: 12.0,
            line_height: 1.2,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let mid = |y: f32, lh: f32| ((y + (h - lh) / 2.0) * scale).round() / scale;
        for (i, item) in s.items.iter().enumerate() {
            let y = b.y + i as f32 * h;
            if y + h < clip.y || y > clip.y + clip.h {
                continue;
            }
            let r = Rect::new(b.x + 6.0, y, b.w - 12.0, h);
            if s.active == Some(i) {
                cx.scene.quad(Quad::fill(r, SELECTED.get()).rounded(5.0));
            } else if self.hover == Some(i) && item.selectable() {
                cx.scene.quad(Quad::fill(r, HOVER.get()).rounded(5.0));
            }
            let x0 = r.x + 8.0;
            let right = r.x + r.w - 8.0;
            let paint = |cx: &mut DrawCx,
                         text: &str,
                         color: Color,
                         style: &TextStyle,
                         x: f32,
                         max: f32|
             -> f32 {
                let l = cx.text.shape_line(text, &[], color, style, scale);
                let w = (l.width / scale).min(max.max(0.0));
                cx.scene.push_clip(Rect::new(x, y, w, h));
                cx.text
                    .paint_line(cx.scene, &l, (x, mid(y, l.height / scale)));
                cx.scene.pop_clip();
                l.width / scale
            };
            match item {
                Item::Section {
                    incoming,
                    title,
                    count,
                } => {
                    let mut x = x0;
                    if let Some(inc) = incoming {
                        let icon: &Icon = if *inc {
                            oxide_ui::icons::vcs_incoming()
                        } else {
                            oxide_ui::icons::vcs_outgoing()
                        };
                        cx.text
                            .paint_icon(cx.scene, icon, (x, mid(y, 12.0)), 12.0, 1.0);
                        x += 12.0 + 6.0;
                    }
                    paint(cx, title, MUTED.get(), &ui_style(12.0), x, right - x - 40.0);
                    let small = TextStyle {
                        size: 11.0,
                        ..mono.clone()
                    };
                    let c =
                        cx.text
                            .shape_line(&count.to_string(), &[], SUBTLE.get(), &small, scale);
                    cx.text.paint_line(
                        cx.scene,
                        &c,
                        (right - c.width / scale, mid(y, c.height / scale)),
                    );
                }
                Item::Commit(c) => {
                    // Hash, subject (cut at 72 characters), author, time.
                    let time = oxide_git::when(c.time, c.offset, s.now);
                    let time_w = 110.0;
                    let author_w = 120.0;
                    let tx = right - time_w;
                    let ax = tx - 8.0 - author_w;
                    paint(cx, &c.id[..c.id.len().min(8)], MUTED.get(), &mono, x0, 64.0);
                    let sx = x0 + 72.0;
                    let mut subject: String =
                        c.summary.split_whitespace().collect::<Vec<_>>().join(" ");
                    if subject.chars().count() > 72 {
                        subject = subject.chars().take(72).collect::<String>() + "…";
                    }
                    paint(cx, &subject, STRONG.get(), &ui, sx, ax - 8.0 - sx);
                    paint(cx, &c.author, MUTED.get(), &ui, ax, author_w);
                    paint(cx, &time, MUTED.get(), &ui, tx, time_w);
                }
                Item::File { status, path } => {
                    paint(
                        cx,
                        &status.to_string(),
                        status_color(*status),
                        &mono,
                        x0,
                        12.0,
                    );
                    paint(cx, path, STRONG.get(), &ui, x0 + 20.0, right - x0 - 20.0);
                }
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let n = self.shared.borrow().items.len();
        let at = |pos: (f32, f32), b: Rect| {
            let i = ((pos.1 - b.y) / row_h()).floor();
            (i >= 0.0 && (i as usize) < n).then_some(i as usize)
        };
        match event {
            Event::MouseMoved { pos } => {
                let i = at(*pos, self.bounds);
                if i != self.hover {
                    self.hover = i;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                self.hover = None;
                cx.set_needs_display();
                false
            }
            Event::MouseDown {
                pos, click_count, ..
            } => {
                if let Some(i) = at(*pos, self.bounds) {
                    let mut s = self.shared.borrow_mut();
                    if s.items[i].selectable() {
                        s.active = Some(i);
                        if *click_count >= 2 {
                            s.chosen = Some(i);
                        }
                    }
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
    }

    oxide_ui::impl_as_any!();
}

/// An open list popup.
pub struct CommitsPopup {
    pub overlay: WidgetId,
    shared: Rc<RefCell<Shared>>,
}

impl CommitsPopup {
    /// Open under `anchor` (`width` wide): `title`, then `items` (or
    /// `empty` when there are none), and `footer`'s button.
    pub fn open(
        tree: &mut WidgetTree,
        anchor: Rect,
        width: f32,
        title: &str,
        items: Vec<Item>,
        empty: &str,
        footer: Option<&str>,
    ) -> Self {
        let first = items.iter().position(Item::selectable);
        let n = items.len();
        let shared = Rc::new(RefCell::new(Shared {
            items,
            active: first,
            now: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64),
            ..Default::default()
        }));
        let overlay = tree.show_overlay(
            CommitsBox {
                shared: shared.clone(),
                width,
            },
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 4.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        // A dropdown: scaling and fading in and out (D-1139).
        tree.animate_overlay(overlay);
        let pad = |v: f32| LengthPercentage::length(v);
        let header = tree.add_child(
            overlay,
            Panel::new(Style {
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(12.0),
                    right: pad(12.0),
                    top: pad(8.0),
                    bottom: pad(8.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(header, Label::new(title).color(STRONG).bold());
        tree.add_child(overlay, Hairline(BORDER.into()));
        let body = tree.add_child(
            overlay,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::auto(),
                    height: if n == 0 {
                        Dimension::auto()
                    } else {
                        Dimension::length((n as f32 * row_h()).min(LIST_MAX) + 8.0)
                    },
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(0.0),
                    right: pad(0.0),
                    top: pad(4.0),
                    bottom: pad(4.0),
                },
                ..Default::default()
            }),
        );
        let list = if n == 0 {
            let note = tree.add_child(
                body,
                Panel::new(Style {
                    padding: oxide_ui::kit::taffy::Rect {
                        left: pad(12.0),
                        right: pad(12.0),
                        top: pad(12.0),
                        bottom: pad(12.0),
                    },
                    ..Default::default()
                }),
            );
            tree.add_child(note, Label::new(empty).color(SUBTLE));
            None
        } else {
            let (_, doc) = scroll_view(tree, body, Style::default());
            Some(tree.add_child(
                doc,
                CommitList {
                    shared: shared.clone(),
                    hover: None,
                    bounds: Rect::default(),
                },
            ))
        };
        shared.borrow_mut().list = list;
        if let Some(f) = footer {
            tree.add_child(overlay, Hairline(BORDER.into()));
            let row = tree.add_child(
                overlay,
                Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::FLEX_END,
                    align_items: AlignItems::CENTER,
                    flex_shrink: 0.0,
                    padding: oxide_ui::kit::taffy::Rect {
                        left: pad(12.0),
                        right: pad(12.0),
                        top: pad(8.0),
                        bottom: pad(8.0),
                    },
                    ..Default::default()
                }),
            );
            let s = shared.clone();
            tree.add_child(
                row,
                Button::new(f)
                    .icon(oxide_ui::icons::general_history().clone())
                    .on_click(move |_| s.borrow_mut().footer = true),
            );
        }
        tree.set_focus(list.or(Some(overlay)));
        Self { overlay, shared }
    }

    pub fn is_open(&self, tree: &WidgetTree) -> bool {
        tree.is_overlay(self.overlay)
    }

    pub fn item(&self, i: usize) -> Option<Item> {
        self.shared.borrow().items.get(i).cloned()
    }

    /// Each frame: what was chosen (the popup closes then), or `None`.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Outcome> {
        let mut s = self.shared.borrow_mut();
        let out = if let Some(i) = s.chosen.take() {
            Some(Outcome::Chosen(i))
        } else if std::mem::take(&mut s.footer) {
            Some(Outcome::Footer(s.active))
        } else if s.close {
            drop(s);
            tree.close_overlay(self.overlay);
            return None;
        } else {
            None
        };
        drop(s);
        if out.is_some() {
            tree.close_overlay(self.overlay);
        }
        let f = tree.frame(self.overlay);
        tree.invalidate(f);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str, s: &str) -> Item {
        Item::Commit(oxide_git::Commit {
            id: id.into(),
            summary: s.into(),
            author: "A".into(),
            ..Default::default()
        })
    }

    /// Sections aren't selectable; ↓ wraps past them; Enter chooses;
    /// Escape closes.
    #[test]
    fn rows_are_chosen_with_the_keys() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let items = vec![
            Item::Section {
                incoming: Some(true),
                title: "Incoming commits".into(),
                count: 1,
            },
            commit("aaaaaaaa1", "Fix it"),
            Item::Section {
                incoming: Some(false),
                title: "Outgoing commits".into(),
                count: 1,
            },
            commit("bbbbbbbb2", "Add it"),
        ];
        let mut p = CommitsPopup::open(
            &mut tree,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            560.0,
            "Incoming and outgoing commits",
            items,
            "No commits",
            Some("Open in Git Log"),
        );
        assert_eq!(p.shared.borrow().active, Some(1));
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(p.shared.borrow().active, Some(3));
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(p.shared.borrow().active, Some(1), "wraps");
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(p.sync(&mut tree), Some(Outcome::Chosen(1)));
        assert!(!p.is_open(&tree));
        let mut p = CommitsPopup::open(
            &mut tree,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            560.0,
            "x",
            Vec::new(),
            "Up to date with origin/main",
            None,
        );
        tree.perform_action(&actions::CANCEL);
        assert_eq!(p.sync(&mut tree), None);
        assert!(!p.is_open(&tree));
    }
}
