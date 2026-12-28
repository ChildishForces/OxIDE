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

use std::path::PathBuf;

use oxide_render::{Icon, Rect};
use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
use oxide_ui::kit::{EventCx, WidgetId};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};
use oxide_vcs::Branches;

use crate::branches::model::{self, Act, Memory, MenuItem, Op, Row, RowKind};
use crate::branches::popup::{Outcome, icon_of};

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
    /// Every group and folder opened (`true`) or closed.
    Expand(bool),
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

/// The pane's model (D-433): the branches, what's remembered, the
/// search, the menu open; shown by a `TreeView` (`view`, `sync_view`), so
/// it draws, scrolls and keys as every tree does (indent guides, the
/// rounded selection).
#[derive(Default)]
pub struct BranchPane {
    /// Another system's branches: what only Git does isn't offered.
    pub shared_only: bool,
    branches: Branches,
    memory: Memory,
    query: String,
    /// The tree shown and each node's row (by node id; the root none).
    tree: Option<FileTree>,
    nodes: Vec<Option<PaneRow>>,
    /// The selected row's key (kept across rebuilds).
    selected: Option<String>,
    /// Whether the view has its groups opened yet.
    opened: bool,
    /// Built again since the view last took it.
    dirty: bool,
    /// The menu open: its overlay, choice, and operations.
    menu: Option<Menu>,
}

pub type Pane = Rc<RefCell<BranchPane>>;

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

impl BranchPane {
    /// New branches and remembered choices (favorites).
    pub fn set(&mut self, b: &Branches, memory: &Memory) {
        if *b == self.branches && *memory == self.memory {
            return;
        }
        self.memory = memory.clone();
        self.branches = b.clone();
        self.dirty = true;
    }

    /// What the field narrows it to.
    pub fn set_query(&mut self, q: &str) {
        if q != self.query {
            self.query = q.to_string();
            self.dirty = true;
        }
    }

    /// The selected branch: its name, whether it's remote, whether it's
    /// the current one.
    pub fn selected_branch(&self) -> Option<(String, bool, bool)> {
        let k = self.selected.as_ref()?;
        match self.nodes.iter().flatten().find(|r| &key(r) == k)? {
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

    /// The menu open, taken out to see whether something was chosen (put
    /// it back with `put_menu` while it's open).
    pub fn take_menu(&mut self) -> Option<Menu> {
        self.menu.take()
    }

    pub fn put_menu(&mut self, menu: Menu) {
        self.menu = Some(menu);
    }

    /// Every row, every group and folder open (the view opens and closes
    /// them), as a tree: HEAD, then Local and Remote.
    fn build(&mut self) -> FileTree {
        let mut memory = self.memory.clone();
        loop {
            let rows = pane_rows(&self.branches, &memory, &self.query);
            let mut more = false;
            for r in &rows {
                if let PaneRow::Row(r) = r
                    && let Some((k, false)) = model::toggle_key(r)
                {
                    memory.expanded.insert(k, true);
                    more = true;
                }
            }
            if !more {
                return self.tree_of(rows);
            }
        }
    }

    fn tree_of(&mut self, rows: Vec<PaneRow>) -> FileTree {
        let mut nodes = vec![Node {
            name: "".into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }];
        self.nodes = vec![None];
        // Open nodes above the row being added: (row depth, node).
        let mut stack: Vec<(u16, u32)> = Vec::new();
        for row in rows {
            let depth = match &row {
                PaneRow::Head => 0,
                PaneRow::Row(r) => r.depth(),
            };
            while stack.last().is_some_and(|&(d, _)| d >= depth) {
                stack.pop();
            }
            let parent = stack.last().map_or(0, |&(_, n)| n);
            let id = nodes.len() as u32;
            let is_dir = matches!(
                &row,
                PaneRow::Row(Row {
                    kind: RowKind::Group { .. } | RowKind::Folder { .. },
                    ..
                })
            );
            nodes.push(Node {
                name: match &row {
                    PaneRow::Head => "HEAD (Current Branch)".into(),
                    PaneRow::Row(r) => r.label().into(),
                },
                parent,
                children: Vec::new(),
                is_dir,
                depth: nodes[parent as usize].depth + 1,
                kind: None,
                unloaded: false,
                member: None,
                nested: false,
            });
            nodes[parent as usize].children.push(id);
            if is_dir {
                stack.push((depth, id));
            }
            self.nodes.push(Some(row));
        }
        let tree = FileTree {
            root: PathBuf::new(),
            nodes,
            mounts: Vec::new(),
        };
        self.tree = Some(tree.clone());
        tree
    }

    /// The branch menu (the popup's) for `node`, at `at`.
    fn show_menu(&mut self, cx: &mut EventCx, node: u32, at: (f32, f32)) {
        let Some(Some(PaneRow::Row(r))) = self.nodes.get(node as usize) else {
            return;
        };
        if !matches!(r.kind, RowKind::Branch { .. }) {
            return;
        }
        let items = model::menu_for(!self.shared_only, &r.kind, &self.branches, &self.memory);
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
                window: Default::default(),
            },
        );
        self.menu = Some((menu, chosen, ops));
    }

    /// Node `node` selected by a click or keys: the log follows a branch
    /// (HEAD: the current one).
    fn selected_node(&mut self, events: &PaneEvents, node: u32) {
        let Some(Some(row)) = self.nodes.get(node as usize) else {
            return;
        };
        self.selected = Some(key(row));
        let filter = match row {
            PaneRow::Head => self
                .branches
                .current
                .clone()
                .unwrap_or_else(|| "HEAD".into()),
            PaneRow::Row(Row {
                kind: RowKind::Branch { name, .. },
                ..
            }) => name.clone(),
            _ => return,
        };
        events.borrow_mut().push(PaneEvent::Filter(Some(filter)));
    }
}

/// The tree that shows `pane`: a click or keys on a branch filter the
/// log, a right-click opens its menu.
pub fn view(pane: &Pane, events: &PaneEvents) -> TreeView {
    let (p, e) = (pane.clone(), events.clone());
    let (p2, e2) = (pane.clone(), events.clone());
    let mut view = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![Node {
            name: "".into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }],
        mounts: Vec::new(),
    })
    .expanding()
    .on_select(move |_, node| p.borrow_mut().selected_node(&e, node))
    .on_menu(move |cx, path, at| {
        let mut pane = p2.borrow_mut();
        let node = pane.tree.as_ref().and_then(|t| t.find(&path));
        if let Some(n) = node {
            pane.selected_node(&e2, n);
            pane.show_menu(cx, n, at);
        }
    });
    view.set_hide_root(true);
    // As the Build window's tree: room above and below the rows as beside
    // a selected one's highlight.
    view.set_inset_top(3.0);
    view.set_inset_bottom(3.0);
    view
}

/// The view caught up with the pane, if it changed: its rows, icons and
/// counts; Local and Remote open the first time, everything while
/// searching; the selection kept. Whether it changed (repaint it).
pub fn sync_view(pane: &Pane, view: &mut TreeView) -> bool {
    let mut p = pane.borrow_mut();
    if !std::mem::take(&mut p.dirty) {
        return false;
    }
    let tree = p.build();
    let n = tree.nodes.len();
    let mut icons: Vec<Option<Icon>> = vec![None; n];
    let mut iconless = vec![false; n];
    let mut details: Vec<Option<Vec<String>>> = vec![None; n];
    for (i, row) in p.nodes.iter().enumerate() {
        match row {
            Some(PaneRow::Head) => iconless[i] = true,
            Some(PaneRow::Row(r)) => match &r.kind {
                RowKind::Group { .. } => iconless[i] = true,
                RowKind::Branch {
                    current,
                    favorite,
                    ahead,
                    behind,
                    ..
                } => {
                    icons[i] = Some(
                        if *current {
                            oxide_ui::icons::vcs_current_branch()
                        } else if *favorite {
                            oxide_ui::icons::vcs_favorite()
                        } else {
                            oxide_ui::icons::vcs_branch()
                        }
                        .clone(),
                    );
                    // ↙ behind, ↗ ahead, as IntelliJ's: the arrow 2 px
                    // before the count (a detail's lead, D-437).
                    if *ahead > 0 || *behind > 0 {
                        let count = |n: u32, arrow: &str| {
                            if n > 0 {
                                format!("{arrow}\t{n}")
                            } else {
                                String::new()
                            }
                        };
                        details[i] = Some(vec![count(*behind, "↙"), count(*ahead, "↗")]);
                    }
                }
                RowKind::Tag { .. } => icons[i] = Some(oxide_ui::icons::vcs_tag().clone()),
                _ => {}
            },
            None => {}
        }
    }
    view.set_tree(tree);
    view.set_node_icons(icons);
    view.set_iconless(iconless);
    view.set_node_details(details);
    view.set_detail_colors(vec![
        Some(theme::LINK.into()),
        Some(theme::VCS_ADDED.into()),
    ]);
    if !p.query.trim().is_empty() {
        view.expand_all();
    } else if !p.opened && view.row_count() > 0 {
        // Local and Remote open, as RustRover's.
        p.opened = true;
        for row in (0..view.row_count()).rev() {
            let node = view.node_at(row) as usize;
            if matches!(
                p.nodes.get(node),
                Some(Some(PaneRow::Row(Row {
                    kind: RowKind::Group { .. },
                    ..
                })))
            ) {
                view.set_expanded(row, true);
            }
        }
    }
    // The selection where it was, by its key.
    if let Some(k) = &p.selected
        && let Some(node) = p
            .nodes
            .iter()
            .position(|r| r.as_ref().is_some_and(|r| &key(r) == k))
    {
        view.select_node(node as u32);
    }
    true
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
    use oxide_vcs::BranchRef;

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

    /// The pane as a tree (D-433): HEAD and the groups at the top, a
    /// folder holding its branches, every group and folder there to open
    /// in the view; the counts as the rows' details; the menu's node found
    /// by its path.
    #[test]
    fn the_pane_is_a_tree() {
        let pane: Pane = Rc::default();
        pane.borrow_mut().set(&branches(), &Memory::default());
        let mut view = view(&pane, &Rc::default());
        assert!(sync_view(&pane, &mut view));
        assert!(!sync_view(&pane, &mut view), "built only when changed");
        let p = pane.borrow();
        let t = p.tree.as_ref().unwrap();
        let top: Vec<&str> = t.nodes[0]
            .children
            .iter()
            .map(|&c| &*t.nodes[c as usize].name)
            .collect();
        assert_eq!(top, ["HEAD (Current Branch)", "Local", "Remote"]);
        let agent = t.find(std::path::Path::new("Local/oxide/agent-1")).unwrap();
        assert!(matches!(
            &p.nodes[agent as usize],
            Some(PaneRow::Row(Row { kind: RowKind::Branch { name, .. }, .. })) if name == "oxide/agent-1"
        ));
        let phase = t.find(std::path::Path::new("Local/phase-1")).unwrap();
        assert_eq!(
            view.node_details()[phase as usize],
            Some(vec![String::new(), "↗\t88".to_string()])
        );
        // Local and Remote open; the folder closed.
        let shown: Vec<&str> = (0..view.row_count())
            .map(|r| view.node_name(view.node_at(r)).unwrap())
            .collect();
        assert!(shown.contains(&"main") && shown.contains(&"oxide"));
        assert!(!shown.contains(&"agent-1"));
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
