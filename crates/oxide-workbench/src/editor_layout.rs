//! Editor groups' commands and layout (S23), IntelliJ's: Open in Right
//! Split (⇧⏎ in the Project view), Move To and Open in Opposite Group,
//! Unsplit All, Stretch Editor to Left, Right, Top and Bottom, a tab
//! dragged to a group's edge splitting it there, and the arrangement of
//! splits and editor windows remembered with the project.
//!
//! A saved arrangement is a tree: a split (`axis`, its sized pane's
//! `size` and side, then `a` and `b`, its leading and trailing sides) or
//! a group (`files`, from the project's root where they're in it, and
//! the `active` one).

use std::path::{Path, PathBuf};

use oxide_editor::EditorView;
use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::FlexDirection;
use oxide_ui::kit::widgets::{
    Axis, pane_size, set_pane_size, sized_trailing, split_axis, split_contents,
};
use oxide_ui::kit::{Action, DrawCx, WidgetId, WidgetTree};
use oxide_ui::theme;
use serde_json::{Value, json};

use crate::Workbench;

pub const OPEN_IN_RIGHT_SPLIT: Action = Action::new("editor.openInRightSplit");
pub const MOVE_TO_OPPOSITE_GROUP: Action = Action::new("editor.moveToOppositeGroup");
pub const OPEN_IN_OPPOSITE_GROUP: Action = Action::new("editor.openInOppositeGroup");
pub const UNSPLIT_ALL: Action = Action::new("editor.unsplitAll");
/// Stretch Editor to Left, Right, Top and Bottom.
pub const STRETCH_EDITOR: [Action; 4] = [
    Action::new("editor.stretchToLeft"),
    Action::new("editor.stretchToRight"),
    Action::new("editor.stretchToTop"),
    Action::new("editor.stretchToBottom"),
];
/// How far a stretch moves a splitter.
const STEP: f32 = 20.0;
/// The share of a group's width or height, from an edge, a tab dropped in
/// splits it on that side.
const EDGE: f32 = 0.25;

/// Where a dragged tab would split a group: its island, the direction,
/// whether the new group goes before it, and the half it would take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeDrop {
    pub container: WidgetId,
    pub direction: FlexDirection,
    pub before: bool,
    pub rect: Rect,
}

/// The half of a group a dragged tab would split off, while it's over
/// that edge.
pub(crate) struct SplitHint {
    size: (f32, f32),
}

impl oxide_ui::kit::Widget for SplitHint {
    fn style(&self) -> oxide_ui::kit::taffy::Style {
        use oxide_ui::kit::taffy::{Dimension, Size, Style};
        Style {
            size: Size {
                width: Dimension::length(self.size.0),
                height: Dimension::length(self.size.1),
            },
            ..Default::default()
        }
    }

    fn hit_testable(&self) -> bool {
        false
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let accent = theme::ACCENT.get();
        cx.scene.quad(
            Quad::fill(b, oxide_render::Color { a: 0.18, ..accent })
                .rounded(theme::metrics().island_radius)
                .border(2.0, accent),
        );
    }

    oxide_ui::impl_as_any!();
}

impl Workbench {
    /// S23's group commands; `None` if `action` isn't one.
    pub(crate) fn editor_layout_action(
        &mut self,
        tree: &mut WidgetTree,
        action: &Action,
    ) -> Option<bool> {
        if *action == OPEN_IN_RIGHT_SPLIT {
            let path = self.project_selected_file(tree)?;
            return Some(self.open_in_right_split(tree, &path));
        }
        if *action == MOVE_TO_OPPOSITE_GROUP || *action == OPEN_IN_OPPOSITE_GROUP {
            return Some(self.tab_to_opposite_group(tree, *action == MOVE_TO_OPPOSITE_GROUP));
        }
        if *action == UNSPLIT_ALL {
            return Some(self.unsplit_all(tree));
        }
        if let Some(d) = STRETCH_EDITOR.iter().position(|a| a == action) {
            return Some(self.stretch_editor(tree, d));
        }
        None
    }

    /// Whether S23's group commands apply now (from what the last frame
    /// saw: `layout_seen`); `None` if not one.
    pub(crate) fn editor_layout_validate(&self, action: &Action) -> Option<bool> {
        let (docked, project) = self.layout_seen;
        if *action == OPEN_IN_RIGHT_SPLIT {
            return Some(project);
        }
        if *action == MOVE_TO_OPPOSITE_GROUP || *action == OPEN_IN_OPPOSITE_GROUP {
            return Some(
                docked == 2
                    && self.editors.active().is_some()
                    && !self.is_window_group(self.editors.container),
            );
        }
        if *action == UNSPLIT_ALL {
            return Some(docked > 1);
        }
        if STRETCH_EDITOR.contains(action) {
            return Some(docked > 1);
        }
        None
    }

    /// Each frame: how many groups the IDE's window has, and whether the
    /// Project view has the focus (for validating; cheap: the splits only).
    pub(crate) fn see_layout(&mut self, tree: &mut WidgetTree) {
        let docked = self.group_order(tree).len();
        let project = self.project_tree_view(tree).is_some_and(|v| {
            tree.focused()
                .is_some_and(|f| tree.is_descendant_or_self(f, v))
        });
        self.layout_seen = (docked, project);
    }

    /// The one file selected in the Project view, while it has the focus.
    pub(crate) fn project_selected_file(&self, tree: &mut WidgetTree) -> Option<PathBuf> {
        let view = self.project_tree_view(tree)?;
        let focus = tree.focused()?;
        if !tree.is_descendant_or_self(focus, view) {
            return None;
        }
        let selected = tree
            .get_mut_quiet::<oxide_ui::tree::TreeView>(view)
            .map(|v| v.selected_paths())
            .unwrap_or_default();
        match selected.as_slice() {
            [p] if p.is_file() => Some(p.clone()),
            _ => None,
        }
    }

    /// Open `path` in the group right of the current one, or in a new
    /// split there.
    pub(crate) fn open_in_right_split(&mut self, tree: &mut WidgetTree, path: &Path) -> bool {
        let here = tree.frame(self.editors.container);
        let right = self
            .other_groups
            .iter()
            .enumerate()
            .filter(|(_, g)| !self.is_window_group(g.container))
            .map(|(i, g)| (i, tree.frame(g.container)))
            .filter(|(_, f)| {
                f.x >= here.x + here.w - 1.0 && f.y < here.y + here.h && f.y + f.h > here.y
            })
            .min_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.1.y.total_cmp(&b.1.y)))
            .map(|(i, _)| i);
        match right {
            Some(i) => self.switch_group(i),
            None => {
                let mut group = self.new_group(tree, FlexDirection::Row);
                std::mem::swap(&mut self.editors, &mut group);
                self.other_groups.push(group);
            }
        }
        if self.open(tree, path).is_err() {
            return false;
        }
        if let Some(d) = self.editors.active() {
            tree.set_focus(Some(d.editor));
        }
        true
    }

    /// With two groups, the current tab into the other: moved (out of
    /// this one), or opened there too. The other group is current then.
    fn tab_to_opposite_group(&mut self, tree: &mut WidgetTree, moving: bool) -> bool {
        let order = self.group_order(tree);
        if order.len() != 2 {
            return false;
        }
        let Some(other) = order.into_iter().find(|c| *c != self.editors.container) else {
            return false;
        };
        let Some(g) = self.other_groups.iter().position(|x| x.container == other) else {
            return false;
        };
        let Some(i) = self
            .editors
            .selected
            .filter(|&i| i < self.editors.docs.len())
        else {
            return false;
        };
        let path = self.editors.docs[i].path.clone();
        let is_view = tree
            .get_mut_quiet::<EditorView>(self.editors.docs[i].editor)
            .is_some();
        if moving || !is_view {
            // Moved (a diff or chat can't show twice: moved either way).
            let Some(doc) = self.editors.take(tree, i) else {
                return false;
            };
            let there = &mut self.other_groups[g];
            match there.position(&doc.path) {
                Some(j) if is_view => {
                    tree.remove(doc.host.unwrap_or(doc.editor));
                    there.select(tree, j);
                }
                _ => {
                    let icon = doc.icon.clone();
                    let j = there.put(tree, doc);
                    there.docs[j].icon = icon;
                    there.refresh_tabs(tree);
                }
            }
            let source = self.editors.container;
            self.switch_group(g);
            self.drop_if_empty(tree, source);
        } else {
            self.switch_group(g);
            let _ = self.open(tree, &path);
        }
        if let Some(d) = self.editors.active() {
            tree.set_focus(Some(d.editor));
        }
        true
    }

    /// The group whose island is `container`, if it's emptied and can go.
    fn drop_if_empty(&mut self, tree: &mut WidgetTree, container: WidgetId) {
        if let Some(k) = self
            .other_groups
            .iter()
            .position(|x| x.container == container && x.docs.is_empty())
            && self.group_can_go(tree, container)
        {
            let gone = self.other_groups.remove(k);
            self.drop_group(tree, gone);
        }
    }

    /// Every other group of the IDE's window closed (their tabs saved and
    /// closed, as Unsplit closes a group's), the current one kept.
    fn unsplit_all(&mut self, tree: &mut WidgetTree) -> bool {
        let keep = self.editors.container;
        let mut any = false;
        loop {
            let docked = self.group_order(tree);
            let Some(g) = self
                .other_groups
                .iter()
                .position(|x| x.container != keep && docked.contains(&x.container))
            else {
                break;
            };
            self.switch_group(g);
            if !self.unsplit(tree) {
                break;
            }
            any = true;
            if let Some(k) = self.other_groups.iter().position(|x| x.container == keep) {
                self.switch_group(k);
            }
        }
        if let Some(k) = self.other_groups.iter().position(|x| x.container == keep) {
            self.switch_group(k);
        }
        any
    }

    /// Stretch the current group towards `dir` (left, right, top, bottom):
    /// the nearest splitter on that side moves a step its way.
    fn stretch_editor(&mut self, tree: &mut WidgetTree, dir: usize) -> bool {
        let me = self.editors.container;
        let axis = if dir < 2 {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };
        // Left or up: a split it's the trailing side of; right or down,
        // the leading side.
        let want_trailing = dir == 0 || dir == 2;
        let mut up = tree.parent(me);
        while let Some(w) = up {
            if self.group_splits.contains(&w)
                && split_axis(tree, w) == Some(axis)
                && let Some((leading, trailing)) = split_contents(tree, w)
            {
                let on_side = if want_trailing {
                    tree.is_descendant_or_self(me, trailing)
                } else {
                    tree.is_descendant_or_self(me, leading)
                };
                if on_side {
                    let Some(now) = pane_size(tree, w) else {
                        return false;
                    };
                    let sized_is_trailing = sized_trailing(tree, w).unwrap_or(true);
                    // The leading side grows moving right or down.
                    let leading_grows = !want_trailing;
                    let d = if leading_grows == sized_is_trailing {
                        -STEP
                    } else {
                        STEP
                    };
                    let f = tree.frame(w);
                    let len = if axis == Axis::Horizontal { f.w } else { f.h };
                    let to = (now + d).clamp(
                        crate::GROUP_MIN,
                        (len - crate::GROUP_MIN).max(crate::GROUP_MIN),
                    );
                    set_pane_size(tree, w, to);
                    return true;
                }
            }
            if w == self.groups_box {
                break;
            }
            up = tree.parent(w);
        }
        self.notice = Some("Nothing to stretch the editor to that side".into());
        true
    }

    /// The edge of a group a tab dragged to `pos` would split (S23): a
    /// quarter of the group's width or height in from an edge, below its
    /// tab bar. Not the group the tab comes from when it's its only tab.
    pub(crate) fn edge_drop(&self, tree: &mut WidgetTree, pos: (f32, f32)) -> Option<EdgeDrop> {
        let groups = std::iter::once(&self.editors).chain(&self.other_groups);
        for g in groups {
            if g.container == self.editors.container && self.editors.docs.len() < 2 {
                continue;
            }
            let f = tree.frame(g.container);
            let bar = if tree.is_hidden(g.tab_bar) {
                0.0
            } else {
                tree.frame(g.tab_bar).h.min(f.h / 3.0)
            };
            let top = f.y + bar;
            if !(pos.0 >= f.x && pos.0 < f.x + f.w && pos.1 >= top && pos.1 < f.y + f.h) {
                continue;
            }
            let (fx, fy) = (
                (pos.0 - f.x) / f.w.max(1.0),
                (pos.1 - top) / (f.h - bar).max(1.0),
            );
            let half_w = (f.w / 2.0).round();
            let half_h = ((f.h - bar) / 2.0).round();
            let (direction, before, rect) = if fx < EDGE {
                (
                    FlexDirection::Row,
                    true,
                    Rect::new(f.x, top, half_w, f.h - bar),
                )
            } else if fx > 1.0 - EDGE {
                (
                    FlexDirection::Row,
                    false,
                    Rect::new(f.x + f.w - half_w, top, half_w, f.h - bar),
                )
            } else if fy < EDGE {
                (
                    FlexDirection::Column,
                    true,
                    Rect::new(f.x, top, f.w, half_h),
                )
            } else if fy > 1.0 - EDGE {
                (
                    FlexDirection::Column,
                    false,
                    Rect::new(f.x, top + (f.h - bar) - half_h, f.w, half_h),
                )
            } else {
                return None;
            };
            return Some(EdgeDrop {
                container: g.container,
                direction,
                before,
                rect,
            });
        }
        None
    }

    /// Show where a dragged tab would split (or nothing).
    pub(crate) fn show_split_hint(&mut self, tree: &mut WidgetTree, at: Option<Rect>) {
        match (at, self.split_hint) {
            (Some(r), Some((id, old))) if r == old => {
                let _ = id;
            }
            (Some(r), Some((id, _))) => {
                tree.close_overlay(id);
                self.split_hint = Some((self.open_split_hint(tree, r), r));
            }
            (Some(r), None) => self.split_hint = Some((self.open_split_hint(tree, r), r)),
            (None, Some((id, _))) => {
                tree.close_overlay(id);
                self.split_hint = None;
            }
            (None, None) => {}
        }
    }

    fn open_split_hint(&self, tree: &mut WidgetTree, r: Rect) -> WidgetId {
        tree.show_overlay(
            SplitHint { size: (r.w, r.h) },
            Rect::new(r.x, r.y, 0.0, 0.0),
            oxide_ui::kit::OverlayOptions {
                placement: oxide_ui::kit::Placement::At,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: false,
                window: oxide_ui::kit::OverlayWindow::InWindow,
            },
        )
    }

    /// The current group's tab `from` dropped on a group's edge: a new
    /// group on that side of it, with the tab (moved).
    pub(crate) fn split_by_drop(&mut self, tree: &mut WidgetTree, from: usize, e: EdgeDrop) {
        let source = self.editors.container;
        let Some(doc) = self.editors.take(tree, from) else {
            return;
        };
        if e.container != source
            && let Some(g) = self
                .other_groups
                .iter()
                .position(|x| x.container == e.container)
        {
            self.switch_group(g);
        }
        let mut group = self.new_group_at(tree, e.direction, e.before, None, true);
        let icon = doc.icon.clone();
        let j = group.put(tree, doc);
        group.docs[j].icon = icon;
        group.refresh_tabs(tree);
        std::mem::swap(&mut self.editors, &mut group);
        self.other_groups.push(group);
        if source != e.container {
            self.drop_if_empty(tree, source);
        }
        if let Some(d) = self.editors.active() {
            tree.set_focus(Some(d.editor));
        }
    }

    // ── Remembered with the project ─────────────────────────────────────

    /// The IDE window's arrangement of groups, and each editor window's
    /// frame and arrangement.
    pub(crate) fn capture_layout(&self, tree: &mut WidgetTree) -> (Value, Value) {
        let top = tree.children(self.groups_box).to_vec();
        let main = top
            .into_iter()
            .find(|c| self.group_splits.contains(c) || self.group_with(*c).is_some())
            .map_or(Value::Null, |c| self.layout_node(tree, c));
        let windows: Vec<Value> = self
            .editor_windows
            .iter()
            .map(|w| {
                let r = w.rect.get();
                json!({
                    "frame": [r.x, r.y, r.w, r.h],
                    "layout": self.window_root(tree, w.container).map_or(Value::Null, |c| self.layout_node(tree, c)),
                })
            })
            .collect();
        (main, Value::from(windows))
    }

    /// The top of a window's arrangement: its group, or the split holding
    /// it directly under the window.
    fn window_root(&self, tree: &WidgetTree, container: WidgetId) -> Option<WidgetId> {
        let overlay = self
            .editor_windows
            .iter()
            .find(|w| w.container == container)?
            .overlay;
        let mut at = container;
        loop {
            let up = tree.parent(at)?;
            if up == overlay {
                return Some(at);
            }
            at = up;
        }
    }

    fn group_with(&self, container: WidgetId) -> Option<&crate::editors::EditorArea> {
        std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .find(|g| g.container == container)
    }

    fn layout_node(&self, tree: &mut WidgetTree, w: WidgetId) -> Value {
        if let Some(g) = self.group_with(w) {
            let rel = |p: &Path| {
                p.strip_prefix(&self.root_dir)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .to_string()
            };
            let files: Vec<String> = g
                .docs
                .iter()
                .filter(|d| tree.get_mut_quiet::<EditorView>(d.editor).is_some())
                .map(|d| rel(&d.path))
                .collect();
            let active = g.active().map(|d| rel(&d.path));
            return json!({ "files": files, "active": active });
        }
        if self.group_splits.contains(&w)
            && let Some((a, b)) = split_contents(tree, w)
        {
            let axis = split_axis(tree, w).unwrap_or(Axis::Horizontal);
            let size = pane_size(tree, w).unwrap_or(0.0);
            let sized = if sized_trailing(tree, w).unwrap_or(true) {
                "trailing"
            } else {
                "leading"
            };
            return json!({
                "axis": if axis == Axis::Horizontal { "row" } else { "column" },
                "size": size,
                "sized": sized,
                "a": self.layout_node(tree, a),
                "b": self.layout_node(tree, b),
            });
        }
        // A split wrapper: what it holds.
        match tree.children(w).first().copied() {
            Some(c) => self.layout_node(tree, c),
            None => Value::Null,
        }
    }

    /// Rebuild a saved arrangement in the current group's place: its
    /// splits, and each group's files.
    pub(crate) fn restore_layout(&mut self, tree: &mut WidgetTree, node: &Value) {
        if let Some(files) = node["files"].as_array() {
            for f in files.iter().filter_map(Value::as_str) {
                let p = self.root_dir.join(f);
                if p.is_file() {
                    let _ = self.open(tree, &p);
                }
            }
            if let Some(a) = node["active"].as_str()
                && let Some(i) = self.editors.position(&self.root_dir.join(a))
            {
                self.editors.select(tree, i);
            }
            return;
        }
        let (Some(axis), a, b) = (node["axis"].as_str(), &node["a"], &node["b"]) else {
            return;
        };
        let direction = if axis == "column" {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        };
        let size = node["size"].as_f64().map(|s| s as f32).filter(|s| *s > 0.0);
        // The new group takes the sized side: before (leading) or after.
        let before = node["sized"].as_str() == Some("leading");
        let group = self.new_group_at(tree, direction, before, size, false);
        let new = group.container;
        self.other_groups.push(group);
        let (mine, theirs) = if before { (b, a) } else { (a, b) };
        self.restore_layout(tree, mine);
        let keep = self.editors.container;
        if let Some(k) = self.other_groups.iter().position(|g| g.container == new) {
            self.switch_group(k);
            self.restore_layout(tree, theirs);
        }
        if let Some(k) = self.other_groups.iter().position(|g| g.container == keep) {
            self.switch_group(k);
        }
    }

    /// Each saved editor window again, with its arrangement.
    pub(crate) fn restore_windows(&mut self, tree: &mut WidgetTree, windows: &Value) {
        let keep = self.editors.container;
        for w in windows.as_array().into_iter().flatten() {
            let frame: Vec<f32> = w["frame"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_f64().map(|x| x as f32))
                .collect();
            let rect = match frame.as_slice() {
                [x, y, w, h] => Rect::new(*x, *y, *w, *h),
                _ => continue,
            };
            self.new_window_group(tree, rect);
            self.restore_layout(tree, &w["layout"]);
            if self.editors.docs.is_empty() {
                let c = self.editors.container;
                self.close_group_of(tree, c);
            }
        }
        if let Some(k) = self.other_groups.iter().position(|g| g.container == keep) {
            self.switch_group(k);
        }
    }
}
