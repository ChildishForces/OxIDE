//! The Git window's branches (D-428), IntelliJ's Log "dashboard": a tree
//! of HEAD (the current branch), Local and Remote branches, grouped in
//! folders by prefix, the current one marked, favorites starred, each with
//! what it has that its upstream hasn't (↗) and the other way (↙). A
//! "Branch or tag" field above it narrows it (the Branches popup's rows,
//! D-318, without its actions, recent branches or tags). Selecting a
//! branch shows its history in the log; its menu has the popup's
//! operations. A toolbar beside it hides it, and runs the selected
//! branch's commonest operations.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_git::Branches;
use oxide_render::{Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{self as taffy, Dimension, Style};
use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, actions,
};
use oxide_ui::theme;
use winit::event::MouseButton;

use crate::branches::model::{self, Act, Memory, MenuItem, Op, Row, RowKind};
use crate::branches::popup::{Outcome, icon_of};

const ROW: f32 = 22.0;
const INDENT: f32 = 16.0;
const LEFT: f32 = 8.0;
const CHEVRON: f32 = 12.0;
const ICON: f32 = 16.0;

/// What the pane asks of the workbench and the log.
#[derive(Clone, Debug, PartialEq)]
pub enum PaneEvent {
    /// Show this branch's history (`None`: all).
    Filter(Option<String>),
    /// Select this branch's last commit in the log.
    Navigate(String),
    /// A branch operation or action, as the Branches popup's.
    Outcome(Outcome),
    /// The pane hidden or shown (its toolbar's first button).
    Toggle,
}

pub type PaneEvents = Rc<RefCell<Vec<PaneEvent>>>;

/// A branch's menu: its overlay, the choice, and each row's operation.
pub type Menu = (WidgetId, Rc<std::cell::Cell<Option<usize>>>, Vec<Op>);

/// A row of the pane: HEAD, or one of the popup's rows.
#[derive(Clone, Debug, PartialEq)]
pub enum PaneRow {
    Head,
    Row(Row),
}

/// The pane's tree.
pub struct BranchTree {
    branches: Branches,
    memory: Memory,
    query: String,
    rows: Vec<PaneRow>,
    /// The selected row's key (kept across rebuilds).
    selected: Option<String>,
    shaped: Vec<Option<(f32, ShapedLine, Vec<ShapedLine>)>>,
    events: PaneEvents,
    /// The menu open: its overlay, choice, and operations.
    menu: Option<Menu>,
}

/// What keeps a row selected across rebuilds.
fn key(r: &PaneRow) -> String {
    match r {
        PaneRow::Head => "head".into(),
        PaneRow::Row(r) => match &r.kind {
            RowKind::Group { group, .. } => format!("group:{}", group.title()),
            RowKind::Folder { key, .. } => key.clone(),
            RowKind::Branch { name, remote, .. } => format!("branch:{remote}:{name}"),
            RowKind::Tag { name } => format!("tag:{name}"),
            _ => String::new(),
        },
    }
}

/// The pane's rows for `b` and `query`: HEAD, then the popup's Local and
/// Remote rows (no actions, separators, recent branches or tags).
pub fn pane_rows(b: &Branches, memory: &Memory, query: &str) -> Vec<PaneRow> {
    let mut m = memory.clone();
    m.show_recent = false;
    m.show_tags = false;
    // Remote open unless closed by hand, as RustRover's.
    m.expanded.entry("group:remote".into()).or_insert(true);
    let rows = model::rows(&model::Input {
        branches: b,
        memory: &m,
        query,
        conflicts: false,
    });
    let mut out = Vec::new();
    if query.trim().is_empty() && b.head_commit.is_some() {
        out.push(PaneRow::Head);
    }
    out.extend(
        rows.into_iter()
            .filter(|r| !matches!(r.kind, RowKind::Action { .. } | RowKind::Separator))
            .map(PaneRow::Row),
    );
    out
}

impl BranchTree {
    pub fn new(events: PaneEvents) -> Self {
        Self {
            branches: Branches::default(),
            memory: Memory::default(),
            query: String::new(),
            rows: Vec::new(),
            selected: None,
            shaped: Vec::new(),
            events,
            menu: None,
        }
    }

    fn rebuild(&mut self) {
        self.rows = pane_rows(&self.branches, &self.memory, &self.query);
        self.shaped = vec![None; self.rows.len()];
    }

    /// New branches and remembered choices (favorites; the pane keeps its
    /// own open folders). Through `tree.get_mut` (measured again).
    pub fn set(&mut self, b: &Branches, memory: &Memory) {
        let expanded = std::mem::take(&mut self.memory.expanded);
        self.memory = memory.clone();
        self.memory.expanded = expanded;
        self.branches = b.clone();
        self.rebuild();
    }

    /// What the field narrows it to (through `tree.get_mut`).
    pub fn set_query(&mut self, q: &str) {
        if q != self.query {
            self.query = q.to_string();
            self.rebuild();
        }
    }

    /// Open (`true`) or close every group and folder (through `get_mut`).
    pub fn expand_all(&mut self, open: bool) {
        // Twice: a folder opened shows the folders in it.
        for _ in 0..4 {
            for r in &self.rows {
                if let PaneRow::Row(r) = r
                    && let Some((k, _)) = model::toggle_key(r)
                {
                    self.memory.expanded.insert(k, open);
                }
            }
            self.rebuild();
        }
    }

    fn selected_index(&self) -> Option<usize> {
        let k = self.selected.as_ref()?;
        self.rows.iter().position(|r| &key(r) == k)
    }

    /// The selected branch: its name and whether it's a remote one.
    pub fn selected_branch(&self) -> Option<(String, bool, bool)> {
        match &self.rows.get(self.selected_index()?)? {
            PaneRow::Head => self.branches.current.clone().map(|c| (c, false, true)),
            PaneRow::Row(Row {
                kind:
                    RowKind::Branch {
                        name,
                        remote,
                        current,
                        ..
                    },
                ..
            }) => Some((name.clone(), *remote, *current)),
            _ => None,
        }
    }

    fn select(&mut self, cx: &mut EventCx, i: usize) {
        let Some(row) = self.rows.get(i) else { return };
        let k = key(row);
        if self.selected.as_ref() != Some(&k) {
            self.selected = Some(k);
            cx.set_needs_display();
        }
        let filter = match row {
            PaneRow::Head => Some(
                self.branches
                    .current
                    .clone()
                    .unwrap_or_else(|| "HEAD".into()),
            ),
            PaneRow::Row(Row {
                kind: RowKind::Branch { name, .. },
                ..
            }) => Some(name.clone()),
            _ => return,
        };
        self.events.borrow_mut().push(PaneEvent::Filter(filter));
    }

    fn toggle(&mut self, cx: &mut EventCx, i: usize) {
        if let Some(PaneRow::Row(r)) = self.rows.get(i)
            && let Some((k, open)) = model::toggle_key(r)
        {
            self.memory.expanded.insert(k, !open);
            self.rebuild();
            cx.set_needs_measure();
            cx.set_needs_display();
        }
    }

    fn row_at(&self, b: Rect, pos: (f32, f32)) -> Option<usize> {
        let i = ((pos.1 - b.y) / ROW).floor();
        (i >= 0.0 && (i as usize) < self.rows.len()).then_some(i as usize)
    }

    fn depth(r: &PaneRow) -> u16 {
        match r {
            PaneRow::Head => 0,
            PaneRow::Row(r) => r.depth(),
        }
    }

    /// The branch menu (the popup's), at `at`.
    fn show_menu(&mut self, cx: &mut EventCx, i: usize, at: (f32, f32)) {
        let Some(PaneRow::Row(r)) = self.rows.get(i) else {
            return;
        };
        if !matches!(r.kind, RowKind::Branch { .. }) {
            return;
        }
        let items = model::menu(&r.kind, &self.branches, &self.memory);
        let mut ops = Vec::new();
        let entries: Vec<MenuEntry> = items
            .into_iter()
            .map(|m| match m {
                MenuItem::Separator => MenuEntry::Separator,
                MenuItem::Item {
                    title,
                    icon,
                    enabled,
                    danger,
                    op,
                } => {
                    let mut row = MenuRow::new(title, ops.len()).enabled(enabled);
                    if let Some(ic) = icon {
                        row = row.icon(icon_of(ic));
                    }
                    if danger {
                        row = row.danger();
                    }
                    ops.push(op);
                    row.into()
                }
            })
            .collect();
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = cx.show_overlay(
            ContextMenu::new(entries, chosen.clone()),
            Rect::new(at.0, at.1, 1.0, 1.0),
            oxide_ui::kit::OverlayOptions {
                placement: oxide_ui::kit::Placement::At,
                gap: 0.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
            },
        );
        self.menu = Some((menu, chosen, ops));
    }

    /// The branch menu open, taken out to see whether something was
    /// chosen (put it back with `put_menu` while it's open).
    pub fn take_menu(&mut self) -> Option<Menu> {
        self.menu.take()
    }

    pub fn put_menu(&mut self, menu: Menu) {
        self.menu = Some(menu);
    }
}

impl Widget for BranchTree {
    fn theme_changed(&mut self) {
        self.shaped = vec![None; self.rows.len()];
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (0.0, self.rows.len() as f32 * ROW + 4.0)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = ui_style(theme::UI_FONT_SIZE);
        let sel = self.selected_index();
        for i in 0..self.rows.len() {
            let r = Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW);
            if !cx.scene.shows(r) {
                continue;
            }
            let row = self.rows[i].clone();
            if sel == Some(i) {
                let c = if cx.is_focused() {
                    theme::TREE_SELECTION
                } else {
                    theme::TREE_SELECTION_INACTIVE
                };
                cx.scene.quad(Quad::fill(r, c.get()));
            }
            if self.shaped[i].as_ref().is_none_or(|(sc, ..)| *sc != s) {
                let label = match &row {
                    PaneRow::Head => "HEAD (Current Branch)".to_string(),
                    PaneRow::Row(r) => r.label().to_string(),
                };
                let line = cx
                    .text
                    .shape_line(&label, &[], theme::UI_TEXT.get(), &style, s);
                let mut counts = Vec::new();
                if let PaneRow::Row(Row {
                    kind: RowKind::Branch { ahead, behind, .. },
                    ..
                }) = &row
                {
                    for (n, c) in [(*behind, theme::LINK), (*ahead, theme::VCS_ADDED)] {
                        if n > 0 {
                            counts.push(cx.text.shape_line(
                                &n.to_string(),
                                &[],
                                c.get(),
                                &ui_style(11.0),
                                s,
                            ));
                        }
                    }
                }
                self.shaped[i] = Some((s, line, counts));
            }
            let mid = |h: f32| ((r.y + (ROW - h) / 2.0) * s).round() / s;
            let mut x = b.x + LEFT + Self::depth(&row) as f32 * INDENT;
            // Groups and folders: a chevron; HEAD and branches line up
            // with the groups' titles.
            let chevron = match &row {
                PaneRow::Row(Row {
                    kind: RowKind::Group { expanded, .. } | RowKind::Folder { expanded, .. },
                    ..
                }) => Some(*expanded),
                _ => None,
            };
            if let Some(open) = chevron {
                let ic = if open {
                    oxide_ui::icons::chevron_down()
                } else {
                    oxide_ui::icons::chevron_right()
                };
                cx.text
                    .paint_icon(cx.scene, ic, (x, mid(CHEVRON)), CHEVRON, 0.8);
            }
            x += CHEVRON + 2.0;
            let icon: Option<&Icon> = match &row {
                PaneRow::Head => None,
                PaneRow::Row(r) => match &r.kind {
                    RowKind::Folder { .. } => Some(oxide_ui::icons::folder()),
                    RowKind::Branch {
                        current, favorite, ..
                    } => Some(if *current {
                        oxide_ui::icons::vcs_current_branch()
                    } else if *favorite {
                        oxide_ui::icons::vcs_favorite()
                    } else {
                        oxide_ui::icons::vcs_branch()
                    }),
                    RowKind::Tag { .. } => Some(oxide_ui::icons::vcs_tag()),
                    _ => None,
                },
            };
            if let Some(ic) = icon {
                cx.text.paint_icon(cx.scene, ic, (x, mid(ICON)), ICON, 1.0);
                x += ICON + 4.0;
            }
            let (_, line, counts) = self.shaped[i].as_ref().unwrap();
            cx.text
                .paint_line(cx.scene, line, (x, mid(line.height / s)));
            x += line.width / s + 8.0;
            // ↙ behind, ↗ ahead, as IntelliJ's.
            let mut ci = counts.iter();
            if let PaneRow::Row(Row {
                kind: RowKind::Branch { ahead, behind, .. },
                ..
            }) = &row
            {
                for (n, ic) in [
                    (*behind, oxide_ui::icons::vcs_incoming()),
                    (*ahead, oxide_ui::icons::vcs_outgoing()),
                ] {
                    if n == 0 {
                        continue;
                    }
                    cx.text.paint_icon(cx.scene, ic, (x, mid(12.0)), 12.0, 1.0);
                    x += 13.0;
                    if let Some(c) = ci.next() {
                        cx.text.paint_line(cx.scene, c, (x, mid(c.height / s)));
                        x += c.width / s + 6.0;
                    }
                }
            }
        }
        if self.rows.is_empty() {
            let l = cx.text.shape_line(
                if self.query.trim().is_empty() {
                    "No branches"
                } else {
                    "No matching branches"
                },
                &[],
                theme::TEXT_MUTED.get(),
                &style,
                s,
            );
            cx.text
                .paint_line(cx.scene, &l, (b.x + LEFT + CHEVRON + 2.0, b.y + 4.0));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseDown {
                pos,
                button,
                click_count,
            } => {
                cx.request_focus();
                let Some(i) = self.row_at(b, *pos) else {
                    return true;
                };
                let row = self.rows[i].clone();
                let on_chevron = {
                    let x = b.x + LEFT + Self::depth(&row) as f32 * INDENT;
                    pos.0 < x + CHEVRON + 2.0
                };
                match button {
                    MouseButton::Right => {
                        self.select(cx, i);
                        self.show_menu(cx, i, *pos);
                    }
                    _ => {
                        let folder = matches!(
                            &row,
                            PaneRow::Row(Row {
                                kind: RowKind::Group { .. } | RowKind::Folder { .. },
                                ..
                            })
                        );
                        if folder && (on_chevron || *click_count == 2) {
                            self.toggle(cx, i);
                        }
                        self.select(cx, i);
                    }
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
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        let at = self.selected_index();
        if *action == actions::MOVE_DOWN {
            let i = at.map_or(0, |i| (i + 1).min(n - 1));
            self.select(cx, i);
        } else if *action == actions::MOVE_UP {
            let i = at.map_or(0, |i| i.saturating_sub(1));
            self.select(cx, i);
        } else if *action == actions::MOVE_RIGHT || *action == actions::MOVE_LEFT {
            let Some(i) = at else { return true };
            if let PaneRow::Row(r) = &self.rows[i]
                && let Some((_, open)) = model::toggle_key(r)
                && open == (*action == actions::MOVE_LEFT)
            {
                self.toggle(cx, i);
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
            actions::MOVE_LEFT,
            actions::MOVE_RIGHT,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tree);
        cx.node.set_label("Branches");
        let b = cx.bounds;
        let sel = self.selected_index();
        for (i, r) in self.rows.iter().enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::TreeItem);
            n.set_label(match r {
                PaneRow::Head => "HEAD (Current Branch)".to_string(),
                PaneRow::Row(r) => r.label().to_string(),
            });
            if sel == Some(i) {
                n.set_selected(true);
            }
            n.set_bounds(cx.rect(Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW)));
            cx.add_virtual_child(i as u32, n);
        }
    }

    oxide_ui::impl_as_any!();
}

/// The toolbar's buttons, top to bottom.
pub const HIDE: usize = 0;
pub const NEW: usize = 1;
pub const UPDATE: usize = 2;
pub const DELETE: usize = 3;
pub const COMPARE: usize = 4;
pub const FETCH: usize = 5;
pub const FAVORITE: usize = 6;
pub const NAVIGATE: usize = 7;
pub const EXPAND: usize = 8;
pub const COLLAPSE: usize = 9;

/// The toolbar's buttons: icon and name.
pub fn toolbar_buttons() -> Vec<(Icon, String)> {
    vec![
        (
            oxide_ui::icons::general_left().clone(),
            "Hide Branches".into(),
        ),
        (oxide_ui::icons::general_add().clone(), "New Branch…".into()),
        (
            oxide_ui::icons::vcs_update().clone(),
            "Update Selected".into(),
        ),
        (
            oxide_ui::icons::general_delete().clone(),
            "Delete Branch".into(),
        ),
        (
            oxide_ui::icons::vcs_diff().clone(),
            "Compare with Current".into(),
        ),
        (oxide_ui::icons::vcs_fetch().clone(), "Fetch".into()),
        (
            oxide_ui::icons::vcs_favorite().clone(),
            "Mark/Unmark As Favorite".into(),
        ),
        (
            oxide_ui::icons::locate().clone(),
            "Navigate Log to Branch Head".into(),
        ),
        (
            oxide_ui::icons::general_expand_all().clone(),
            "Expand All".into(),
        ),
        (
            oxide_ui::icons::general_collapse_all().clone(),
            "Collapse All".into(),
        ),
    ]
}

/// What toolbar button `i` does for the selected branch (`name`, remote,
/// current), if anything.
pub fn toolbar_event(i: usize, sel: Option<(String, bool, bool)>) -> Option<PaneEvent> {
    let ev = |o| Some(PaneEvent::Outcome(o));
    match (i, sel) {
        (HIDE, _) => Some(PaneEvent::Toggle),
        (NEW, _) => ev(Outcome::Run(Act::NewBranch)),
        (FETCH, _) => ev(Outcome::Fetch),
        (UPDATE, Some((name, _, current))) => ev(Outcome::Op(Op::Update { name, current })),
        (DELETE, Some((name, remote, false))) => ev(Outcome::Op(Op::Delete { name, remote })),
        (COMPARE, Some((name, _, false))) => ev(Outcome::Op(Op::Compare(name))),
        (FAVORITE, Some((name, _, _))) => ev(Outcome::Op(Op::Favorite { name })),
        (NAVIGATE, Some((name, _, _))) => Some(PaneEvent::Navigate(name)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_git::refs::BranchRef;

    fn branches() -> Branches {
        let r = |name: &str, remote: bool, ahead: u32| BranchRef {
            name: name.into(),
            remote,
            upstream: None,
            ahead,
            behind: 0,
            commit: "c".into(),
            time: 0,
        };
        Branches {
            current: Some("phase-1".into()),
            local: vec!["main".into(), "phase-1".into(), "oxide/agent-1".into()],
            remote: vec!["origin/main".into()],
            refs: vec![
                r("main", false, 13),
                r("phase-1", false, 88),
                r("oxide/agent-1", false, 0),
                r("origin/main", true, 0),
            ],
            tags: vec!["v1".into()],
            head_commit: Some("c".into()),
            ..Default::default()
        }
    }

    /// HEAD first, then Local and Remote: no actions, recent branches or
    /// tags; the current branch marked, counts kept; a search drops HEAD.
    #[test]
    fn the_pane_shows_head_local_and_remote() {
        let rows = pane_rows(&branches(), &Memory::default(), "");
        assert_eq!(rows[0], PaneRow::Head);
        let labels: Vec<String> = rows
            .iter()
            .filter_map(|r| match r {
                PaneRow::Row(r) => Some(r.label().to_string()),
                PaneRow::Head => None,
            })
            .collect();
        assert!(labels.contains(&"Local".to_string()));
        assert!(labels.contains(&"Remote".to_string()));
        assert!(!labels.contains(&"Recent".to_string()));
        assert!(!labels.iter().any(|l| l == "v1" || l == "Tags"));
        assert!(rows.iter().any(|r| matches!(r,
            PaneRow::Row(Row { kind: RowKind::Branch { name, current: true, ahead: 88, .. }, .. })
                if name == "phase-1")));
        let found = pane_rows(&branches(), &Memory::default(), "pha");
        assert!(!found.contains(&PaneRow::Head));
    }

    /// The toolbar acts on the selection: no deleting or comparing the
    /// current branch; New and Fetch need none.
    #[test]
    fn the_toolbar_acts_on_the_selected_branch() {
        let cur = Some(("phase-1".to_string(), false, true));
        assert_eq!(toolbar_event(DELETE, cur.clone()), None);
        assert_eq!(toolbar_event(COMPARE, cur.clone()), None);
        assert_eq!(
            toolbar_event(UPDATE, cur),
            Some(PaneEvent::Outcome(Outcome::Op(Op::Update {
                name: "phase-1".into(),
                current: true
            })))
        );
        let other = Some(("main".to_string(), false, false));
        assert!(matches!(
            toolbar_event(DELETE, other),
            Some(PaneEvent::Outcome(Outcome::Op(Op::Delete { .. })))
        ));
        assert_eq!(
            toolbar_event(NEW, None),
            Some(PaneEvent::Outcome(Outcome::Run(Act::NewBranch)))
        );
        assert_eq!(toolbar_event(DELETE, None), None);
    }
}
