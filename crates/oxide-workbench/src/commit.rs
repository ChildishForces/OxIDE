//! The Commit tool window (ADR 0007, D-154), IntelliJ's non-modal one
//! (⌘0, ⌘K to commit): its toolbar in the header (`commit_view`), the
//! changed files with checkboxes in two groups (Changes, ticked; Unversioned
//! Files, not), and under a divider that can be dragged, Amend, the message
//! (a bordered box filling the room) and Commit / Commit and Push. Double-
//! click or Enter on a file shows its diff.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::{Color, Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{
    Axis, Button, IconBar, Label, Panel, PopUpButton, ScrollView, Side, SplitOptions, Toggle,
    pane_size, scroll_view, set_pane_size, set_pane_visible, split, ui_style,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;
use oxide_vcs::{FileStatus, StatusKind};

use crate::change_view::{STEPS, Step};
use crate::{Anchor, ToolWindow};

/// What the window asks the workbench to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Commit {
        push: bool,
    },
    Rollback,
    Diff(PathBuf),
    Refresh,
    Amend(bool),
    /// The commit to amend chosen (S24): its row.
    AmendTarget(usize),
    /// Create Git Repository… (no repository yet; D-158).
    Init,
    /// Commit Message History (⌃M, D-651).
    History,
    /// Commit Options: the gear's popover (D-651).
    Options,
    /// Generate Commit Message: a coding agent writes one for the ticked
    /// changes (D-1077).
    Generate,
    /// One of the checks row's links, by its place (D-652).
    CheckLink(usize),
    /// A partly ticked file ticked whole (D-653): its selection cleared.
    Included(PathBuf),
    /// The staging area (D-655): stage or unstage these files, or open
    /// a file's diff (its staged changes, or its unstaged ones).
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    StageDiff(PathBuf, bool),
    /// A right-click (D-669): the files of the row (or the selection), the
    /// changelist it's on or in, and where.
    ListMenu {
        files: Vec<PathBuf>,
        list: Option<usize>,
        at: (f32, f32),
    },
    /// Show Ignored Files (S15), IntelliJ's view option: on or off.
    ShowIgnored(bool),
    /// The Merge Conflicts node's links (S15): the Conflicts dialog, and
    /// Abort for the operation that stopped.
    ResolveConflicts,
    AbortOperation,
    /// An ignored file opened (it has no diff); any file, with
    /// double-click set to Show Source (S24).
    Open(PathBuf),
    /// The toolbar's View Options (S24): its menu.
    ViewOptions,
    /// The current change's buttons.
    Change(Step),
}

/// Changelists (D-669), IntelliJ's: named groups of local changes; new
/// changes go to the active one, and a commit takes the ticked files
/// (the active list's, at first).
#[derive(Clone, Debug, PartialEq)]
pub struct Changelists {
    pub names: Vec<String>,
    pub active: usize,
    /// Each changed file's list (absolute paths).
    pub of: std::collections::HashMap<PathBuf, usize>,
}

impl Default for Changelists {
    fn default() -> Self {
        Self {
            names: vec!["Changes".into()],
            active: 0,
            of: Default::default(),
        }
    }
}

impl Changelists {
    /// The list `path` is on: its own, else the active one.
    fn list_of(&mut self, path: &std::path::Path) -> usize {
        let active = self.active;
        *self.of.entry(path.to_path_buf()).or_insert(active)
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "names": self.names,
            "active": self.active,
            "of": self.of.iter().map(|(p, i)| (p.to_string_lossy().into_owned(), *i)).collect::<std::collections::HashMap<_, _>>(),
        })
    }

    pub fn from_json(v: &serde_json::Value) -> Self {
        let names: Vec<String> = v["names"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|n| n.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if names.is_empty() {
            return Self::default();
        }
        let n = names.len();
        let of = v["of"]
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(p, i)| {
                        Some((PathBuf::from(p), (i.as_u64()? as usize).min(n - 1)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            active: (v["active"].as_u64().unwrap_or(0) as usize).min(n - 1),
            names,
            of,
        }
    }
}

pub type SharedLists = Rc<RefCell<Changelists>>;

/// What the checks row says (D-652): running checks, or what they
/// found, with links (Commit Anyway, Show details, Cancel…).
#[derive(Clone, Debug, PartialEq)]
pub struct ChecksRow {
    /// A warning (problems found), else progress.
    pub warning: bool,
    pub lines: Vec<String>,
    pub links: Vec<String>,
}

/// What the Git windows show without a repository (D-158): a line saying
/// so and Create Git Repository…, centred. Returns the panel (hidden once
/// there is one).
pub fn no_repository(
    tree: &mut WidgetTree,
    parent: WidgetId,
    on_create: impl FnMut(&mut EventCx) + 'static,
) -> WidgetId {
    use oxide_ui::kit::taffy::{AlignItems, JustifyContent};
    use oxide_ui::kit::widgets::Label;
    let panel = tree.add_child(
        parent,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(10.0),
                height: LengthPercentage::length(10.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(
        panel,
        Label::new("This project isn't in a Git repository").color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(
        panel,
        Button::new("Create Git Repository…").on_click(on_create),
    );
    panel
}

pub type Requests = Rc<RefCell<Vec<Request>>>;

const ROW: f32 = 24.0;
const BOX: f32 = 14.0;
const ICON: f32 = 16.0;
const CHECKED: oxide_ui::theme::Token = oxide_ui::theme::CHECKED;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    status: FileStatus,
    checked: bool,
    /// Only some of its changes are ticked, in its commit diff (D-653).
    partial: bool,
    group: Group,
}

/// What the Commit window's list shows, by what the repository's system
/// has. Each says its own groups and what a row does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// The changelists (D-669), each file with a checkbox.
    #[default]
    Changelists,
    /// The staging area (D-655): no checkboxes, and a Stage (+) or
    /// Unstage (−) button on the row under the mouse.
    StagingArea,
    /// The current change's files (ADR 0028), new ones apart; a checkbox
    /// says what Split and Squash take, so none's ticked to start.
    Change,
}

impl Layout {
    /// Whether its files have checkboxes.
    fn ticks(self) -> bool {
        self != Layout::StagingArea
    }

    /// Its groups, in the order they're shown: Merge Conflicts first
    /// (S15), as IntelliJ's. `lists`: how many changelists there are.
    fn groups(self, lists: usize) -> Vec<Group> {
        let mut all = vec![Group::Conflicts];
        match self {
            Layout::Changelists => {
                all.extend((0..lists).map(Group::List));
                all.push(Group::Unversioned);
            }
            Layout::StagingArea => {
                all.extend([Group::Staged, Group::Unstaged, Group::Untracked]);
            }
            Layout::Change => all.extend([Group::Changed, Group::New]),
        }
        all.push(Group::Ignored);
        all
    }
}

/// A group of the list's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
    /// Merge Conflicts (S15): resolved, not committed.
    Conflicts,
    /// A changelist, by its place.
    List(usize),
    Unversioned,
    /// The staging area's, IntelliJ's `stage.tree.node.*`.
    Staged,
    Unstaged,
    Untracked,
    /// The current change's.
    Changed,
    New,
    /// Ignored Files (S15), when shown.
    Ignored,
}

impl Group {
    /// Whether its files can be committed: ticked, or staged.
    fn commits(self) -> bool {
        !matches!(self, Group::Conflicts | Group::Ignored)
    }

    /// The changelist it is.
    fn list(self) -> Option<usize> {
        match self {
            Group::List(i) => Some(i),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Group(Group),
    /// A node of a group's files (Group By ▸ Repository, S16; Module and
    /// Directory, S24): the group, and its place in `nodes`.
    Node(Group, usize),
    /// An entry, by index.
    File(usize),
}

/// The changed files, grouped as the [`Layout`] says.
pub struct ChangesList {
    root: PathBuf,
    entries: Vec<Entry>,
    /// The groups closed.
    folded: std::collections::HashSet<Group>,
    lists: SharedLists,
    layout: Layout,
    hover: Option<usize>,
    rows: Vec<Row>,
    selected: Option<usize>,
    requests: Requests,
    icon_for: Rc<dyn Fn(&str) -> Icon>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
    /// Show Ignored Files (S15): the ignored files and folders, in a group
    /// of their own after the others, never ticked.
    ignored: Vec<PathBuf>,
    /// Which of them are folders (looked at when they arrive, not when
    /// drawn).
    ignored_dirs: std::collections::HashSet<PathBuf>,
    /// The operation that stopped on conflicts ("Merge", "Rebase"): the
    /// Merge Conflicts node offers to abort it (S15).
    operation: Option<String>,
    /// The Merge Conflicts node's links where last drawn (window px).
    links: Vec<(Rect, Request)>,
    /// Several Git roots, grouped by repository (S16): the roots, each
    /// group's files under a node per repository. Empty: no such nodes.
    repos: Vec<PathBuf>,
    /// The nodes closed: their group and key.
    closed: std::collections::HashSet<(Group, String)>,
    /// Group By ▸ Directory and ▸ Module (S24): directories, and the
    /// module roots (empty: off).
    by_dir: bool,
    modules: Vec<PathBuf>,
    /// The nodes as built, and each row's depth.
    nodes: Vec<NodeInfo>,
    depths: Vec<usize>,
    /// Double-click and Enter open the file, not its diff (S24).
    open_source: bool,
}

/// A node of a group's files (S24): what it is, its key (for being
/// closed), its label, and its files (entries, all under it).
#[derive(Clone, Debug)]
struct NodeInfo {
    kind: NodeKind,
    key: String,
    label: String,
    files: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NodeKind {
    Repo,
    Module,
    Dir,
}

fn is_conflicted(s: &FileStatus) -> bool {
    s.kind == StatusKind::Conflicted
}

fn is_ignored(s: &FileStatus) -> bool {
    s.kind == StatusKind::Ignored
}

fn is_unversioned(s: &FileStatus) -> bool {
    s.kind == StatusKind::Untracked
}

impl ChangesList {
    fn new(
        root: PathBuf,
        requests: Requests,
        icon_for: Rc<dyn Fn(&str) -> Icon>,
        lists: SharedLists,
    ) -> Self {
        let mut l = Self {
            root,
            entries: Vec::new(),
            folded: Default::default(),
            lists,
            layout: Layout::default(),
            hover: None,
            rows: Vec::new(),
            selected: None,
            requests,
            icon_for,
            shaped: Vec::new(),
            ignored: Vec::new(),
            ignored_dirs: Default::default(),
            operation: None,
            links: Vec::new(),
            repos: Vec::new(),
            closed: Default::default(),
            by_dir: false,
            modules: Vec::new(),
            nodes: Vec::new(),
            depths: Vec::new(),
            open_source: false,
        };
        l.rebuild_rows();
        l
    }

    /// The ignored files' entries, in their group.
    fn ignored_entries(&self) -> Vec<Entry> {
        self.ignored
            .iter()
            .map(|p| Entry {
                status: FileStatus {
                    path: p.clone(),
                    kind: StatusKind::Ignored,
                },
                checked: false,
                partial: false,
                group: Group::Ignored,
            })
            .collect()
    }

    /// Show Ignored Files (S15): these ignored files and folders (none:
    /// the option's off). Whether anything changed.
    fn set_ignored(&mut self, paths: Vec<PathBuf>) -> bool {
        if paths == self.ignored {
            return false;
        }
        self.ignored_dirs = paths.iter().filter(|p| p.is_dir()).cloned().collect();
        self.ignored = paths;
        let selected = self.selected_path();
        self.entries.retain(|e| !is_ignored(&e.status));
        let more = self.ignored_entries();
        self.entries.extend(more);
        self.rebuild_rows();
        self.selected = selected.and_then(|p| {
            self.rows
                .iter()
                .position(|r| matches!(r, Row::File(i) if self.entries[*i].status.path == p))
        });
        true
    }

    /// The group a row is, or is in.
    fn group_of(&self, row: usize) -> Option<Group> {
        Some(match self.rows.get(row)? {
            Row::Group(g) | Row::Node(g, _) => *g,
            Row::File(i) => self.entries[*i].group,
        })
    }

    /// Whether a row's files can be committed. Not Merge Conflicts (they're
    /// resolved) nor Ignored Files: no checkbox, no Stage button.
    fn row_commits(&self, row: usize) -> bool {
        self.group_of(row).is_some_and(Group::commits)
    }

    /// The operation stopped on conflicts (its word), for Abort.
    fn set_operation(&mut self, op: Option<String>) -> bool {
        if self.operation == op {
            return false;
        }
        self.operation = op;
        self.shaped.iter_mut().for_each(|s| *s = None);
        true
    }

    /// The group for a file, where there's no staging area.
    fn listed(layout: Layout, lists: &mut Changelists, f: &FileStatus) -> Group {
        if is_conflicted(f) {
            Group::Conflicts
        } else if is_ignored(f) {
            Group::Ignored
        } else if layout == Layout::Change {
            match f.kind {
                StatusKind::Added | StatusKind::Untracked => Group::New,
                _ => Group::Changed,
            }
        } else if is_unversioned(f) {
            Group::Unversioned
        } else {
            Group::List(lists.list_of(&f.path))
        }
    }

    /// New status: keeps each file's tick; new changes ticked, new
    /// unversioned files not (IntelliJ's defaults).
    fn set_status(&mut self, files: &[FileStatus]) -> bool {
        let mut lists = self.lists.borrow_mut();
        // Files no longer changed leave their lists (D-669).
        lists.of.retain(|p, _| files.iter().any(|f| f.path == *p));
        let active = Group::List(lists.active);
        let mut entries: Vec<Entry> = files
            .iter()
            .filter(|f| !is_ignored(f))
            .map(|f| {
                let group = Self::listed(self.layout, &mut lists, f);
                Entry {
                    // New: ticked on the active list (IntelliJ's defaults).
                    checked: self
                        .entries
                        .iter()
                        .find(|e| e.status.path == f.path)
                        .map_or(!is_unversioned(f) && group == active, |e| e.checked)
                        && !is_conflicted(f),
                    partial: self
                        .entries
                        .iter()
                        .find(|e| e.status.path == f.path)
                        .is_some_and(|e| e.partial),
                    group,
                    status: f.clone(),
                }
            })
            .collect();
        drop(lists);
        entries.extend(self.ignored_entries());
        if entries == self.entries {
            return false;
        }
        let selected = self.selected_path();
        self.entries = entries;
        self.rebuild_rows();
        self.selected = selected.and_then(|p| {
            self.rows
                .iter()
                .position(|r| matches!(r, Row::File(i) if self.entries[*i].status.path == p))
        });
        true
    }

    /// The staging area's files (D-655): a file with staged and unstaged
    /// changes is in both groups. Whether anything changed.
    fn set_stage(&mut self, files: &[oxide_vcs::StageEntry]) -> bool {
        let mut entries = Vec::new();
        for f in files {
            let mut add = |group: Group, kind: StatusKind| {
                entries.push(Entry {
                    status: FileStatus {
                        path: f.path.clone(),
                        kind,
                    },
                    checked: false,
                    partial: false,
                    group,
                });
            };
            if f.unmerged {
                add(Group::Conflicts, StatusKind::Conflicted);
            } else if f.untracked {
                add(Group::Untracked, StatusKind::Untracked);
            } else {
                if let Some(k) = f.staged {
                    add(Group::Staged, k);
                }
                if let Some(k) = f.unstaged {
                    add(Group::Unstaged, k);
                }
            }
        }
        entries.extend(self.ignored_entries());
        if entries == self.entries {
            return false;
        }
        self.entries = entries;
        self.rebuild_rows();
        if self.selected.is_some_and(|s| s >= self.rows.len()) {
            self.selected = None;
        }
        true
    }

    /// Another layout, empty until its files are given.
    fn set_layout(&mut self, layout: Layout) -> bool {
        if self.layout == layout {
            return false;
        }
        self.layout = layout;
        self.entries = self.ignored_entries();
        self.selected = None;
        self.rebuild_rows();
        true
    }

    /// The changelists changed (D-669): each file to its list again.
    fn regroup(&mut self) {
        if self.layout != Layout::Changelists {
            return;
        }
        let mut lists = self.lists.borrow_mut();
        for e in &mut self.entries {
            e.group = Self::listed(self.layout, &mut lists, &e.status);
        }
        drop(lists);
        self.rebuild_rows();
    }

    /// The repository `path` is in (S16): the deepest root holding it.
    fn repo_of(&self, path: &Path) -> usize {
        self.repos
            .iter()
            .enumerate()
            .filter(|(_, r)| path.starts_with(r))
            .max_by_key(|(_, r)| r.components().count())
            .map_or(0, |(i, _)| i)
    }

    /// Group by repository (S16): these roots (fewer than two: none).
    /// Whether anything changed.
    fn set_repos(&mut self, repos: Vec<PathBuf>) -> bool {
        let repos = if repos.len() > 1 { repos } else { Vec::new() };
        if self.repos == repos {
            return false;
        }
        self.repos = repos;
        self.rebuild_rows();
        true
    }

    /// A node's files.
    fn node_entries(&self, n: usize) -> impl Iterator<Item = &Entry> {
        self.nodes
            .get(n)
            .map(|nd| nd.files.as_slice())
            .unwrap_or_default()
            .iter()
            .map(move |&i| &self.entries[i])
    }

    /// Whether a node is open.
    fn node_open(&self, g: Group, n: usize) -> bool {
        self.nodes
            .get(n)
            .is_some_and(|nd| !self.closed.contains(&(g, nd.key.clone())))
    }

    /// Group By ▸ Directory and ▸ Module (S24). Whether anything changed.
    fn set_grouping(&mut self, by_dir: bool, modules: Vec<PathBuf>) -> bool {
        if self.by_dir == by_dir && self.modules == modules {
            return false;
        }
        self.by_dir = by_dir;
        self.modules = modules;
        self.rebuild_rows();
        true
    }

    /// The module `path` is in (S24): the deepest module root holding it.
    fn module_of(&self, path: &Path) -> Option<&PathBuf> {
        self.modules
            .iter()
            .filter(|m| path.starts_with(m))
            .max_by_key(|m| m.components().count())
    }

    /// A file's nodes, outermost first: its repository, its module, its
    /// folder (each as key, label, kind, the base its path shows from).
    fn levels(&self, path: &Path) -> Vec<(String, String, NodeKind, PathBuf)> {
        let mut out = Vec::new();
        let name = |p: &Path| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        let mut base = self.root.clone();
        if !self.repos.is_empty() {
            let r = &self.repos[self.repo_of(path)];
            out.push((r.display().to_string(), name(r), NodeKind::Repo, r.clone()));
            base = r.clone();
        }
        if let Some(m) = self.module_of(path) {
            out.push((
                format!("m:{}", m.display()),
                name(m),
                NodeKind::Module,
                m.clone(),
            ));
            base = m.clone();
        }
        if self.by_dir
            && let Some(dir) = path.parent()
            && let Ok(rel) = dir.strip_prefix(&base)
            && !rel.as_os_str().is_empty()
        {
            out.push((
                format!("d:{}", dir.display()),
                rel.display().to_string(),
                NodeKind::Dir,
                dir.to_path_buf(),
            ));
        }
        out
    }

    /// Group `g`'s `members` at `depth`, their nodes from `level` on.
    fn build(
        &mut self,
        g: Group,
        members: &[usize],
        level: usize,
        depth: usize,
        rows: &mut Vec<(Row, usize)>,
    ) {
        let mut loose = Vec::new();
        let mut nodes: Vec<(String, String, NodeKind, PathBuf, Vec<usize>)> = Vec::new();
        for &i in members {
            let lv = self.levels(&self.entries[i].status.path);
            match lv.into_iter().nth(level) {
                Some((key, label, kind, base)) => match nodes.iter_mut().find(|n| n.0 == key) {
                    Some(n) => n.4.push(i),
                    None => nodes.push((key, label, kind, base, vec![i])),
                },
                None => loose.push(i),
            }
        }
        nodes.sort_by(|a, b| a.1.cmp(&b.1));
        for (key, label, kind, base, files) in nodes {
            let n = self.nodes.len();
            let _ = base;
            self.nodes.push(NodeInfo {
                kind,
                key,
                label,
                files: files.clone(),
            });
            rows.push((Row::Node(g, n), depth));
            if self.node_open(g, n) {
                self.build(g, &files, level + 1, depth + 1, rows);
            }
        }
        rows.extend(loose.into_iter().map(|i| (Row::File(i), depth)));
    }

    fn rebuild_rows(&mut self) {
        let mut rows: Vec<(Row, usize)> = Vec::new();
        self.nodes.clear();
        let lists = self.lists.borrow().names.len();
        for g in self.layout.groups(lists) {
            let members: Vec<usize> = (0..self.entries.len())
                .filter(|&i| self.entries[i].group == g)
                .collect();
            // Changelists show even when empty, as IntelliJ's; the
            // other groups only with files.
            if members.is_empty() && g.list().is_none() {
                continue;
            }
            rows.push((Row::Group(g), 0));
            if self.folded.contains(&g) {
                continue;
            }
            // Its nodes (S16, S24): repository, module, folder.
            self.build(g, &members, 0, 1, &mut rows);
        }
        self.depths = rows.iter().map(|r| r.1).collect();
        self.rows = rows.into_iter().map(|r| r.0).collect();
        self.shaped = vec![None; self.rows.len()];
    }

    fn selected_path(&self) -> Option<PathBuf> {
        match self.rows.get(self.selected?)? {
            Row::File(i) => Some(self.entries[*i].status.path.clone()),
            Row::Group(_) | Row::Node(..) => None,
        }
    }

    /// A row's files, and whether they're staged (the staging area).
    fn row_files(&self, row: usize) -> (Vec<PathBuf>, bool) {
        let path = |e: &Entry| e.status.path.clone();
        let files = match self.rows.get(row) {
            Some(Row::File(i)) => vec![path(&self.entries[*i])],
            Some(Row::Group(g)) => {
                let of = self.entries.iter().filter(|e| e.group == *g);
                of.map(path).collect()
            }
            Some(Row::Node(_, n)) => self.node_entries(*n).map(path).collect(),
            None => Vec::new(),
        };
        (files, self.group_of(row) == Some(Group::Staged))
    }

    /// What opening an entry asks for: its file, or its diff.
    fn open_request(&self, i: usize) -> Request {
        let e = &self.entries[i];
        let p = e.status.path.clone();
        if is_ignored(&e.status) || self.open_source {
            return Request::Open(p);
        }
        match self.layout {
            Layout::Changelists | Layout::Change => Request::Diff(p),
            Layout::StagingArea => Request::StageDiff(p, e.group == Group::Staged),
        }
    }

    /// A row's Stage or Unstage button (the staging area), at its right.
    fn stage_button(&self, row: usize, b: Rect) -> Rect {
        Rect::new(
            b.x + b.w - 26.0,
            b.y + row as f32 * ROW + (ROW - 18.0) / 2.0,
            18.0,
            18.0,
        )
    }

    /// Stage or Unstage a row's files.
    fn stage_row(&mut self, row: usize) {
        let (files, staged) = self.row_files(row);
        if files.is_empty() {
            return;
        }
        if !self.row_commits(row) {
            return;
        }
        self.requests.borrow_mut().push(if staged {
            Request::Unstage(files)
        } else {
            Request::Stage(files)
        });
    }

    /// Tick `files` alone (those listed), as a commit of theirs takes
    /// them (D-1077). Whether any is listed.
    pub fn check_only(&mut self, files: &[PathBuf]) -> bool {
        let any = self.entries.iter().any(|e| files.contains(&e.status.path));
        if any {
            for e in &mut self.entries {
                e.checked = files.contains(&e.status.path);
                e.partial = false;
            }
            self.shaped.iter_mut().for_each(|s| *s = None);
        }
        any
    }

    /// The ticked files.
    pub fn checked(&self) -> Vec<PathBuf> {
        self.entries
            .iter()
            .filter(|e| e.checked)
            .map(|e| e.status.path.clone())
            .collect()
    }

    /// The files to roll back: the selected one, else the ticked ones.
    pub fn for_rollback(&self) -> Vec<FileStatus> {
        if let Some(p) = self.selected_path() {
            return self
                .entries
                .iter()
                .filter(|e| e.status.path == p && !is_ignored(&e.status))
                .map(|e| e.status.clone())
                .collect();
        }
        self.entries
            .iter()
            .filter(|e| e.checked)
            .map(|e| e.status.clone())
            .collect()
    }

    /// A group's files, how many are ticked whole, and whether any is
    /// partly ticked (D-653: the group is then partly ticked).
    fn group_state(&self, g: Group) -> (usize, usize) {
        let (n, on, _) = self.group_ticks(g);
        (n, on)
    }

    /// A repository node's files, ticked whole, and partly (S16).
    fn node_ticks(&self, node: usize) -> (usize, usize, bool) {
        let (mut n, mut on, mut partly) = (0, 0, false);
        for e in self.node_entries(node) {
            n += 1;
            on += usize::from(e.checked && !e.partial);
            partly |= e.checked && e.partial;
        }
        (n, on, partly)
    }

    fn group_ticks(&self, g: Group) -> (usize, usize, bool) {
        let members = self.entries.iter().filter(|e| e.group == g);
        let (mut n, mut on, mut partly) = (0, 0, false);
        for e in members {
            n += 1;
            on += usize::from(e.checked && !e.partial);
            partly |= e.checked && e.partial;
        }
        (n, on, partly)
    }

    /// Tick or untick a row; a partly ticked file is ticked whole (its
    /// selection cleared, `Request::Included`), as IntelliJ's.
    fn toggle(&mut self, row: usize) {
        if !self.row_commits(row) {
            return;
        }
        let mut included = Vec::new();
        match self.rows.get(row).copied() {
            Some(Row::File(i)) => {
                let e = &mut self.entries[i];
                if e.checked && e.partial {
                    e.partial = false;
                    included.push(e.status.path.clone());
                } else {
                    e.checked = !e.checked;
                }
            }
            Some(Row::Group(g)) => {
                let (n, on) = self.group_state(g);
                let to = on < n;
                for e in &mut self.entries {
                    if e.group == g {
                        e.checked = to;
                        if std::mem::take(&mut e.partial) {
                            included.push(e.status.path.clone());
                        }
                    }
                }
            }
            Some(Row::Node(_, node)) => {
                let (n, on, _) = self.node_ticks(node);
                let to = on < n;
                for i in self.nodes[node].files.clone() {
                    let e = &mut self.entries[i];
                    e.checked = to;
                    if std::mem::take(&mut e.partial) {
                        included.push(e.status.path.clone());
                    }
                }
            }
            None => {}
        }
        for p in included {
            self.requests.borrow_mut().push(Request::Included(p));
        }
        self.shaped.iter_mut().for_each(|s| *s = None);
    }

    /// How much of each file is ticked in its commit diff (D-653): partly
    /// (–), or nothing (unticked). Whether anything changed.
    pub fn set_partial(
        &mut self,
        ticks: &std::collections::HashMap<PathBuf, crate::partial::Tick>,
    ) -> bool {
        use crate::partial::Tick;
        let mut changed = false;
        for e in &mut self.entries {
            let tick = ticks.get(&e.status.path).copied();
            let partial = tick == Some(Tick::Some);
            if e.partial != partial {
                e.partial = partial;
                changed = true;
            }
            if tick == Some(Tick::Some) && !e.checked {
                e.checked = true;
                changed = true;
            }
            if tick == Some(Tick::None) && e.checked {
                e.checked = false;
                changed = true;
            }
        }
        if changed {
            self.shaped.iter_mut().for_each(|s| *s = None);
        }
        changed
    }

    fn label(&self, row: usize) -> (String, String, Color) {
        match self.rows[row] {
            Row::Group(g) => {
                let (n, _) = self.group_state(g);
                let lists = self.lists.borrow();
                let title = match g {
                    // Its links in place of the count.
                    Group::Conflicts => {
                        let title = "Merge Conflicts".to_string();
                        return (title, String::new(), theme::UI_TEXT.get());
                    }
                    Group::List(i) => lists.names[i].clone(),
                    Group::Unversioned => "Unversioned Files".to_string(),
                    Group::Staged => "Staged".to_string(),
                    Group::Unstaged => "Unstaged".to_string(),
                    Group::Untracked => "Untracked".to_string(),
                    Group::Changed => "Changes".to_string(),
                    Group::New => "New Files".to_string(),
                    Group::Ignored => "Ignored Files".to_string(),
                };
                let active = lists.names.len() > 1 && g == Group::List(lists.active);
                (
                    title,
                    format!(
                        "{n} file{}{}",
                        if n == 1 { "" } else { "s" },
                        if active { " · active" } else { "" }
                    ),
                    theme::UI_TEXT.get(),
                )
            }
            Row::Node(_, node) => {
                let nd = &self.nodes[node];
                let n = nd.files.len();
                (
                    nd.label.clone(),
                    format!("{n} file{}", if n == 1 { "" } else { "s" }),
                    theme::UI_TEXT.get(),
                )
            }
            Row::File(i) => {
                let s = &self.entries[i].status;
                let name = s
                    .path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                // Under a node (S16, S24), from its folder; under a
                // folder's node, nothing (the node says it).
                let base = self
                    .levels(&s.path)
                    .last()
                    .map_or_else(|| self.root.clone(), |l| l.3.clone());
                let dir = s
                    .path
                    .parent()
                    .and_then(|p| p.strip_prefix(&base).ok())
                    .map_or_else(String::new, |p| p.display().to_string());
                (name, dir, crate::git::status_color(s.kind).get())
            }
        }
    }

    /// A row's checkbox: ticked, partly (a group), or not.
    fn draw_checkbox(&self, cx: &mut DrawCx, row: usize, at: (f32, f32)) {
        let s = cx.scale;
        let r = Rect::new(at.0, at.1, BOX, BOX);
        let of = |(n, on, partly): (usize, usize, bool)| {
            (n > 0 && on == n, partly || (on > 0 && on < n))
        };
        let (on, partial) = match self.rows[row] {
            Row::File(i) => {
                let e = &self.entries[i];
                (e.checked && !e.partial, e.checked && e.partial)
            }
            Row::Group(g) => of(self.group_ticks(g)),
            Row::Node(_, node) => of(self.node_ticks(node)),
        };
        if !on && !partial {
            cx.scene.quad(
                Quad::fill(r, oxide_ui::theme::CHECKBOX.get())
                    .rounded(3.0)
                    .border(1.0, oxide_ui::theme::CHECKBOX_BORDER.get()),
            );
            return;
        }
        cx.scene.quad(Quad::fill(r, CHECKED.get()).rounded(3.0));
        let mark = if on { "✓" } else { "–" };
        let color = oxide_ui::theme::TEXT_ON_ACCENT.get();
        let m = cx.text.shape_line(mark, &[], color, &ui_style(11.0), s);
        let middle = (
            r.x + (r.w - m.width / s) / 2.0,
            r.y + (r.h - m.height / s) / 2.0,
        );
        cx.text.paint_line(cx.scene, &m, middle);
    }

    /// The Stage (+) or Unstage (−) button of the row under the mouse, or
    /// the selected one (D-655).
    fn draw_stage_button(&self, cx: &mut DrawCx, row: usize, b: Rect) {
        let shown = self.hover == Some(row) || self.selected == Some(row);
        if !shown || !self.row_commits(row) {
            return;
        }
        let btn = self.stage_button(row, b);
        let icon = match self.group_of(row) {
            Some(Group::Staged) => oxide_ui::icons::general_remove(),
            _ => oxide_ui::icons::general_add(),
        };
        cx.text
            .paint_icon(cx.scene, icon, (btn.x + 1.0, btn.y + 1.0), 16.0, 1.0);
    }

    fn row_at(&self, y: f32, b: Rect) -> Option<usize> {
        let r = ((y - b.y) / ROW).floor();
        (r >= 0.0 && (r as usize) < self.rows.len()).then_some(r as usize)
    }

    fn indent(&self, row: usize) -> f32 {
        8.0 + 20.0 * self.depths.get(row).copied().unwrap_or(1) as f32
    }
}

impl Widget for ChangesList {
    /// The pointing hand over a Merge Conflicts link.
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        self.links
            .iter()
            .any(|(r, _)| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h)
            .then_some(winit::window::CursorIcon::Pointer)
    }

    /// The selected row, for the scroll view it's laid out in to follow
    /// the keys (D-1141).
    fn selection_rect(&self) -> Option<oxide_render::Rect> {
        self.selected
            .map(|i| oxide_render::Rect::new(0.0, i as f32 * ROW, 1.0, ROW))
    }

    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.iter_mut().for_each(|s| *s = None);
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
        (100.0, self.rows.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let focused = cx.is_focused();
        let style = ui_style(theme::UI_FONT_SIZE);
        if self.rows.is_empty() || self.entries.is_empty() {
            let l = cx
                .text
                .shape_line("No changes", &[], theme::TEXT_MUTED.get(), &style, s);
            cx.text.paint_line(cx.scene, &l, (b.x + 12.0, b.y + 4.0));
            return;
        }
        self.links.clear();
        for row in 0..self.rows.len() {
            let y = b.y + row as f32 * ROW;
            if Some(row) == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    oxide_ui::theme::FILL
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, y + 1.0, b.w - 8.0, ROW - 2.0), c.get())
                        .rounded(4.0),
                );
            }
            let mut x = b.x + self.indent(row);
            let open = match self.rows[row] {
                Row::Group(g) => Some(!self.folded.contains(&g)),
                Row::Node(g, n) => Some(self.node_open(g, n)),
                Row::File(_) => None,
            };
            if let Some(open) = open {
                let chevron = if open {
                    oxide_ui::icons::chevron_down()
                } else {
                    oxide_ui::icons::chevron_right()
                };
                cx.text.paint_icon(
                    cx.scene,
                    chevron,
                    (x - 2.0, y + (ROW - 16.0) / 2.0),
                    16.0,
                    1.0,
                );
                x += 16.0;
            }
            match self.layout {
                Layout::Changelists | Layout::Change => {
                    // Its place is kept without one, so names line up.
                    if self.row_commits(row) {
                        self.draw_checkbox(cx, row, (x, y + (ROW - BOX) / 2.0));
                    }
                    x += BOX + 6.0;
                }
                Layout::StagingArea => self.draw_stage_button(cx, row, b),
            }
            if let Row::File(i) = self.rows[row] {
                let name = self.entries[i]
                    .status
                    .path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let icon = if self.ignored_dirs.contains(&self.entries[i].status.path) {
                    oxide_ui::icons::folder().clone()
                } else {
                    (self.icon_for)(&name)
                };
                cx.text
                    .paint_icon(cx.scene, &icon, (x, y + (ROW - ICON) / 2.0), ICON, 1.0);
                x += ICON + 6.0;
            }
            if let Row::Node(_, node) = self.rows[row] {
                let icon = if self.nodes[node].kind == NodeKind::Module {
                    oxide_ui::icons::module()
                } else {
                    oxide_ui::icons::folder()
                };
                cx.text
                    .paint_icon(cx.scene, icon, (x, y + (ROW - ICON) / 2.0), ICON, 1.0);
                x += ICON + 6.0;
            }
            let line = match &self.shaped[row] {
                Some((sc, l)) if *sc == s => l.clone(),
                _ => {
                    let (name, detail, color) = self.label(row);
                    let text = format!("{name}  {detail}");
                    let spans = [
                        (
                            0..name.len(),
                            oxide_render::SpanStyle {
                                color,
                                ..Default::default()
                            },
                        ),
                        (
                            name.len()..text.len(),
                            oxide_render::SpanStyle {
                                color: theme::UI_TEXT_SECONDARY.get(),
                                ..Default::default()
                            },
                        ),
                    ];
                    let l =
                        cx.text
                            .shape_line_styled(&text, &spans, theme::UI_TEXT.get(), &style, s);
                    self.shaped[row] = Some((s, l.clone()));
                    l
                }
            };
            cx.text
                .paint_line(cx.scene, &line, (x, y + (ROW - line.height / s) / 2.0));
            // Merge Conflicts' links (S15): Resolve, and Abort.
            if let Row::Group(g) = self.rows[row]
                && g == Group::Conflicts
            {
                let mut lx = x + line.width / s + 12.0;
                // Each link's words, longest first: the first that fits
                // inside the list (none: it waits for a wider window).
                let mut links = vec![(vec!["Resolve".to_string()], Request::ResolveConflicts)];
                if let Some(op) = &self.operation {
                    links.push((
                        vec![format!("Abort {op}"), "Abort".to_string()],
                        Request::AbortOperation,
                    ));
                }
                for (words, req) in links {
                    let Some(l) = words
                        .iter()
                        .map(|t| cx.text.shape_line(t, &[], theme::LINK.get(), &style, s))
                        .find(|l| lx + l.width / s <= b.x + b.w - 4.0)
                    else {
                        break;
                    };
                    let ly = y + (ROW - l.height / s) / 2.0;
                    cx.text.paint_line(cx.scene, &l, (lx, ly));
                    let w = l.width / s;
                    self.links.push((Rect::new(lx, y, w, ROW), req));
                    lx += w + 12.0;
                }
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            // A right-click (D-669): the changelists' menu, for the row's
            // files (the selection's, if it's in it).
            Event::MouseDown { pos, button, .. }
                if self.layout == Layout::Changelists
                    && (*button == winit::event::MouseButton::Right
                        || (cfg!(target_os = "macos") && cx.modifiers().control_key())) =>
            {
                let me = cx.id();
                cx.focus(me);
                let row = self.row_at(pos.1, b);
                if let Some(r) = row {
                    self.selected = Some(r);
                }
                let files = row.map_or_else(Vec::new, |r| self.row_files(r).0);
                let list = row.and_then(|r| self.group_of(r)?.list());
                // Ignored files don't go on changelists.
                let files: Vec<PathBuf> = files
                    .into_iter()
                    .filter(|p| !self.ignored.contains(p))
                    .collect();
                self.requests.borrow_mut().push(Request::ListMenu {
                    files,
                    list,
                    at: *pos,
                });
                cx.set_needs_display();
                true
            }
            Event::MouseDown {
                pos, click_count, ..
            } => {
                // A Merge Conflicts link (S15).
                if let Some((_, req)) = self.links.iter().find(|(r, _)| {
                    pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
                }) {
                    self.requests.borrow_mut().push(req.clone());
                    return true;
                }
                let Some(row) = self.row_at(pos.1, b) else {
                    return true;
                };
                let me = cx.id();
                cx.focus(me);
                self.selected = Some(row);
                // The staging area's Stage or Unstage button (D-655).
                let btn = self.stage_button(row, b);
                let on_button = pos.0 >= btn.x
                    && pos.0 < btn.x + btn.w
                    && pos.1 >= btn.y
                    && pos.1 < btn.y + btn.h;
                if self.layout == Layout::StagingArea && on_button {
                    self.stage_row(row);
                    cx.set_needs_display();
                    return true;
                }
                let x = b.x
                    + self.indent(row)
                    + if matches!(self.rows[row], Row::Group(_) | Row::Node(..)) {
                        16.0
                    } else {
                        0.0
                    };
                if let Row::Group(g) = self.rows[row]
                    && pos.0 < x
                {
                    if !self.folded.remove(&g) {
                        self.folded.insert(g);
                    }
                    self.rebuild_rows();
                    cx.set_needs_layout();
                } else if let Row::Node(g, n) = self.rows[row]
                    && pos.0 < x
                {
                    let key = (g, self.nodes[n].key.clone());
                    if !self.closed.remove(&key) {
                        self.closed.insert(key);
                    }
                    self.rebuild_rows();
                    cx.set_needs_layout();
                } else if self.layout.ticks() && pos.0 >= x - 2.0 && pos.0 < x + BOX + 2.0 {
                    self.toggle(row);
                } else if *click_count == 2
                    && let Row::File(i) = self.rows[row]
                {
                    let request = self.open_request(i);
                    self.requests.borrow_mut().push(request);
                }
                cx.set_needs_display();
                true
            }
            Event::MouseMoved { pos } if self.layout == Layout::StagingArea => {
                let hover = self.row_at(pos.1, b);
                if hover != self.hover {
                    self.hover = hover;
                    cx.set_needs_display();
                }
                false
            }
            Event::MouseExited if self.layout == Layout::StagingArea => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                false
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        if *action == actions::MOVE_DOWN || *action == actions::MOVE_UP {
            let down = *action == actions::MOVE_DOWN;
            self.selected = Some(match self.selected {
                None => 0,
                Some(i) if down => (i + 1).min(n - 1),
                Some(i) => i.saturating_sub(1),
            });
            cx.set_needs_display();
            return true;
        }
        if *action == actions::INSERT_NEWLINE {
            if let Some(row) = self.selected
                && let Some(Row::File(i)) = self.rows.get(row)
            {
                let request = self.open_request(*i);
                self.requests.borrow_mut().push(request);
            }
            return true;
        }
        false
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
        let names: Vec<String> = (0..self.rows.len()).map(|r| self.label(r).0).collect();
        cx.node.set_label(format!("Changes: {}", names.join(", ")));
    }

    oxide_ui::impl_as_any!();
}

/// The window's widgets, once built.
#[derive(Clone, Copy)]
struct Ids {
    /// The window's content (moved to the Git window's Local Changes, S24).
    root: WidgetId,
    list: WidgetId,
    message: WidgetId,
    amend: WidgetId,
    /// Which commit Amend amends (S24), shown while it's ticked.
    amend_target: WidgetId,
    /// Holds it, hidden without a choice.
    amend_box: WidgetId,
    /// The checks row (D-652), above the buttons.
    checks: WidgetId,
    /// The Commit button ("Commit All" with nothing staged, D-655).
    commit_button: WidgetId,
    /// Refresh, Rollback, Show Diff and Show Ignored Files.
    toolbar: WidgetId,
    /// The window's parts, and what shows instead without a repository.
    split: WidgetId,
    /// The toolbar over the list, for the Git window's Local Changes tab:
    /// the Commit window has it in its header (`commit_view::controls`).
    bar: WidgetId,
    empty: WidgetId,
    /// The message's section (Amend, the box, the buttons), and the border
    /// around the box.
    bottom: WidgetId,
    message_box: WidgetId,
    /// Amend's row's spare room, and the current change in its place.
    spare: WidgetId,
    change_box: WidgetId,
    change_label: WidgetId,
    /// The commit buttons, and the current change's.
    buttons: WidgetId,
    change_buttons: WidgetId,
}

/// Show `parts` or, without a repository, `empty` (D-158).
pub fn show_repository(tree: &mut WidgetTree, parts: &[WidgetId], empty: WidgetId, has: bool) {
    let mut changed = false;
    for (id, hide) in parts.iter().map(|&p| (p, !has)).chain([(empty, has)]) {
        if tree.is_hidden(id) != hide {
            tree.set_hidden(id, hide);
            changed = true;
        }
    }
    if changed {
        tree.set_needs_layout();
    }
}

/// The message section's height to start with, the least the divider drags
/// it to, and what the changes above it keep.
const MESSAGE_HEIGHT: f32 = 200.0;
const MESSAGE_MIN: f32 = 130.0;
const CHANGES_MIN: f32 = 66.0;

/// A row of the message section, `gap` px apart: buttons with a drop weight
/// go, the lowest first, when they don't fit (D-422).
fn section_row(gap: f32) -> Panel {
    use oxide_ui::kit::taffy::{AlignItems, LengthPercentageAuto, Overflow, Point, Size};
    Panel::new(Style {
        flex_direction: FlexDirection::Row,
        flex_shrink: 0.0,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        size: Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        min_size: Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::auto(),
        },
        overflow: Point {
            x: Overflow::Hidden,
            y: Overflow::Visible,
        },
        ..Default::default()
    })
    .drops_by_weight()
}

/// Show Ignored Files' place on the toolbar.
const SHOW_IGNORED: usize = 3;

pub struct Commit {
    requests: Requests,
    ids: Rc<RefCell<Option<Ids>>>,
    /// Show Ignored Files (S15): on, the list's Ignored Files group.
    show_ignored: Rc<std::cell::Cell<bool>>,
    /// The content is in the Git window's Local Changes tab.
    in_tab: std::cell::Cell<bool>,
    /// The changelists (D-669), shared with the list.
    pub lists: SharedLists,
    /// The commits Amend can amend (S24), newest first: id and message.
    amend_targets: Rc<RefCell<Vec<(String, String)>>>,
}

impl Commit {
    pub fn new() -> Self {
        Self {
            requests: Rc::default(),
            ids: Rc::default(),
            show_ignored: Rc::default(),
            in_tab: Default::default(),
            lists: Rc::default(),
            amend_targets: Rc::default(),
        }
    }

    /// Show Ignored Files (S15): on or off (the toolbar's toggle shows
    /// it); off, the ignored files leave the list.
    pub fn set_show_ignored(&self, tree: &mut WidgetTree, on: bool) {
        self.show_ignored.set(on);
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(r) = tree
            .get_mut_quiet::<IconBar>(ids.toolbar)
            .and_then(|b| b.set_on(SHOW_IGNORED, on))
        {
            tree.invalidate(r);
        }
        if !on {
            self.set_ignored(tree, Vec::new());
        }
    }

    pub fn show_ignored(&self) -> bool {
        self.show_ignored.get()
    }

    /// The operation stopped on conflicts (S15): the Merge Conflicts
    /// node's Abort names it ("Merge", "Rebase").
    pub fn set_operation(&self, tree: &mut WidgetTree, op: Option<String>) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if tree
            .get_mut_quiet::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_operation(op))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
        }
    }

    /// The ignored files to show (Show Ignored Files, S15).
    pub fn set_ignored(&self, tree: &mut WidgetTree, paths: Vec<PathBuf>) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let paths = if self.show_ignored.get() {
            paths
        } else {
            Vec::new()
        };
        if tree
            .get_mut::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_ignored(paths))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    /// The changelists changed (D-669): the list shows them.
    pub fn lists_changed(&self, tree: &mut WidgetTree) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(l) = tree.get_mut::<ChangesList>(ids.list) {
            l.regroup();
            l.shaped.iter_mut().for_each(|s| *s = None);
        }
        let f = tree.frame(ids.list);
        tree.invalidate(f);
        tree.set_needs_layout();
    }

    /// New Changelist (D-669): `files` moved to it; active if `active`.
    pub fn new_list(&self, tree: &mut WidgetTree, name: &str, files: &[PathBuf], active: bool) {
        let i = {
            let mut l = self.lists.borrow_mut();
            l.names.push(name.to_string());
            let i = l.names.len() - 1;
            if active {
                l.active = i;
            }
            i
        };
        // Its files moved as Move does: ticked only on the active list.
        self.move_to(tree, files, i);
    }

    /// Move to Another Changelist: `files` to list `to`, ticked if it's
    /// the active one.
    pub fn move_to(&self, tree: &mut WidgetTree, files: &[PathBuf], to: usize) {
        let active = {
            let mut l = self.lists.borrow_mut();
            for f in files {
                l.of.insert(f.clone(), to);
            }
            l.active
        };
        if let Some(ids) = *self.ids.borrow()
            && let Some(list) = tree.get_mut::<ChangesList>(ids.list)
        {
            for e in &mut list.entries {
                if files.contains(&e.status.path) {
                    e.checked = to == active;
                }
            }
        }
        self.lists_changed(tree);
    }

    /// Set Active Changelist.
    pub fn set_active(&self, tree: &mut WidgetTree, i: usize) {
        {
            let mut l = self.lists.borrow_mut();
            if i < l.names.len() {
                l.active = i;
            }
        }
        self.lists_changed(tree);
    }

    pub fn rename_list(&self, tree: &mut WidgetTree, i: usize, name: &str) {
        if let Some(n) = self.lists.borrow_mut().names.get_mut(i) {
            *n = name.to_string();
        }
        self.lists_changed(tree);
    }

    /// Delete Changelist: its files go to the first list (or, deleting
    /// that, the next); the active one goes there too if it was this.
    pub fn delete_list(&self, tree: &mut WidgetTree, i: usize) {
        {
            let mut l = self.lists.borrow_mut();
            if l.names.len() < 2 || i >= l.names.len() {
                return;
            }
            l.names.remove(i);
            let to = 0;
            for v in l.of.values_mut() {
                if *v == i {
                    *v = to;
                } else if *v > i {
                    *v -= 1;
                }
            }
            if l.active == i {
                l.active = to;
            } else if l.active > i {
                l.active -= 1;
            }
        }
        self.lists_changed(tree);
    }

    /// The Commit tool window (left, ⌘0).
    pub fn tool_window(&self, root: PathBuf, icon_for: Rc<dyn Fn(&str) -> Icon>) -> ToolWindow {
        let (requests, ids) = (self.requests.clone(), self.ids.clone());
        let lists = self.lists.clone();
        let show_ignored = self.show_ignored.clone();
        ToolWindow {
            controls: crate::commit_view::controls(),
            id: "commit".into(),
            title: "Commit".into(),
            anchor: Anchor::Left,
            icon: Some(oxide_ui::icons::tool_window_commit().clone()),
            stripe_label: "Co".into(),
            keys: Some("cmd+0".into()),
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let col = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::auto(),
                    },
                    min_size: oxide_ui::kit::taffy::Size {
                        width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                let r = requests.clone();
                let empty = no_repository(tree, col, move |_| r.borrow_mut().push(Request::Init));
                // The toolbar: the kit's icon bar (D-184), padded as the
                // Run and Debug windows' are.
                let pad = |v: f32| LengthPercentage::length(v);
                let bar = tree.add_child(
                    col,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: pad(6.0),
                            right: pad(6.0),
                            top: pad(2.0),
                            bottom: pad(2.0),
                        },
                        ..Default::default()
                    }),
                );
                tree.set_hidden(bar, true);
                // Show Ignored Files (S15) last, a toggle, as IntelliJ's
                // view option.
                let buttons = [
                    (Request::Refresh, "Refresh"),
                    (Request::Rollback, "Rollback"),
                    (Request::Diff(PathBuf::new()), "Show Diff"),
                    (Request::ShowIgnored(true), "View Options"),
                ];
                let icons = [
                    oxide_ui::icons::refresh(),
                    oxide_ui::icons::vcs_revert(),
                    oxide_ui::icons::vcs_diff(),
                    oxide_ui::icons::general_show(),
                ];
                let rb = requests.clone();
                let reqs: Vec<Request> = buttons.iter().map(|(r, _)| r.clone()).collect();
                let shown = show_ignored.clone();
                let mut icon_bar = IconBar::new(
                    icons
                        .iter()
                        .zip(&buttons)
                        .map(|(i, (_, t))| ((*i).clone(), t.to_string()))
                        .collect(),
                )
                .groups(&[3, 1])
                .on_click(move |_, i| match reqs.get(i) {
                    // View Options (S24): Group By, Show Ignored Files,
                    // Show Commit Controls.
                    Some(Request::ShowIgnored(_)) => {
                        let _ = shown.get();
                        rb.borrow_mut().push(Request::ViewOptions);
                    }
                    Some(r) => rb.borrow_mut().push(r.clone()),
                    None => {}
                });
                icon_bar.set_on(SHOW_IGNORED, show_ignored.get());
                let toolbar = tree.add_child(bar, icon_bar);
                let list_host = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                let (scroll, doc) = scroll_view(tree, list_host, Style::default());
                // A hairline under the header once the files are scrolled,
                // as the Project view's.
                if let Some(s) = tree.get_mut::<ScrollView>(scroll) {
                    s.set_top_hairline(true);
                }
                let list = tree.add_child(
                    doc,
                    ChangesList::new(
                        root.clone(),
                        requests.clone(),
                        icon_for.clone(),
                        lists.clone(),
                    ),
                );
                let pad = LengthPercentage::length(8.0);
                let bottom = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    gap: oxide_ui::kit::taffy::Size {
                        width: pad,
                        height: LengthPercentage::length(6.0),
                    },
                    padding: oxide_ui::kit::taffy::Rect {
                        left: pad,
                        right: pad,
                        top: pad,
                        bottom: pad,
                    },
                    ..Default::default()
                }));
                let split = split(
                    tree,
                    col,
                    list_host,
                    bottom,
                    SplitOptions {
                        min: MESSAGE_MIN,
                        keep: Some(CHANGES_MIN),
                        ..SplitOptions::new(Axis::Vertical, Side::Trailing, MESSAGE_HEIGHT)
                    },
                );
                // Amend, then the message's history and the options
                // (IntelliJ's gear) at the right (D-651).
                let options_row = tree.add_child(bottom, section_row(0.0));
                let r = requests.clone();
                let amend = tree.add_child(
                    options_row,
                    Toggle::new("Amend", false)
                        .on_change(move |_, on| r.borrow_mut().push(Request::Amend(on))),
                );
                // Which commit (S24): the last, or an earlier one.
                let r = requests.clone();
                // Its subject gives up room before a button is dropped.
                let amend_box = tree.add_child(
                    options_row,
                    Panel::new(Style {
                        min_size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(90.0),
                            height: oxide_ui::kit::taffy::LengthPercentageAuto::auto(),
                        },
                        ..Default::default()
                    })
                    .clipping(),
                );
                let amend_target = tree.add_child(
                    amend_box,
                    PopUpButton::new(vec!["Last commit".into()], 0)
                        .small()
                        .flat()
                        .on_change(move |_, i| r.borrow_mut().push(Request::AmendTarget(i))),
                );
                tree.set_hidden(amend_box, true);
                // The current change in place of Amend, cut to the room.
                let none = oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0);
                let change_box = tree.add_child(
                    options_row,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        flex_basis: Dimension::length(0.0),
                        min_size: oxide_ui::kit::taffy::Size {
                            width: none,
                            height: none,
                        },
                        ..Default::default()
                    })
                    .clipping(),
                );
                let change_label = tree.add_child(
                    change_box,
                    Label::new("").color(theme::UI_TEXT_SECONDARY).elide(),
                );
                tree.set_hidden(change_box, true);
                let spare = tree.add_child(
                    options_row,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        ..Default::default()
                    }),
                );
                // Dropped as the row narrows: the history first (it has a
                // shortcut), the options last.
                for (icon, title, weight, request) in [
                    (
                        oxide_ui::icons::general_history(),
                        "Commit Message History  ⌃M",
                        1,
                        Request::History,
                    ),
                    (
                        oxide_ui::icons::general_settings(),
                        "Commit Options",
                        3,
                        Request::Options,
                    ),
                    (
                        oxide_ui::icons::tool_window_agents(),
                        "Generate Commit Message with an Agent",
                        2,
                        Request::Generate,
                    ),
                ] {
                    let r = requests.clone();
                    let button = tree.add_child(
                        options_row,
                        IconBar::new(vec![(icon.clone(), title.to_string())])
                            .on_click(move |_, _| r.borrow_mut().push(request.clone())),
                    );
                    tree.set_drop_weight(button, Some(weight));
                }
                // The section's spare height is the message's; its border is
                // a field's (`sync_focus`).
                let inset = LengthPercentage::length(4.0);
                let message_box = tree.add_child(
                    bottom,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        flex_basis: Dimension::length(0.0),
                        min_size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: inset,
                            right: inset,
                            top: inset,
                            bottom: inset,
                        },
                        ..Default::default()
                    })
                    .background(theme::BG)
                    .rounded(4.0)
                    .focus_frame(),
                );
                // Soft-wrapped, as IntelliJ's (`SoftWrapsEditorCustomization`).
                let mut editor = EditorView::new("", None, Box::new(|_| Vec::new()))
                    .plain("Commit Message")
                    .no_line_highlight()
                    .no_scroll_past_end();
                editor.set_soft_wrap(true);
                let message = tree.add_child(message_box, editor);
                // The checks' progress and problems (D-652), as IntelliJ's
                // commit panel shows them over its buttons.
                let checks = tree.add_child(
                    bottom,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.0,
                        gap: oxide_ui::kit::taffy::Size {
                            width: LengthPercentage::length(0.0),
                            height: LengthPercentage::length(2.0),
                        },
                        ..Default::default()
                    }),
                );
                tree.set_hidden(checks, true);
                let buttons = tree.add_child(bottom, section_row(8.0));
                let mut commit_button = None;
                for (title, push) in [("Commit", false), ("Commit and Push…", true)] {
                    let r = requests.clone();
                    let mut b = Button::new(title)
                        .on_click(move |_| r.borrow_mut().push(Request::Commit { push }));
                    if !push {
                        b = b.default_button();
                    }
                    let id = tree.add_child(buttons, b);
                    // The default button always stays.
                    if push {
                        tree.set_drop_weight(id, Some(1));
                    } else {
                        commit_button = Some(id);
                    }
                }
                let commit_button = commit_button.expect("the Commit button");
                // The current change's buttons: those that don't fit are in
                // the version control menu.
                let change_buttons = tree.add_child(bottom, section_row(8.0));
                for (i, step) in STEPS.into_iter().enumerate() {
                    let r = requests.clone();
                    let mut button = Button::new(step.title())
                        .on_click(move |_| r.borrow_mut().push(Request::Change(step)));
                    if i == 0 {
                        button = button.default_button();
                    }
                    let id = tree.add_child(change_buttons, button);
                    // All weighted, so that none shrinks under its title.
                    tree.set_drop_weight(id, Some((STEPS.len() - i) as u32));
                }
                tree.set_hidden(change_buttons, true);
                *ids.borrow_mut() = Some(Ids {
                    root: col,
                    list,
                    message,
                    amend,
                    amend_target,
                    amend_box,
                    checks,
                    commit_button,
                    toolbar,
                    split,
                    bar,
                    empty,
                    bottom,
                    message_box,
                    spare,
                    change_box,
                    change_label,
                    buttons,
                    change_buttons,
                });
                col
            }),
        }
    }

    /// Whether there's a repository: the window's parts, or Create Git
    /// Repository… (D-158).
    pub fn set_repository(&self, tree: &mut WidgetTree, has: bool) {
        if let Some(ids) = *self.ids.borrow() {
            show_repository(tree, &[ids.split], ids.empty, has);
            self.sync_toolbar(tree);
        }
    }

    /// The content is in the Git window's Local Changes tab, or back in
    /// the Commit window: its own toolbar shows only in the tab.
    pub fn set_in_tab(&self, tree: &mut WidgetTree, on: bool) {
        self.in_tab.set(on);
        self.sync_toolbar(tree);
    }

    fn sync_toolbar(&self, tree: &mut WidgetTree) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let hide = !self.in_tab.get() || tree.is_hidden(ids.split);
        if tree.is_hidden(ids.bar) != hide {
            tree.set_hidden(ids.bar, hide);
            tree.set_needs_layout();
        }
    }

    /// Ask for something, as the window's own buttons do.
    pub fn request(&self, r: Request) {
        self.requests.borrow_mut().push(r);
    }

    /// The toolbar over the list shows (tests).
    #[cfg(test)]
    pub fn toolbar_shown_for_tests(&self, tree: &WidgetTree) -> bool {
        self.ids.borrow().is_some_and(|i| !tree.is_hidden(i.bar))
    }

    /// Show what the checks are doing or found (D-652); `None` hides the
    /// row. Its links come back as `Request::CheckLink`.
    pub fn set_checks(&self, tree: &mut WidgetTree, row: Option<&ChecksRow>) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        for c in tree.children(ids.checks).to_vec() {
            tree.remove(c);
        }
        let Some(row) = row else {
            tree.set_hidden(ids.checks, true);
            tree.set_needs_layout();
            return;
        };
        let color = if row.warning {
            theme::WARNING
        } else {
            theme::UI_TEXT_DIM
        };
        for line in &row.lines {
            tree.add_child(
                ids.checks,
                oxide_ui::kit::widgets::Label::new(line.clone())
                    .color(color)
                    .elide(),
            );
        }
        let links = tree.add_child(
            ids.checks,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_wrap: oxide_ui::kit::taffy::FlexWrap::Wrap,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(12.0),
                    height: LengthPercentage::length(2.0),
                },
                ..Default::default()
            }),
        );
        for (i, text) in row.links.iter().enumerate() {
            let r = self.requests.clone();
            tree.add_child(
                links,
                oxide_ui::kit::widgets::Link::new(text.clone())
                    .on_click(move |_| r.borrow_mut().push(Request::CheckLink(i))),
            );
        }
        tree.set_hidden(ids.checks, false);
        tree.set_needs_layout();
        let f = tree.frame(ids.checks);
        tree.invalidate(f);
    }

    /// The checks row's `i`th link (tests).
    #[cfg(test)]
    pub fn check_link_for_tests(&self, tree: &WidgetTree, i: usize) -> Option<WidgetId> {
        let ids = (*self.ids.borrow())?;
        let links = *tree.children(ids.checks).last()?;
        tree.children(links).get(i).copied()
    }

    /// The partly ticked files (tests).
    #[cfg(test)]
    pub fn partial_for_tests(&self, tree: &mut WidgetTree) -> Vec<PathBuf> {
        let Some(ids) = *self.ids.borrow() else {
            return Vec::new();
        };
        tree.get_mut_quiet::<ChangesList>(ids.list)
            .map(|l| {
                l.entries
                    .iter()
                    .filter(|e| e.checked && e.partial)
                    .map(|e| e.status.path.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The groups shown and their files (tests).
    #[cfg(test)]
    pub fn groups_for_tests(&self, tree: &mut WidgetTree) -> Vec<(String, usize)> {
        let Some(ids) = *self.ids.borrow() else {
            return Vec::new();
        };
        let Some(l) = tree.get_mut_quiet::<ChangesList>(ids.list) else {
            return Vec::new();
        };
        l.rows
            .iter()
            .filter_map(|r| match r {
                Row::Group(g) => Some((
                    l.label(l.rows.iter().position(|x| x == r)?).0,
                    l.group_state(*g).0,
                )),
                Row::File(_) | Row::Node(..) => None,
            })
            .collect()
    }

    /// The repository nodes shown, with their files (tests, S16).
    #[cfg(test)]
    pub fn repos_for_tests(&self, tree: &mut WidgetTree) -> Vec<(String, usize)> {
        let Some(ids) = *self.ids.borrow() else {
            return Vec::new();
        };
        let Some(l) = tree.get_mut_quiet::<ChangesList>(ids.list) else {
            return Vec::new();
        };
        (0..l.rows.len())
            .filter_map(|i| match l.rows[i] {
                Row::Node(_, n) if l.nodes[n].kind == NodeKind::Repo => {
                    Some((l.label(i).0, l.nodes[n].files.len()))
                }
                _ => None,
            })
            .collect()
    }

    /// Group by repository (S16): the roots (fewer than two, or off: an
    /// empty list).
    pub fn set_repos(&self, tree: &mut WidgetTree, repos: Vec<PathBuf>) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if tree
            .get_mut::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_repos(repos))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    /// A request, as the window's controls make them (tests).
    #[cfg(test)]
    pub fn push_request_for_tests(&self, r: Request) {
        self.requests.borrow_mut().push(r);
    }

    /// The selected file, if a file's row is selected.
    pub fn selected_path(&self, tree: &mut WidgetTree) -> Option<PathBuf> {
        let ids = (*self.ids.borrow())?;
        tree.get_mut_quiet::<ChangesList>(ids.list)?.selected_path()
    }

    /// The Commit button's title ("Commit All", D-655).
    pub fn set_commit_label(&self, tree: &mut WidgetTree, title: &str) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(b) = tree.get_mut::<Button>(ids.commit_button) {
            b.set_title(title);
        }
        let f = tree.frame(ids.commit_button);
        tree.invalidate(f);
    }

    /// Show the files in this layout.
    pub fn set_layout(&self, tree: &mut WidgetTree, layout: Layout) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if tree
            .get_mut::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_layout(layout))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        let change = layout == Layout::Change;
        for (id, hide) in [
            (ids.amend, change),
            (ids.spare, change),
            (ids.buttons, change),
            (ids.change_box, !change),
            (ids.change_buttons, !change),
        ] {
            if tree.is_hidden(id) != hide {
                tree.set_hidden(id, hide);
                tree.set_needs_layout();
            }
        }
        if change && !tree.is_hidden(ids.amend_box) {
            tree.set_hidden(ids.amend_box, true);
        }
        if let Some(e) = tree.get_mut::<EditorView>(ids.message) {
            e.set_placeholder(match change {
                true => "Description",
                false => "Commit Message",
            });
        }
    }

    #[cfg(test)]
    pub fn change_for_tests(&self, tree: &mut WidgetTree) -> String {
        let ids = self.ids.borrow().expect("built");
        assert!(!tree.is_hidden(ids.change_buttons) && tree.is_hidden(ids.buttons));
        let label = tree.get_mut_quiet::<Label>(ids.change_label);
        label.expect("the label").text().to_string()
    }

    /// The current change's buttons (tests).
    #[cfg(test)]
    pub fn change_buttons_for_tests(&self, tree: &WidgetTree) -> Vec<WidgetId> {
        let ids = self.ids.borrow().expect("built");
        tree.children(ids.change_buttons).to_vec()
    }

    #[cfg(test)]
    pub fn untick_for_tests(&self, tree: &mut WidgetTree) {
        let ids = self.ids.borrow().expect("built");
        let list = tree.get_mut::<ChangesList>(ids.list).expect("the list");
        list.entries.iter_mut().for_each(|e| e.checked = false);
    }

    /// The current change's line, over its description.
    pub fn set_change(&self, tree: &mut WidgetTree, line: &str) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let label = tree.get_mut_quiet::<Label>(ids.change_label);
        if label.is_some_and(|l| l.text() != line) {
            tree.get_mut::<Label>(ids.change_label)
                .expect("the label")
                .set_text(line);
            let f = tree.frame(ids.change_box);
            tree.invalidate(f);
        }
    }

    /// The staging area's files (D-655).
    pub fn set_stage(&self, tree: &mut WidgetTree, files: &[oxide_vcs::StageEntry]) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if tree
            .get_mut::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_stage(files))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    /// Mark the partly ticked files (D-653).
    pub fn set_partial(
        &self,
        tree: &mut WidgetTree,
        partial: &std::collections::HashMap<PathBuf, crate::partial::Tick>,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if tree
            .get_mut_quiet::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_partial(partial))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
        }
    }

    /// The message box, if built (to focus it on ⌘K).
    pub fn message(&self) -> Option<WidgetId> {
        self.ids.borrow().map(|i| i.message)
    }

    /// New status: the list follows it.
    pub fn set_status(&self, tree: &mut WidgetTree, files: &[FileStatus]) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if tree
            .get_mut_quiet::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_status(files))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    /// Requests since the last call. A Show Diff from the toolbar becomes
    /// one for the selected file.
    pub fn take(&self, tree: &mut WidgetTree) -> Vec<Request> {
        let reqs: Vec<Request> = self.requests.borrow_mut().drain(..).collect();
        let ids = *self.ids.borrow();
        reqs.into_iter()
            .filter_map(|r| match r {
                Request::Diff(p) if p.as_os_str().is_empty() => ids
                    .and_then(|i| tree.get_mut_quiet::<ChangesList>(i.list))
                    .and_then(|l| l.selected_path())
                    .map(Request::Diff),
                r => Some(r),
            })
            .collect()
    }

    /// Tick `files` alone in the list (D-1077).
    pub fn check_only(&self, tree: &mut WidgetTree, files: &[PathBuf]) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if tree
            .get_mut_quiet::<ChangesList>(ids.list)
            .is_some_and(|l| l.check_only(files))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
        }
    }

    /// What to commit: the ticked files and the message.
    pub fn commit_input(&self, tree: &mut WidgetTree) -> Option<(Vec<PathBuf>, String, bool)> {
        let ids = (*self.ids.borrow())?;
        let files = tree.get_mut_quiet::<ChangesList>(ids.list)?.checked();
        let message = tree.get_mut_quiet::<EditorView>(ids.message)?.buffer.text();
        let amend = tree
            .get_mut_quiet::<Toggle>(ids.amend)
            .is_some_and(|t| t.is_on());
        Some((files, message, amend))
    }

    pub fn for_rollback(&self, tree: &mut WidgetTree) -> Vec<FileStatus> {
        let Some(ids) = *self.ids.borrow() else {
            return Vec::new();
        };
        tree.get_mut_quiet::<ChangesList>(ids.list)
            .map(|l| l.for_rollback())
            .unwrap_or_default()
    }

    /// The View Options (S24): Group By ▸ Directory and ▸ Module (the
    /// module roots; empty: off), double-click opening the source, and
    /// the commit controls (message, Amend, buttons) shown or not.
    pub fn set_view(
        &self,
        tree: &mut WidgetTree,
        by_dir: bool,
        modules: Vec<PathBuf>,
        open_source: bool,
        controls: bool,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(l) = tree.get_mut_quiet::<ChangesList>(ids.list) {
            l.open_source = open_source;
        }
        if tree
            .get_mut_quiet::<ChangesList>(ids.list)
            .is_some_and(|l| l.set_grouping(by_dir, modules))
        {
            let f = tree.frame(ids.list);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        if tree.is_hidden(ids.bottom) == controls {
            tree.set_hidden(ids.bottom, !controls);
            set_pane_visible(tree, ids.split, controls, false);
        }
    }

    /// Each frame: the message box's border as a field's, focused or not.
    pub fn sync_focus(&self, tree: &mut WidgetTree) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let focused = tree.focused() == Some(ids.message);
        if tree
            .get_mut_quiet::<Panel>(ids.message_box)
            .is_some_and(|p| p.set_focus_shown(focused))
        {
            let f = tree.frame(ids.message_box);
            tree.invalidate(f);
        }
    }

    /// The message section's height, as the divider left it: kept with the
    /// workspace.
    pub fn message_height(&self, tree: &mut WidgetTree) -> Option<f32> {
        let split = (*self.ids.borrow())?.split;
        pane_size(tree, split)
    }

    pub fn set_message_height(&self, tree: &mut WidgetTree, height: f32) {
        if let Some(ids) = *self.ids.borrow() {
            set_pane_size(tree, ids.split, height.max(MESSAGE_MIN));
        }
    }

    /// The message section's rows: the buttons over the box, and the commit
    /// buttons (tests).
    #[cfg(test)]
    pub fn rows_for_tests(&self, tree: &WidgetTree) -> (Vec<WidgetId>, Vec<WidgetId>) {
        let ids = self.ids.borrow().expect("built");
        // The current change's line is in Amend's place, in its layout.
        let row = |id| {
            let all = tree.children(tree.parent(id).expect("in a row")).iter();
            all.copied().filter(|&c| c != ids.change_box).collect()
        };
        (row(ids.amend), row(ids.commit_button))
    }

    /// The message section and the box in it (tests).
    #[cfg(test)]
    pub fn message_parts_for_tests(&self) -> (WidgetId, WidgetId) {
        let ids = self.ids.borrow().expect("built");
        (ids.bottom, ids.message_box)
    }

    /// The window's content (S24: moved between the Commit window and the
    /// Git window's Local Changes).
    pub fn content(&self) -> Option<WidgetId> {
        self.ids.borrow().map(|i| i.root)
    }

    /// Where View Options' menu goes: under its button in the tab's
    /// toolbar, else (not from the header's button) at the list's top.
    pub fn view_options_at(&self, tree: &mut WidgetTree) -> (f32, f32) {
        let Some(ids) = *self.ids.borrow() else {
            return (0.0, 0.0);
        };
        if !self.in_tab.get() {
            let f = tree.frame(ids.root);
            return (f.x, f.y);
        }
        let r = tree
            .get_mut_quiet::<IconBar>(ids.toolbar)
            .map(|b| b.button_rect(SHOW_IGNORED))
            .unwrap_or_default();
        (r.x, r.y + r.h)
    }

    /// Whether the commit controls show (tests).
    #[cfg(test)]
    pub fn controls_shown_for_tests(&self, tree: &WidgetTree) -> bool {
        self.ids
            .borrow()
            .is_some_and(|ids| !tree.is_hidden(ids.bottom))
    }

    /// The node rows shown (tests): label and files.
    #[cfg(test)]
    pub fn nodes_for_tests(&self, tree: &mut WidgetTree) -> Vec<(String, usize)> {
        let Some(ids) = *self.ids.borrow() else {
            return Vec::new();
        };
        let Some(l) = tree.get_mut_quiet::<ChangesList>(ids.list) else {
            return Vec::new();
        };
        (0..l.rows.len())
            .filter_map(|i| match l.rows[i] {
                Row::Node(_, n) => Some((l.label(i).0, l.nodes[n].files.len())),
                _ => None,
            })
            .collect()
    }

    /// The commits Amend can amend (S24): shown in its chooser (the last
    /// selected) while it's ticked, hidden while it isn't.
    pub fn set_amend_targets(
        &self,
        tree: &mut WidgetTree,
        on: bool,
        commits: Vec<(String, String)>,
    ) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        let labels: Vec<String> = commits
            .iter()
            .enumerate()
            .map(|(i, (id, msg))| {
                let subject = msg.lines().next().unwrap_or("");
                let short = &id[..id.len().min(7)];
                if i == 0 {
                    format!("Last commit: {subject}")
                } else {
                    format!("{short} {subject}")
                }
            })
            .collect();
        *self.amend_targets.borrow_mut() = commits;
        if let Some(b) = tree.get_mut::<PopUpButton>(ids.amend_target) {
            if !labels.is_empty() {
                b.set_options(labels);
            }
            b.set_selected(0);
        }
        let hide = !on || self.amend_targets.borrow().len() < 2;
        if tree.is_hidden(ids.amend_box) != hide {
            tree.set_hidden(ids.amend_box, hide);
            tree.set_needs_layout();
        }
    }

    /// Amend ticked, as a click does.
    #[cfg(test)]
    pub fn tick_amend_for_tests(&self, tree: &mut WidgetTree) {
        let amend = self.ids.borrow().expect("built").amend;
        if let Some(t) = tree.get_mut::<Toggle>(amend) {
            t.set_on(true);
        }
        self.push_request_for_tests(Request::Amend(true));
    }

    /// Amend's commit at row `i`: its id and message.
    pub fn amend_target_at(&self, i: usize) -> Option<(String, String)> {
        self.amend_targets.borrow().get(i).cloned()
    }

    /// The commit chosen to amend, if not the last (S24).
    pub fn amend_target(&self, tree: &mut WidgetTree) -> Option<String> {
        let ids = (*self.ids.borrow())?;
        let i = tree
            .get_mut_quiet::<PopUpButton>(ids.amend_target)?
            .selected();
        (i > 0).then(|| self.amend_targets.borrow().get(i).map(|t| t.0.clone()))?
    }

    /// Replace the message (amend fills in the last commit's; a commit
    /// clears it).
    pub fn set_message(&self, tree: &mut WidgetTree, text: &str) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(e) = tree.get_mut::<EditorView>(ids.message) {
            let len = e.buffer.len_chars();
            e.apply_edits_keeping_caret(vec![(0..len, text.to_string())]);
        }
    }

    /// After committing: untick Amend, and the message as the settings
    /// say (D-651: empty, or the template).
    pub fn committed(&self, tree: &mut WidgetTree, message: &str) {
        self.set_message(tree, message);
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        if let Some(t) = tree.get_mut::<Toggle>(ids.amend) {
            t.set_on(false);
        }
        if !tree.is_hidden(ids.amend_box) {
            tree.set_hidden(ids.amend_box, true);
            tree.set_needs_layout();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(p: &str, kind: StatusKind) -> FileStatus {
        FileStatus {
            path: PathBuf::from("/r").join(p),
            kind,
        }
    }

    #[test]
    fn changes_ticked_unversioned_not_and_ticks_kept() {
        let mut l = ChangesList::new(
            PathBuf::from("/r"),
            Rc::default(),
            Rc::new(|_| oxide_ui::icons::text().clone()),
            Rc::default(),
        );
        l.set_status(&[
            st("a.rs", StatusKind::Modified),
            st("new.rs", StatusKind::Untracked),
        ]);
        assert_eq!(l.rows.len(), 4, "two groups, two files");
        assert_eq!(l.checked(), [PathBuf::from("/r/a.rs")]);
        // Tick the unversioned group; a new status keeps the ticks.
        l.toggle(2);
        l.set_status(&[
            st("a.rs", StatusKind::Modified),
            st("b.rs", StatusKind::Added),
            st("new.rs", StatusKind::Untracked),
        ]);
        assert_eq!(l.checked().len(), 3);
        // Untick the Changes group.
        l.toggle(0);
        assert_eq!(l.checked(), [PathBuf::from("/r/new.rs")]);
    }

    /// Merge Conflicts (S15): first, never ticked, with Resolve (and
    /// Abort while an operation is stopped).
    #[test]
    fn conflicts_come_first_unticked() {
        let mut l = ChangesList::new(
            PathBuf::from("/r"),
            Rc::default(),
            Rc::new(|_| oxide_ui::icons::text().clone()),
            Rc::default(),
        );
        l.set_status(&[
            st("a.rs", StatusKind::Modified),
            st("c.rs", StatusKind::Conflicted),
        ]);
        assert_eq!(l.label(0).0, "Merge Conflicts");
        assert_eq!(l.label(1).0, "c.rs");
        assert_eq!(l.label(2).0, "Changes");
        assert_eq!(l.checked(), [PathBuf::from("/r/a.rs")]);
        l.toggle(1);
        assert_eq!(l.checked(), [PathBuf::from("/r/a.rs")], "not tickable");
        assert!(l.set_operation(Some("Merge".into())));
        assert!(!l.set_operation(Some("Merge".into())));
    }

    /// A closed group stays closed, and only it, when a changelist is
    /// added or the layout changes.
    #[test]
    fn closed_groups_are_their_own() {
        let mut l = ChangesList::new(
            PathBuf::from("/r"),
            Rc::default(),
            Rc::new(|_| oxide_ui::icons::text().clone()),
            Rc::default(),
        );
        l.set_status(&[
            st("a.rs", StatusKind::Modified),
            st("n.rs", StatusKind::Untracked),
        ]);
        l.folded.insert(Group::Unversioned);
        l.lists.borrow_mut().names.push("Later".into());
        l.regroup();
        let titles =
            |l: &ChangesList| -> Vec<String> { (0..l.rows.len()).map(|r| l.label(r).0).collect() };
        assert_eq!(
            titles(&l),
            ["Changes", "a.rs", "Later", "Unversioned Files"]
        );
        assert!(l.set_layout(Layout::StagingArea));
        assert!(!l.set_layout(Layout::StagingArea));
        l.set_stage(&[oxide_vcs::StageEntry {
            path: PathBuf::from("/r/n.rs"),
            staged: None,
            unstaged: None,
            untracked: true,
            unmerged: false,
        }]);
        assert_eq!(titles(&l), ["Untracked", "n.rs"]);
    }

    /// Show Ignored Files (S15): a group of their own after the others,
    /// never ticked, never rolled back, kept through new statuses and the
    /// staging area's view.
    #[test]
    fn ignored_files_are_a_group_never_ticked() {
        let mut l = ChangesList::new(
            PathBuf::from("/r"),
            Rc::default(),
            Rc::new(|_| oxide_ui::icons::text().clone()),
            Rc::default(),
        );
        l.set_status(&[st("a.rs", StatusKind::Modified)]);
        assert!(l.set_ignored(vec![PathBuf::from("/r/target")]));
        assert_eq!(l.rows.len(), 4, "Changes, a.rs, Ignored Files, target");
        assert_eq!(l.label(2).0, "Ignored Files");
        assert_eq!(l.label(3).0, "target");
        l.toggle(2);
        l.toggle(3);
        assert_eq!(l.checked(), [PathBuf::from("/r/a.rs")], "not ticked");
        l.selected = Some(3);
        assert!(l.for_rollback().is_empty(), "not rolled back");
        // A new status keeps them; the staging area's view too.
        l.set_status(&[st("b.rs", StatusKind::Added)]);
        assert_eq!(l.rows.len(), 4);
        l.set_layout(Layout::StagingArea);
        assert_eq!(l.label(0).0, "Ignored Files");
        l.set_stage(&[]);
        assert_eq!(l.rows.len(), 2);
        // Off: gone.
        assert!(l.set_ignored(Vec::new()));
        assert!(l.rows.is_empty());
    }
}
