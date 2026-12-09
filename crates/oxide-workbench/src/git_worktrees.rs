//! The Git window's Worktrees (D-428), IntelliJ's: the repository's
//! worktrees (`git worktree list`), the main one first, each with its
//! folder, branch and commit. A toolbar makes a new one, removes or opens
//! the selected one (in a window of its own), and refreshes the list.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_git::worktree::Listed;
use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, Style};
use oxide_ui::kit::widgets::{IconBar, Panel, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

const ROW: f32 = 24.0;
const PAD: f32 = 10.0;
/// The Branch and Commit columns' widths.
const BRANCH_W: f32 = 320.0;
const COMMIT_W: f32 = 90.0;

/// What the page asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Refresh,
    /// New Worktree…: ask for a branch, then make it.
    New,
    Remove(PathBuf),
    Open(PathBuf),
    /// S19: a row's menu (its folder, at this point), Lock, Unlock,
    /// Prune, and a pull request's review.
    Menu(PathBuf, (f32, f32)),
    Lock(PathBuf),
    Unlock(PathBuf),
    Prune,
    Review(u64),
}

pub type Requests = Rc<RefCell<Vec<Request>>>;

/// The toolbar's buttons, in order.
const NEW: usize = 0;
const REMOVE: usize = 1;
const OPEN: usize = 2;
const REFRESH: usize = 3;

pub struct WorktreeList {
    items: Vec<Listed>,
    /// The error the last list gave, shown instead.
    error: Option<String>,
    selected: Option<usize>,
    /// Each row's folder, branch and commit, shaped at a scale.
    shaped: Vec<Option<(f32, [ShapedLine; 3])>>,
    requests: Requests,
    /// The toolbar, to enable its buttons for the selection.
    bar: Option<WidgetId>,
    /// Pull requests by branch (S19): number and title, shown on the row.
    prs: std::collections::HashMap<String, (u64, String)>,
}

impl WorktreeList {
    fn new(requests: Requests) -> Self {
        Self {
            items: Vec::new(),
            error: None,
            selected: None,
            shaped: Vec::new(),
            requests,
            bar: None,
            prs: Default::default(),
        }
    }

    /// The list as git told it (through `tree.get_mut`, which measures it
    /// again); the selection kept on the same folder.
    pub fn set(&mut self, result: Result<Vec<Listed>, String>) {
        let was = self
            .selected
            .and_then(|i| self.items.get(i))
            .map(|w| w.path.clone());
        match result {
            Ok(items) => {
                self.items = items;
                self.error = None;
            }
            Err(e) => {
                self.items.clear();
                self.error = Some(e);
            }
        }
        self.selected = was.and_then(|p| self.items.iter().position(|w| w.path == p));
        self.shaped = vec![None; self.items.len()];
    }

    /// The branches' pull requests (S19); true if that changed.
    pub fn set_prs(&mut self, prs: std::collections::HashMap<String, (u64, String)>) -> bool {
        if prs == self.prs {
            return false;
        }
        self.prs = prs;
        self.shaped = vec![None; self.items.len()];
        true
    }

    /// The pull request of row `w`'s branch, if one's known.
    pub fn pr_of(&self, w: &Listed) -> Option<&(u64, String)> {
        self.prs.get(w.branch.as_deref()?)
    }

    pub fn selected(&self) -> Option<&Listed> {
        self.selected.and_then(|i| self.items.get(i))
    }

    fn select(&mut self, cx: &mut EventCx, i: Option<usize>) {
        if i == self.selected {
            return;
        }
        self.selected = i;
        cx.set_needs_display();
        self.sync_bar(cx);
    }

    /// Remove and Open need a selection; the main worktree can't go.
    fn sync_bar(&self, cx: &mut EventCx) {
        let Some(bar) = self.bar else { return };
        let sel = self.selected();
        let removable = sel.is_some_and(|w| !w.main);
        let openable = sel.is_some_and(|w| !w.prunable && !w.bare);
        if let Some(b) = cx.widget_mut::<IconBar>(bar) {
            let mut rects = Vec::new();
            rects.extend(b.set_enabled(REMOVE, removable));
            rects.extend(b.set_enabled(OPEN, openable));
            for r in rects {
                cx.invalidate(r);
            }
        }
    }

    fn row_at(&self, b: Rect, pos: (f32, f32)) -> Option<usize> {
        let i = ((pos.1 - b.y) / ROW).floor();
        (i >= 0.0 && (i as usize) < self.items.len()).then_some(i as usize)
    }
}

/// What a worktree's row says: its folder (and what's wrong with it), its
/// branch, its commit.
pub fn columns(w: &Listed) -> [String; 3] {
    let mut path = w.path.display().to_string();
    if w.main {
        path.push_str("  (main)");
    }
    if w.locked {
        path.push_str("  (locked)");
    }
    if w.prunable {
        path.push_str("  (missing)");
    }
    let branch = w.branch.clone().unwrap_or_else(|| "(detached)".to_string());
    let commit: String = w.head.chars().take(8).collect();
    [path, branch, commit]
}

impl Widget for WorktreeList {
    /// The selected row, for the scroll view it's laid out in to follow
    /// the keys (D-1141).
    fn selection_rect(&self) -> Option<oxide_render::Rect> {
        self.selected
            .map(|i| oxide_render::Rect::new(0.0, i as f32 * ROW, 1.0, ROW))
    }

    fn theme_changed(&mut self) {
        self.shaped = vec![None; self.items.len()];
    }

    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, (self.items.len().max(1)) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = ui_style(theme::UI_FONT_SIZE);
        if self.items.is_empty() {
            let msg = self.error.as_deref().unwrap_or("No worktrees");
            let l = cx
                .text
                .shape_line(msg, &[], theme::TEXT_MUTED.get(), &style, s);
            cx.text
                .paint_line(cx.scene, &l, (b.x + PAD, b.y + (ROW - l.height / s) / 2.0));
            return;
        }
        let commit_x = b.x + b.w - PAD - COMMIT_W;
        let branch_x = commit_x - BRANCH_W;
        for i in 0..self.items.len() {
            let r = Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW);
            if self.selected == Some(i) {
                let c = if cx.is_focused() {
                    theme::TREE_SELECTION
                } else {
                    theme::TREE_SELECTION_INACTIVE
                };
                cx.scene.quad(Quad::fill(r, c.get()));
            }
            if self.shaped[i].as_ref().is_none_or(|(sc, _)| *sc != s) {
                let w = &self.items[i];
                let [p, mut br, c] = columns(w);
                // Its pull request (S19).
                if let Some((n, title)) = self.pr_of(w) {
                    br = format!("{br}  #{n} {title}");
                }
                let muted = theme::UI_TEXT_SECONDARY.get();
                let main = if w.prunable {
                    theme::TEXT_MUTED.get()
                } else {
                    theme::UI_TEXT.get()
                };
                self.shaped[i] = Some((
                    s,
                    [
                        cx.text.shape_line(&p, &[], main, &style, s),
                        cx.text.shape_line(&br, &[], main, &style, s),
                        cx.text.shape_line(&c, &[], muted, &style, s),
                    ],
                ));
            }
            let [p, br, c] = &self.shaped[i].as_ref().unwrap().1;
            let y = ((r.y + (ROW - p.height / s) / 2.0) * s).round() / s;
            cx.scene
                .push_clip(Rect::new(b.x, r.y, (branch_x - 8.0 - b.x).max(0.0), ROW));
            cx.text.paint_line(cx.scene, p, (b.x + PAD, y));
            cx.scene.pop_clip();
            cx.scene
                .push_clip(Rect::new(branch_x, r.y, BRANCH_W - 8.0, ROW));
            cx.text.paint_line(cx.scene, br, (branch_x, y));
            cx.scene.pop_clip();
            cx.text.paint_line(cx.scene, c, (commit_x, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos,
                click_count,
                button,
            } => {
                cx.request_focus();
                let i = self.row_at(cx.bounds(), *pos);
                self.select(cx, i);
                // Its menu (S19).
                if (*button == winit::event::MouseButton::Right
                    || (cfg!(target_os = "macos") && cx.modifiers().control_key()))
                    && let Some(w) = self.selected()
                {
                    self.requests
                        .borrow_mut()
                        .push(Request::Menu(w.path.clone(), *pos));
                    return true;
                }
                if *click_count == 2
                    && let Some(w) = self.selected()
                    && !w.prunable
                {
                    self.requests
                        .borrow_mut()
                        .push(Request::Open(w.path.clone()));
                }
                true
            }
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.items.len();
        if n == 0 {
            return false;
        }
        if *action == actions::MOVE_DOWN {
            let i = self.selected.map_or(0, |i| (i + 1).min(n - 1));
            self.select(cx, Some(i));
        } else if *action == actions::MOVE_UP {
            let i = self.selected.map_or(0, |i| i.saturating_sub(1));
            self.select(cx, Some(i));
        } else if *action == actions::INSERT_NEWLINE {
            if let Some(w) = self.selected() {
                self.requests
                    .borrow_mut()
                    .push(Request::Open(w.path.clone()));
            }
        } else {
            return false;
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::INSERT_NEWLINE,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Worktrees");
        let b = cx.bounds;
        for (i, w) in self.items.iter().enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::ListItem);
            n.set_label(columns(w).join(", "));
            if self.selected == Some(i) {
                n.set_selected(true);
            }
            n.set_bounds(cx.rect(Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW)));
            cx.add_virtual_child(i as u32, n);
        }
    }

    oxide_ui::impl_as_any!();
}

/// The Worktrees page: the toolbar on the left, the list beside it.
/// Returns the page and the list.
pub fn page(tree: &mut WidgetTree, requests: Requests) -> (WidgetId, WidgetId) {
    let page = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Row,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }));
    let (r, list_cell) = (
        requests.clone(),
        Rc::new(std::cell::Cell::new(None::<WidgetId>)),
    );
    let lc = list_cell.clone();
    let mut bar = IconBar::new(vec![
        (
            oxide_ui::icons::general_add().clone(),
            "New Worktree…".into(),
        ),
        (
            oxide_ui::icons::general_remove().clone(),
            "Remove Worktree".into(),
        ),
        (
            oxide_ui::icons::locate().clone(),
            "Open in New Window".into(),
        ),
        (oxide_ui::icons::refresh().clone(), "Refresh".into()),
    ])
    .vertical()
    .small_hover()
    .groups(&[3, 1])
    .on_click(move |cx, i| {
        let sel = lc
            .get()
            .and_then(|l| cx.widget_mut::<WorktreeList>(l))
            .and_then(|l| l.selected().map(|w| w.path.clone()));
        let req = match (i, sel) {
            (NEW, _) => Request::New,
            (REMOVE, Some(p)) => Request::Remove(p),
            (OPEN, Some(p)) => Request::Open(p),
            (REFRESH, _) => Request::Refresh,
            _ => return,
        };
        r.borrow_mut().push(req);
    });
    bar.set_enabled(REMOVE, false);
    bar.set_enabled(OPEN, false);
    let bar_box = crate::log::toolbar_box(tree, page);
    let bar = tree.add_child(bar_box, bar);
    crate::build::hairline(tree, page, true);
    let (_, doc) = scroll_view(
        tree,
        page,
        Style {
            flex_grow: 1.0,
            ..Default::default()
        },
    );
    let mut list = WorktreeList::new(requests);
    list.bar = Some(bar);
    let list = tree.add_child(doc, list);
    list_cell.set(Some(list));
    (page, list)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row says where, which branch and which commit; the main one, a
    /// locked one and a missing one say so; a detached one has no branch.
    #[test]
    fn rows_say_what_each_worktree_is() {
        let w = Listed {
            path: "/w/a".into(),
            branch: None,
            head: "0123456789abcdef".into(),
            main: false,
            locked: true,
            prunable: true,
            bare: false,
        };
        let [p, b, c] = columns(&w);
        assert_eq!(p, "/w/a  (locked)  (missing)");
        assert_eq!(b, "(detached)");
        assert_eq!(c, "01234567");
    }
}
