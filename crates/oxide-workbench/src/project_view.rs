//! The Project view, as IntelliJ's (S13):
//!
//! - **Options ▸ Behavior** (D-730): Always Select Opened File (the tree
//!   follows the editor), Open Files with Single Click, Open Directories
//!   with Single Click and Enable Preview Tab, kept as settings.
//! - **Problem files** (D-731): files with errors, and the folders holding
//!   them, get a red wave under their names.
//! - **Ignored Files and Folders** (D-732): names left out everywhere.
//! - **The context menu's other rows** (D-733, D-734): Find Usages of a
//!   file, Find and Replace in Files in a folder, Inspect Code, Refactor
//!   ▸, Bookmarks ▸, Reformat Code and Optimize Imports on files and
//!   folders, Override File Type, Local History, Reload from Disk,
//!   Compare With… and Compare File with Editor.
//! - **Scopes and file colours** (D-735, D-736): the project's named
//!   scopes and the colours of files in them, in the tree and the tabs.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_lsp::Severity;
use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::tree::{Badge, TreeView};
use serde_json::{Value, json};

use crate::scopes::{self, Facts, Matcher, Scopes};
use crate::{CtxAct, FilePrompt, FormatRun, ToolMenuAct, Workbench, settings, usages, vcs_locks};

/// A bookmark on a file or folder itself, not a line of it (D-733).
pub(crate) const WHOLE: usize = usize::MAX;

/// How long Find Usages waits for the language servers (D-733).
const USAGES_WAIT: Duration = Duration::from_secs(5);
/// Reformatting a folder (D-734): files opened at a time, and how long
/// their servers have to take them up.
const FORMAT_BATCH: usize = 16;
const FORMAT_OPEN_WAIT: Duration = Duration::from_secs(20);

/// The Options ▸ Behavior rows (D-730): title and setting.
const BEHAVIOR: [(&str, &str); 4] = [
    (
        "Always Select Opened File",
        "project_view.autoscroll_from_source",
    ),
    (
        "Open Files with Single Click",
        "project_view.single_click_open",
    ),
    (
        "Open Directories with Single Click",
        "project_view.single_click_dirs",
    ),
    ("Enable Preview Tab", "editor.preview_tab"),
];

/// The Project view's appearance settings (S22).
pub const SHOW_MEMBERS: &str = "project_view.show_members";
pub const SHOW_EXCLUDED: &str = "project_view.show_excluded";
pub const FOLDERS_ON_TOP: &str = "project_view.folders_on_top";
pub const FILE_DETAILS: &str = "project_view.file_details";
pub const SORT: &str = "project_view.sort";
pub const FILE_NESTING: &str = "project_view.file_nesting";
pub const NESTING_RULES: &str = "project_view.nesting_rules";

/// The Options ▸ Appearance rows (S22): title and setting.
const APPEARANCE: [(&str, &str); 5] = [
    ("Show Members", SHOW_MEMBERS),
    ("Show Excluded Files", SHOW_EXCLUDED),
    ("Folders Always on Top", FOLDERS_ON_TOP),
    ("File Details", FILE_DETAILS),
    ("File Nesting", FILE_NESTING),
];

/// The Options ▸ Sort By rows (S22): title and value.
const SORTS: [(&str, &str); 3] = [
    ("Name", "name"),
    ("Type", "type"),
    ("Modification Time", "modified"),
];

/// IntelliJ's file nesting rules for files made from others (S22): maps
/// and minified copies. A project's tools add theirs (their profiles'
/// `nested_files`: a manifest's lock file under it).
pub fn nesting_default() -> Value {
    json!([
        ".ts: .js; .js.map; .d.ts",
        ".tsx: .js; .js.map; .jsx",
        ".js: .js.map; .min.js; .min.js.map",
        ".css: .css.map; .min.css; .min.css.map",
        ".scss: .css; .css.map; .min.css",
        ".less: .css; .css.map; .min.css",
    ])
}

/// The rules of the setting's rows: `parent: child; child`, bad rows
/// skipped.
pub fn nesting_rules(rows: &Value) -> Vec<oxide_ui::tree::NestingRule> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let (parent, children) = r.as_str()?.split_once(':')?;
            let children: Vec<String> = children
                .split(';')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .collect();
            let parent = parent.trim();
            (!parent.is_empty() && !children.is_empty()).then(|| oxide_ui::tree::NestingRule {
                parent: parent.to_string(),
                children,
            })
        })
        .collect()
}

/// A file's details (S22: File Details): its size, and when it changed.
fn file_details(path: &Path) -> Option<Vec<String>> {
    let m = std::fs::metadata(path).ok()?;
    if m.is_dir() {
        return None;
    }
    let size = match m.len() {
        n if n < 1024 => format!("{n} B"),
        n if n < 1024 * 1024 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{:.1} MB", n as f64 / (1024.0 * 1024.0)),
    };
    let secs = |t: std::time::SystemTime| {
        t.duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    };
    let now = secs(std::time::SystemTime::now());
    let when = m
        .modified()
        .ok()
        .map(|t| oxide_vcs::when(secs(t), oxide_ui::local_utc_offset(), now))
        .unwrap_or_default();
    Some(vec![size, when])
}

/// A context menu row's work (D-733, D-734).
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    FindUsages(PathBuf),
    /// Find (false) or Replace (true) in Files, in a folder.
    FindInDir(PathBuf, bool),
    InspectCode(Vec<PathBuf>),
    /// Refactor ▸ Copy…: a copy beside it, named.
    Copy(PathBuf),
    /// Bookmarks ▸ Add (true) or Remove a bookmark on files or folders.
    Bookmark(Vec<PathBuf>, bool),
    ShowBookmarks,
    /// Reformat Code (true) or Optimize Imports (false) on files and
    /// folders: a dialog for folders, at once for files.
    Format(Vec<PathBuf>, bool),
    /// Update Copyright… on these (S23).
    Copyright(Vec<PathBuf>),
    /// Compare With…: another file to choose.
    CompareWith(PathBuf),
    /// Two files selected: compared.
    CompareFiles(PathBuf, PathBuf),
    CompareWithEditor(PathBuf),
    /// Show History: a file's (its revisions), or a folder's, the
    /// project's or several files' (their changes, D-815).
    LocalHistory(Vec<PathBuf>),
    /// Put Label… (D-817).
    PutLabel,
    /// An external tool (its action) run on a file or folder (D-818).
    RunTool(oxide_ui::kit::Action, PathBuf),
    Reload(Vec<PathBuf>),
    /// Override File Type ▸ the list, or a type chosen (`None`: revert).
    ChooseFileType(PathBuf),
    FileType(PathBuf, Option<&'static str>),
}

/// Find Usages of a file or folder under way (D-733): the servers asked
/// what a rename would change, and the languages' own file references.
struct FileUsages {
    path: PathBuf,
    waiting: Vec<(usize, oxide_lsp::RequestId)>,
    edits: Vec<oxide_lsp::WorkspaceEdit>,
    deadline: Instant,
}

/// Reformat Code or Optimize Imports over many files (D-734): a batch of
/// hidden editors at a time, saved and closed when done.
struct DirFormat {
    queue: std::collections::VecDeque<PathBuf>,
    /// The batch: editors, and those opened for it (to close).
    batch: Vec<WidgetId>,
    opened: Vec<WidgetId>,
    since: Instant,
    formatting: bool,
    reformat: bool,
    imports: bool,
    done: usize,
    /// Files whose save failed (read-only, say): not counted as done
    /// (D-739).
    failed: Vec<PathBuf>,
}

/// The Reformat Code / Optimize Imports dialog for folders (D-734).
struct FormatDialog {
    dialog: crate::reformat_dialog::FilesDialog,
    paths: Vec<PathBuf>,
}

/// Reload from Disk asked to drop unsaved edits (D-734).
type ReloadAsk = (WidgetId, Rc<Cell<Option<usize>>>, Vec<PathBuf>);

#[derive(Default)]
pub(crate) struct State {
    /// The file Always Select Opened File last selected.
    revealed: Option<PathBuf>,
    /// What the problem marks were worked out for: the diagnostics'
    /// generation, the open files, the setting.
    problems_for: Option<(u64, usize, bool)>,
    /// The bookmarks the tree's badges show, and the locks' generation.
    badges_for: Option<(Vec<(PathBuf, usize)>, u64)>,
    /// The ignored names applied (D-732); `None` before the first.
    ignored: Option<Vec<String>>,
    /// The appearance applied (S22): sort, folders mixed, excluded
    /// hidden, nesting, members; `None` before the first.
    appearance: Option<Appearance>,
    /// What the file details were worked out for (S22).
    details_for: Option<(bool, u64, PathBuf)>,
    /// The project's scopes and file colours (D-735), and whether
    /// they've been read.
    pub scopes: Scopes,
    loaded: bool,
    /// Bumped when scopes, colours, folders or Git change: tints again.
    pub generation: u64,
    tinted_for: Option<(u64, u64, bool, bool)>,
    /// Whether the trees have tints, and what they were worked out for.
    tree_tinted: bool,
    tree_tinted_for: Option<ScopeKey>,
    /// The facts scopes were last matched against, and for what.
    facts_cache: RefCell<Option<(FactsKey, Arc<Facts>)>>,
    /// The Scopes or File Colors page open in Settings (D-735).
    pub page: Option<crate::scopes_page::Page>,
    /// Their working copy, kept while the Settings window is open, from
    /// page to page, until OK, Apply or Cancel (D-738).
    pub working: Option<Rc<RefCell<Scopes>>>,
    usages: Option<FileUsages>,
    /// Find Usages' requests given up on (the wait over): their late
    /// answers are dropped as they come (D-739).
    usages_abandoned: Vec<(usize, oxide_lsp::RequestId)>,
    format: Option<DirFormat>,
    format_dialog: Option<FormatDialog>,
    reload_ask: Option<ReloadAsk>,
    /// Compare With…: the file, waiting for the chooser's answer.
    compare_pick: Option<PathBuf>,
    compare_asked: bool,
    compare_chosen: Rc<RefCell<Vec<(PathBuf, PathBuf)>>>,
    /// The Project window's title, a switch of views (D-735): the
    /// scopes offered after the profiles' views, and the one shown.
    pub title: Option<WidgetId>,
    offered: Vec<String>,
    pub(crate) scope_view: Option<String>,
    /// The whole tree while a scope's view shows part of it, and what
    /// that part was worked out for.
    pub full_tree: Option<oxide_ui::tree::FileTree>,
    pub scoped_for: Option<ScopeKey>,
}

type Appearance = (
    oxide_ui::tree::SortBy,
    bool,
    bool,
    Vec<oxide_ui::tree::NestingRule>,
    bool,
);

/// What a scope's files were worked out for: the scopes' and folders'
/// generation, and a hash of the open, current and changed files it
/// reads.
pub(crate) type ScopeKey = (u64, u64);
type FactsKey = (u64, u64, Vec<PathBuf>, Option<PathBuf>, bool);

impl State {
    /// With the Project window's title (its switch of views).
    pub fn with_title(title: Option<WidgetId>) -> Self {
        Self {
            title,
            ..Default::default()
        }
    }

    /// What the workspace state keeps (local scopes and colours, file
    /// type overrides by path from the root).
    pub fn to_json(&self, root: &Path) -> Value {
        let types: serde_json::Map<String, Value> = crate::language::file_type_overrides()
            .into_iter()
            .filter_map(|(p, e)| {
                let rel = p.strip_prefix(root).ok()?;
                Some((rel.to_string_lossy().replace('\\', "/"), json!(e)))
            })
            .collect();
        json!({
            "scopes": self.scopes.local_json(),
            "file_types": types,
        })
    }

    pub fn load_json(&mut self, v: &Value, root: &Path) {
        self.scopes = Scopes::load(root, &v["scopes"]);
        self.loaded = true;
        self.generation += 1;
        for (rel, e) in v["file_types"].as_object().into_iter().flatten() {
            if let Some(e) = e.as_str() {
                crate::language::set_file_type_override(&root.join(rel), Some(e.to_string()));
            }
        }
    }
}

/// `path` from `root`, `/`-separated.
fn rel(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|r| r.to_string_lossy().replace('\\', "/"))
}

/// A file's or folder's name.
fn name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

impl Workbench {
    // ── Options ▸ Behavior (D-730) ──────────────────────────────────────

    /// The Project window's own Options rows: Behavior ▸ its toggles,
    /// each checked when on.
    pub(crate) fn project_view_options(&self, acts: &mut Vec<ToolMenuAct>) -> Vec<MenuEntry> {
        let checked = oxide_ui::icons::actions_checked();
        let rows: Vec<MenuEntry> = BEHAVIOR
            .iter()
            .map(|(title, key)| {
                acts.push(ToolMenuAct::Toggle(key));
                let row = MenuRow::new(*title, acts.len() - 1);
                if self.settings.bool(key) {
                    row.icon(checked).into()
                } else {
                    row.into()
                }
            })
            .collect();
        // Appearance and Sort By (S22).
        let appearance: Vec<MenuEntry> = APPEARANCE
            .iter()
            .map(|(title, key)| {
                acts.push(ToolMenuAct::Toggle(key));
                let row = MenuRow::new(*title, acts.len() - 1);
                if self.settings.bool(key) {
                    row.icon(checked).into()
                } else {
                    row.into()
                }
            })
            .collect();
        let sort = self.settings.text(SORT);
        let sorts: Vec<MenuEntry> = SORTS
            .iter()
            .map(|(title, value)| {
                acts.push(ToolMenuAct::Sort(value));
                let row = MenuRow::new(*title, acts.len() - 1);
                if sort == *value {
                    row.icon(checked).into()
                } else {
                    row.into()
                }
            })
            .collect();
        vec![
            MenuRow::submenu("Appearance", appearance).into(),
            MenuRow::submenu("Sort By", sorts).into(),
            MenuRow::submenu("Behavior", rows).into(),
            MenuEntry::Separator,
        ]
    }

    /// A Sort By row chosen (S22).
    pub(crate) fn set_view_sort(&mut self, tree: &mut WidgetTree, value: &str) {
        self.settings
            .set(SORT, Some(Value::from(value)), settings::Scope::Global);
        self.save_settings();
        self.apply_settings(tree);
    }

    /// The Project view's appearance (S22) from the settings, into the
    /// folders' rules: the project scanned again when it changes.
    pub(crate) fn apply_project_view_appearance(&mut self, tree: &mut WidgetTree) {
        let sort = match self.settings.text(SORT).as_str() {
            "type" => oxide_ui::tree::SortBy::Type,
            "modified" => oxide_ui::tree::SortBy::Modified,
            _ => oxide_ui::tree::SortBy::Name,
        };
        let nesting = if self.settings.bool(FILE_NESTING) {
            let mut rows = self.settings.get(NESTING_RULES);
            if let Some(a) = rows.as_array_mut() {
                a.extend(self.profile_nesting.iter().map(|r| Value::from(r.as_str())));
            }
            nesting_rules(&rows)
        } else {
            Vec::new()
        };
        let members = self.settings.bool(SHOW_MEMBERS);
        let key = (
            sort,
            !self.settings.bool(FOLDERS_ON_TOP),
            !self.settings.bool(SHOW_EXCLUDED),
            nesting,
            members,
        );
        if self.pv.appearance.as_ref() == Some(&key) {
            return;
        }
        // Read again only for what the tree can't be arranged into from
        // what it has: excluded folders shown again, members dropped.
        let scan = self
            .pv
            .appearance
            .as_ref()
            .is_some_and(|old| (old.2 && !key.2) || (old.4 && !key.4));
        let (sort, mixed, hide, nesting, members) = key.clone();
        self.pv.appearance = Some(key);
        self.folders.sort = sort;
        self.folders.folders_mixed = mixed;
        self.folders.hide_excluded = hide;
        self.folders.nesting = nesting;
        self.folders.members = members.then(|| {
            let icons = self
                .symbol_icons
                .iter()
                .map(|i| (i.grammar, i.icon))
                .collect();
            self.syntax.members_of(icons)
        });
        if !scan {
            // Arranged in memory rather than read again (the window's
            // first scan was made without them).
            let rules = self.folders.rules();
            for v in self.project_trees(tree) {
                if let Some(t) = tree.get_mut_quiet::<TreeView>(v) {
                    let mut arranged = t.tree.clone();
                    arranged.arrange(&rules);
                    t.set_scan_rules(rules.clone());
                    t.set_tree(arranged);
                    let f = tree.frame(v);
                    tree.invalidate(f);
                }
            }
            self.pv.full_tree = None;
            self.pv.scoped_for = None;
        } else {
            self.rescan_project(tree);
        }
    }

    /// File Details (S22): each file's size and time, for the project
    /// tree's nodes, when it's on (else none). Worked out when the tree
    /// changes.
    pub(crate) fn apply_file_details(&mut self, tree: &mut WidgetTree) {
        let on = self.settings.bool(FILE_DETAILS);
        for v in self.project_trees(tree) {
            let Some(t) = tree.get_mut_quiet::<TreeView>(v) else {
                continue;
            };
            let key = (
                on,
                t.tree.nodes.len() as u64 ^ (self.pv.generation << 32),
                t.tree.root.clone(),
            );
            let have = t.node_details().iter().any(Option::is_some);
            if !on && !have {
                continue;
            }
            if on && have && self.pv.details_for.as_ref() == Some(&key) {
                continue;
            }
            let details: Vec<Option<Vec<String>>> = if on {
                (0..t.tree.nodes.len() as u32)
                    .map(|i| {
                        let n = &t.tree.nodes[i as usize];
                        if n.is_dir || n.member.is_some() {
                            None
                        } else {
                            file_details(&t.tree.root.join(t.tree.path(i)))
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };
            t.set_details_inline(true);
            t.set_node_details(details);
            self.pv.details_for = Some(key);
            let f = tree.frame(v);
            tree.invalidate(f);
        }
    }

    /// A Behavior row chosen: its setting turned over, saved and applied.
    pub(crate) fn toggle_view_option(&mut self, tree: &mut WidgetTree, key: &str) {
        let on = !self.settings.bool(key);
        self.settings
            .set(key, Some(Value::Bool(on)), settings::Scope::Global);
        self.save_settings();
        self.apply_settings(tree);
        if key == "project_view.autoscroll_from_source" && on {
            self.pv.revealed = None;
        }
    }

    /// Settings the Project view follows (D-730, D-732), applied.
    pub(crate) fn apply_project_view_settings(&mut self, tree: &mut WidgetTree) {
        self.apply_project_view_appearance(tree);
        let dirs = self.settings.bool("project_view.single_click_dirs");
        for v in self.project_trees(tree) {
            if let Some(t) = tree.get_mut_quiet::<TreeView>(v) {
                t.set_single_click_dirs(dirs);
            }
        }
        // Ignored names (D-732): left out of search, the index and the
        // watcher; the tree, scanned before, loses them (from memory the
        // first time, from the disk after).
        let ignored = crate::folders::ignored_patterns(&self.settings.text("files.ignored"));
        if self.pv.ignored.as_ref() != Some(&ignored) {
            let first = self.pv.ignored.is_none();
            self.pv.ignored = Some(ignored.clone());
            self.folders.ignored = ignored;
            self.apply_folders();
            if first {
                let rules = self.folders.rules();
                for v in self.project_trees(tree) {
                    if let Some(t) = tree.get_mut_quiet::<TreeView>(v) {
                        let pruned = t.tree.pruned(&|n, _| rules.is_ignored(n));
                        if pruned.nodes.len() != t.tree.nodes.len() {
                            t.set_tree(pruned);
                        }
                        t.set_scan_rules(rules.clone());
                        let f = tree.frame(v);
                        tree.invalidate(f);
                    }
                }
            } else {
                self.rescan_project(tree);
            }
            self.pv.generation += 1;
        }
        self.pv.problems_for = None;
        self.pv.tinted_for = None;
    }

    /// The trees showing the project's files (the Project window's, and
    /// any other window's on the same folder).
    pub(crate) fn project_trees(&self, tree: &mut WidgetTree) -> Vec<WidgetId> {
        let mut out = Vec::new();
        let mut stack: Vec<WidgetId> = self
            .areas
            .iter()
            .flat_map(|a| a.windows.iter().map(|w| w.1))
            .collect();
        while let Some(id) = stack.pop() {
            if let Some(v) = tree.get_mut_quiet::<TreeView>(id) {
                if v.tree.root == self.root_dir {
                    out.push(id);
                }
                continue;
            }
            stack.extend(tree.children(id).iter().copied());
        }
        out
    }

    /// Each frame: the tree follows the editor, its marks follow the
    /// problems and bookmarks, its colours the scopes; the menu's work
    /// goes on. Nothing here asks the system anything unless something
    /// changed (D-367).
    pub(crate) fn sync_project_view(&mut self, tree: &mut WidgetTree) {
        if !self.pv.loaded {
            // A project opened without remembered state: its shared
            // scopes still.
            self.pv.scopes = Scopes::load(&self.root_dir, &Value::Null);
            self.pv.loaded = true;
            self.pv.generation += 1;
        }
        // Always Select Opened File (D-730).
        let active = self.editors.active().map(|d| d.path.clone());
        if active != self.pv.revealed {
            self.pv.revealed = active;
            if self.settings.bool("project_view.autoscroll_from_source") {
                self.select_opened_file(tree);
            }
        }
        self.sync_scope_views(tree);
        self.sync_scratches(tree);
        self.sync_problem_marks(tree);
        self.apply_file_details(tree);
        self.sync_badges(tree);
        self.sync_file_colors(tree);
        self.sync_inspection_scopes(tree);
        self.poll_file_usages(tree);
        self.poll_dir_format(tree);
        self.poll_format_dialog(tree);
        self.poll_reload_ask(tree);
        let chosen: Vec<(PathBuf, PathBuf)> =
            self.pv.compare_chosen.borrow_mut().drain(..).collect();
        for (a, b) in chosen {
            self.compare_files(tree, &a, &b);
        }
    }

    /// An action with the Project view focused, on its selection, as
    /// IntelliJ's: Toggle Bookmark (F3), Find Usages (⌥F7), Reformat Code
    /// (⌥⌘L), Optimize Imports (⌃⌥O), and Find or Replace in Files (in
    /// the selected folder). Whether it was one.
    pub(crate) fn project_tree_action(
        &mut self,
        tree: &mut WidgetTree,
        action: &oxide_ui::kit::Action,
    ) -> bool {
        use oxide_ui::kit::actions as a;
        let ours = [
            a::TOGGLE_BOOKMARK,
            a::FIND_USAGES,
            a::REFORMAT_CODE,
            a::OPTIMIZE_IMPORTS,
            a::FIND_IN_FILES,
            a::REPLACE_IN_FILES,
        ];
        if !ours.contains(action) {
            return false;
        }
        let Some((main, selected)) = self.project_tree_selection(tree) else {
            return false;
        };
        let selected = if selected.is_empty() {
            vec![main.clone()]
        } else {
            selected
        };
        let act = if *action == a::TOGGLE_BOOKMARK {
            let marked = selected
                .iter()
                .all(|p| self.bookmarks.contains(&(p.clone(), WHOLE)));
            Act::Bookmark(selected, !marked)
        } else if *action == a::FIND_USAGES {
            if main == self.root_dir {
                return false;
            }
            Act::FindUsages(main)
        } else if *action == a::REFORMAT_CODE {
            Act::Format(selected, true)
        } else if *action == a::OPTIMIZE_IMPORTS {
            Act::Format(selected, false)
        } else {
            // In the selected folder (a file's own).
            let dir = if main.is_dir() {
                main
            } else {
                main.parent()
                    .map_or_else(|| self.root_dir.clone(), Path::to_path_buf)
            };
            Act::FindInDir(dir, *action == a::REPLACE_IN_FILES)
        };
        self.run_project_act(tree, act);
        true
    }

    /// Files a single click opened (D-730): the setting decides.
    pub(crate) fn single_click_opens(&self) -> bool {
        self.settings.bool("project_view.single_click_open")
    }

    // ── Problem files (D-731) ───────────────────────────────────────────

    /// Files with errors, and their folders, by path from the root.
    fn problem_paths(&self) -> HashSet<String> {
        let mut files: HashMap<PathBuf, bool> = self
            .analysis
            .checked
            .iter()
            .map(|(p, d)| (p.clone(), d.iter().any(|d| d.severity == Severity::Error)))
            .collect();
        // Open files' own diagnostics are newer.
        for (e, p) in self.all_docs() {
            let errors = self
                .analysis
                .diagnostics_of(e)
                .iter()
                .any(|d| d.severity == Severity::Error);
            files.insert(p, errors);
        }
        let mut out = HashSet::new();
        for (p, errors) in files {
            if !errors {
                continue;
            }
            let Some(r) = rel(&self.root_dir, &p) else {
                continue;
            };
            let mut at = r.as_str();
            out.insert(at.to_string());
            while let Some((dir, _)) = at.rsplit_once('/') {
                out.insert(dir.to_string());
                at = dir;
            }
        }
        out
    }

    fn sync_problem_marks(&mut self, tree: &mut WidgetTree) {
        let on = self.settings.bool("project_view.highlight_problems");
        let key = (
            self.analysis.diagnostics_generation,
            self.editors.docs.len(),
            on,
        );
        if self.pv.problems_for == Some(key) {
            return;
        }
        self.pv.problems_for = Some(key);
        let marks = if on {
            self.problem_paths()
        } else {
            HashSet::new()
        };
        for v in self.project_trees(tree) {
            if let Some(t) = tree.get_mut_quiet::<TreeView>(v)
                && t.set_problems(marks.clone())
            {
                let f = tree.frame(v);
                tree.invalidate(f);
            }
        }
    }

    // ── Bookmarks on files and folders (D-733), locks ──────────────────────────

    fn sync_badges(&mut self, tree: &mut WidgetTree) {
        let locks = self.git.locks.generation;
        let shown = self.pv.badges_for.as_ref();
        if shown.is_some_and(|(b, l)| *b == self.bookmarks && *l == locks) {
            return;
        }
        self.pv.badges_for = Some((self.bookmarks.clone(), locks));
        let mark = Badge {
            icon: oxide_ui::icons::bookmark().clone(),
            text: String::new(),
        };
        let marked = self.bookmarks.iter().filter(|(_, l)| *l == WHOLE);
        let marked = marked.map(|(p, _)| (p, mark.clone()));
        let locked = self.git.locked().map(|l| (&l.path, vcs_locks::badge(l)));
        let mut badges: HashMap<String, Vec<Badge>> = HashMap::new();
        for (path, badge) in marked.chain(locked) {
            if let Some(path) = rel(&self.root_dir, path) {
                badges.entry(path).or_default().push(badge);
            }
        }
        for v in self.project_trees(tree) {
            if let Some(t) = tree.get_mut_quiet::<TreeView>(v)
                && t.set_badges(badges.clone())
            {
                let f = tree.frame(v);
                tree.invalidate(f);
            }
        }
    }

    /// Select `path` in the Project view, opening its folders.
    pub(crate) fn reveal_in_project(&mut self, tree: &mut WidgetTree, path: &Path) {
        let Some(v) = self.project_tree_view(tree) else {
            return;
        };
        if let Some(t) = tree.get_mut_quiet::<TreeView>(v)
            && let Some(n) = t.tree.find(path)
        {
            t.select_node(n);
            let f = tree.frame(v);
            tree.invalidate(f);
            tree.set_focus(Some(v));
        }
    }

    fn set_bookmarks_on(&mut self, paths: &[PathBuf], add: bool) {
        for p in paths {
            let mark = (p.clone(), WHOLE);
            let has = self.bookmarks.contains(&mark);
            if add && !has {
                self.bookmarks.push(mark);
            } else if !add && has {
                self.bookmarks.retain(|b| *b != mark);
            }
        }
    }

    // ── Scopes and file colours (D-735, D-736) ──────────────────────────

    /// What matching scopes needs now: the folders' kinds, the open,
    /// current and changed files, the user's scopes.
    pub(crate) fn scope_facts(&self, tree: &mut WidgetTree) -> Arc<Facts> {
        let mut roots = Vec::new();
        let mut add = |t: &oxide_ui::tree::FileTree| {
            for (id, n) in t.nodes.iter().enumerate() {
                if let Some(k) = n.kind
                    && k != oxide_ui::tree::FolderKind::Excluded
                {
                    roots.push((t.path(id as u32), k));
                }
            }
        };
        // The whole tree's kinds: while a scope's view shows, the tree on
        // screen holds only its part (D-739).
        if let Some(full) = &self.pv.full_tree {
            add(full);
        } else if let Some(v) = self.project_tree_view(tree)
            && let Some(t) = tree.get_mut_quiet::<TreeView>(v)
        {
            add(&t.tree);
        }
        let root = &self.root_dir;
        Arc::new(Facts {
            roots,
            excluded: self.excluded.clone(),
            open: self
                .all_docs()
                .iter()
                .filter_map(|(_, p)| rel(root, p))
                .collect(),
            current: self.editors.active().and_then(|d| rel(root, &d.path)),
            changed: self
                .git
                .status
                .keys()
                .filter_map(|p| rel(root, p))
                .collect(),
            named: scopes::parse_all(&self.pv.scopes.scopes),
        })
    }

    /// [`Self::scope_facts`], gathered again only when they may have
    /// changed: the per-frame syncs mustn't walk the tree each frame
    /// (D-367).
    fn scope_facts_cached(&self, tree: &mut WidgetTree) -> Arc<Facts> {
        let key: FactsKey = (
            self.pv.generation,
            self.git.status_generation,
            self.all_docs().into_iter().map(|(_, p)| p).collect(),
            self.editors.active().map(|d| d.path.clone()),
            self.pv.full_tree.is_some(),
        );
        if let Some((k, f)) = &*self.pv.facts_cache.borrow()
            && *k == key
        {
            return f.clone();
        }
        let f = self.scope_facts(tree);
        *self.pv.facts_cache.borrow_mut() = Some((key, f.clone()));
        f
    }

    /// What a scope's files must be worked out again for: the scopes
    /// themselves and the folders (`generation`), and of the open,
    /// current and changed files only those it reads (D-739).
    fn scope_key(&self, uses: scopes::Uses) -> ScopeKey {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if uses.open {
            for (_, p) in self.all_docs() {
                p.hash(&mut h);
            }
        }
        if uses.current {
            self.editors.active().map(|d| &d.path).hash(&mut h);
        }
        if uses.changed {
            self.git.status_generation.hash(&mut h);
        }
        (self.pv.generation, h.finish())
    }

    /// File colours (D-736): each file's colour, the first colour whose
    /// scope holds it; in the tree's rows and the editor tabs. Worked out
    /// again, and the tree repainted, only when what they depend on
    /// changes, and never while there are none (D-739).
    fn sync_file_colors(&mut self, tree: &mut WidgetTree) {
        let s = &self.settings;
        let on = s.bool("file_colors.enabled") && !self.pv.scopes.colors.is_empty();
        let in_tree = on && s.bool("file_colors.project_view");
        let in_tabs = on && s.bool("file_colors.tabs");
        if !in_tree && !in_tabs {
            let key = (self.pv.generation, 0, false, false);
            if self.pv.tinted_for == Some(key) {
                return;
            }
            self.pv.tinted_for = Some(key);
            if self.pv.tree_tinted {
                self.pv.tree_tinted = false;
                for v in self.project_trees(tree) {
                    if let Some(t) = tree.get_mut_quiet::<TreeView>(v) {
                        t.set_tints(None);
                        let f = tree.frame(v);
                        tree.invalidate(f);
                    }
                }
            }
            self.set_tab_tints(tree, HashMap::new());
            return;
        }
        let facts = self.scope_facts_cached(tree);
        let colors: Vec<(Matcher, oxide_ui::theme::Token)> = self
            .pv
            .scopes
            .colors
            .iter()
            .filter_map(|c| {
                Some((
                    Matcher::named(&c.scope, facts.clone())?,
                    scopes::color_token(&c.color)?,
                ))
            })
            .collect();
        let uses = colors
            .iter()
            .fold(scopes::Uses::default(), |u, (m, _)| u.or(m.uses()));
        let (generation, hash) = self.scope_key(uses);
        // The open files decide which tabs are tinted.
        let docs: Vec<PathBuf> = self.all_docs().into_iter().map(|(_, p)| p).collect();
        let tabs_hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            docs.hash(&mut h);
            hash.hash(&mut h);
            h.finish()
        };
        let key = (generation, tabs_hash, in_tree, in_tabs);
        if self.pv.tinted_for == Some(key) {
            return;
        }
        let tree_changed =
            self.pv.tree_tinted_for != Some((generation, hash)) || in_tree != self.pv.tree_tinted;
        self.pv.tinted_for = Some(key);
        let colors = Rc::new(colors);
        let tint = {
            let colors = colors.clone();
            move |rel: &str| colors.iter().find(|(m, _)| m.matches(rel)).map(|(_, t)| *t)
        };
        if tree_changed && (in_tree || self.pv.tree_tinted) {
            for v in self.project_trees(tree) {
                if let Some(t) = tree.get_mut_quiet::<TreeView>(v) {
                    if in_tree {
                        let tint = tint.clone();
                        t.set_tints(Some(Rc::new(move |rel: &str, is_dir: bool| {
                            // Folders aren't in a scope of files themselves.
                            (!is_dir).then(|| tint(rel)).flatten().map(|t| t.get())
                        })));
                    } else {
                        t.set_tints(None);
                    }
                    let f = tree.frame(v);
                    tree.invalidate(f);
                }
            }
        }
        self.pv.tree_tinted = in_tree;
        self.pv.tree_tinted_for = Some((generation, hash));
        let root = self.root_dir.clone();
        let tints: HashMap<PathBuf, oxide_ui::theme::Paint> = if in_tabs {
            docs.into_iter()
                .filter_map(|p| {
                    let t = tint(&rel(&root, &p)?)?;
                    Some((p, t.into()))
                })
                .collect()
        } else {
            HashMap::new()
        };
        self.set_tab_tints(tree, tints);
    }

    /// Files' scope colours for search results (S19: Recent Files,
    /// Search Everywhere, Find), while File Colors are on and used there.
    pub(crate) fn search_tint(&mut self, tree: &mut WidgetTree) -> Option<scopes::FileTint> {
        let s = &self.settings;
        if !s.bool("file_colors.enabled")
            || !s.bool(crate::settings::FILE_COLORS_SEARCH)
            || self.pv.scopes.colors.is_empty()
        {
            return None;
        }
        let facts = self.scope_facts_cached(tree);
        let colors: Vec<(Matcher, oxide_ui::theme::Token)> = self
            .pv
            .scopes
            .colors
            .iter()
            .filter_map(|c| {
                Some((
                    Matcher::named(&c.scope, facts.clone())?,
                    scopes::color_token(&c.color)?,
                ))
            })
            .collect();
        let root = self.root_dir.clone();
        Some(Rc::new(move |p: &Path| {
            let r = rel(&root, p)?;
            colors.iter().find(|(m, _)| m.matches(&r)).map(|(_, t)| *t)
        }))
    }

    /// The editor tabs' file colours, the tabs redrawn where they changed.
    fn set_tab_tints(
        &mut self,
        tree: &mut WidgetTree,
        tints: HashMap<PathBuf, oxide_ui::theme::Paint>,
    ) {
        let groups = std::iter::once(&mut self.editors).chain(self.other_groups.iter_mut());
        for g in groups {
            if *g.tints.borrow() != tints {
                *g.tints.borrow_mut() = tints.clone();
                g.refresh_tabs(tree);
            }
        }
    }

    /// The Project window's title offers the scopes after the profiles'
    /// views (IntelliJ's Project Files, Open Files, Tests… and the
    /// user's); one chosen shows the files it holds, as a tree.
    fn sync_scope_views(&mut self, tree: &mut WidgetTree) {
        let Some(title) = self.pv.title else { return };
        // What's offered: every scope but Current File (one file).
        let want: Vec<String> = self
            .pv
            .scopes
            .names()
            .into_iter()
            .filter(|n| n != scopes::CURRENT_FILE)
            .collect();
        let Some((ends, len, selected)) = tree
            .get_mut_quiet::<oxide_ui::kit::widgets::PopUpButton>(title)
            .map(|b| {
                let o = b.options();
                (
                    o.ends_with(&self.pv.offered) && o.len() > self.pv.offered.len(),
                    o.len(),
                    b.selected(),
                )
            })
        else {
            return;
        };
        // The profiles' views come first (the app sets them again when
        // profiles change, dropping ours).
        let base = if ends {
            len - self.pv.offered.len()
        } else {
            len
        };
        if !ends || self.pv.offered != want {
            if let Some(b) = tree.get_mut::<oxide_ui::kit::widgets::PopUpButton>(title) {
                let mut o: Vec<String> = b.options()[..base].to_vec();
                o.extend(want.iter().cloned());
                b.set_options(o);
            }
            self.pv.offered = want;
        }
        let chosen = selected
            .checked_sub(base)
            .and_then(|i| self.pv.offered.get(i).cloned());
        if chosen.is_none() && self.pv.scope_view.is_none() {
            return;
        }
        // Worked out again only when what the scope reads changes
        // (D-739): not on every save or tab opened.
        let facts = self.scope_facts_cached(tree);
        let m = chosen.as_ref().and_then(|n| Matcher::named(n, facts));
        let key = self.scope_key(m.as_ref().map_or_else(scopes::Uses::default, Matcher::uses));
        if chosen == self.pv.scope_view && self.pv.scoped_for == Some(key) {
            return;
        }
        self.pv.scope_view = chosen.clone();
        self.pv.scoped_for = Some(key);
        let Some(v) = self.project_tree_view(tree) else {
            return;
        };
        let Some(t) = tree.get_mut_quiet::<TreeView>(v) else {
            return;
        };
        match m {
            Some(m) => {
                let full = self.pv.full_tree.get_or_insert_with(|| t.tree.clone());
                let part = full.keeping(&|rel| m.matches(rel));
                t.set_tree(part);
            }
            None => {
                if let Some(full) = self.pv.full_tree.take() {
                    t.set_tree(full);
                }
            }
        }
        let f = tree.frame(v);
        tree.invalidate(f);
    }

    // ── The context menu (D-733, D-734) ─────────────────────────────────

    /// The rows after Paste: Find Usages, Find and Replace in Files (a
    /// folder), Inspect Code, Refactor ▸, Bookmarks ▸, Reformat Code and
    /// Optimize Imports.
    pub(crate) fn project_menu_middle(
        &self,
        path: &Path,
        files: &[PathBuf],
        is_root: bool,
        acts: &mut Vec<CtxAct>,
    ) -> Vec<MenuEntry> {
        let one = files.len() == 1;
        let mut row = |title: &str, act: Act| {
            acts.push(CtxAct::Project(act));
            MenuRow::new(title, acts.len() - 1)
        };
        let mut out: Vec<MenuEntry> = vec![MenuEntry::Separator];
        out.push(
            row("Find Usages", Act::FindUsages(path.to_path_buf()))
                .keys("⌥F7")
                .enabled(one && !is_root)
                .into(),
        );
        if path.is_dir() {
            out.push(
                row("Find in Files…", Act::FindInDir(path.to_path_buf(), false))
                    .keys("⇧⌘F")
                    .into(),
            );
            out.push(
                row(
                    "Replace in Files…",
                    Act::FindInDir(path.to_path_buf(), true),
                )
                .keys("⇧⌘R")
                .into(),
            );
        }
        out.push(row("Inspect Code…", Act::InspectCode(files.to_vec())).into());
        // The project's own folder isn't renamed, moved or copied here.
        if !is_root {
            let refactor = vec![
                {
                    acts.push(CtxAct::Rename(path.to_path_buf()));
                    MenuRow::new("Rename…", acts.len() - 1)
                        .keys("⇧F6")
                        .enabled(one && !is_root)
                        .into()
                },
                {
                    acts.push(CtxAct::MoveFiles(files.to_vec()));
                    MenuRow::new("Move…", acts.len() - 1)
                        .keys("F6")
                        .enabled(!is_root)
                        .into()
                },
                {
                    acts.push(CtxAct::Project(Act::Copy(path.to_path_buf())));
                    MenuRow::new("Copy…", acts.len() - 1)
                        .keys("F5")
                        .enabled(one && !is_root)
                        .into()
                },
            ];
            out.push(MenuRow::submenu("Refactor", refactor).into());
        }
        out.push(MenuEntry::Separator);
        // Bookmarks ▸ (D-733): on the file or folder itself.
        let marked = files
            .iter()
            .all(|p| self.bookmarks.contains(&(p.clone(), WHOLE)));
        let mut marks: Vec<MenuEntry> = Vec::new();
        acts.push(CtxAct::Project(Act::Bookmark(files.to_vec(), !marked)));
        marks.push(
            MenuRow::new(
                if marked {
                    "Remove Bookmark"
                } else {
                    "Add Bookmark"
                },
                acts.len() - 1,
            )
            .keys("F3")
            .into(),
        );
        acts.push(CtxAct::Project(Act::ShowBookmarks));
        marks.push(
            MenuRow::new("Show All Bookmarks", acts.len() - 1)
                .keys("⌘F3")
                .enabled(!self.bookmarks.is_empty())
                .into(),
        );
        out.push(MenuRow::submenu("Bookmarks", marks).into());
        out.push(MenuEntry::Separator);
        acts.push(CtxAct::Project(Act::Format(files.to_vec(), true)));
        out.push(
            MenuRow::new("Reformat Code", acts.len() - 1)
                .keys("⌥⌘L")
                .into(),
        );
        acts.push(CtxAct::Project(Act::Format(files.to_vec(), false)));
        out.push(
            MenuRow::new("Optimize Imports", acts.len() - 1)
                .keys("⌃⌥O")
                .into(),
        );
        acts.push(CtxAct::Project(Act::Copyright(files.to_vec())));
        out.push(MenuRow::new("Update Copyright…", acts.len() - 1).into());
        out
    }

    /// Override File Type ▸, for a file (D-734).
    pub(crate) fn project_menu_file_type(
        &self,
        path: &Path,
        acts: &mut Vec<CtxAct>,
    ) -> Option<MenuEntry> {
        if path.is_dir() {
            return None;
        }
        Some(match crate::language::file_type_override(path) {
            Some(_) => {
                acts.push(CtxAct::Project(Act::FileType(path.to_path_buf(), None)));
                MenuRow::new("Revert File Type Override", acts.len() - 1).into()
            }
            None => {
                acts.push(CtxAct::Project(Act::ChooseFileType(path.to_path_buf())));
                MenuRow::new("Override File Type", acts.len() - 1).into()
            }
        })
    }

    /// The rows after Git ▸: Local History ▸, Reload from Disk, then
    /// Compare With… and Compare File with Editor.
    pub(crate) fn project_menu_tail(
        &self,
        path: &Path,
        files: &[PathBuf],
        acts: &mut Vec<CtxAct>,
    ) -> Vec<MenuEntry> {
        let file = !path.is_dir();
        let mut out: Vec<MenuEntry> = Vec::new();
        acts.push(CtxAct::Project(Act::LocalHistory(files.to_vec())));
        // A folder's, the project's or several files' too (D-815).
        let mut history = vec![MenuRow::new("Show History", acts.len() - 1).into()];
        acts.push(CtxAct::Project(Act::PutLabel));
        history.push(MenuEntry::Separator);
        history.push(MenuRow::new("Put Label…", acts.len() - 1).into());
        out.push(MenuRow::submenu("Local History", history).into());
        acts.push(CtxAct::Project(Act::Reload(files.to_vec())));
        out.push(MenuRow::new("Reload from Disk", acts.len() - 1).into());
        out.push(MenuEntry::Separator);
        let pair = match files {
            [a, b] if a.is_file() && b.is_file() => Some((a.clone(), b.clone())),
            _ => None,
        };
        match pair {
            Some((a, b)) => {
                acts.push(CtxAct::Project(Act::CompareFiles(a, b)));
                out.push(
                    MenuRow::new("Compare Files", acts.len() - 1)
                        .keys("⌘D")
                        .into(),
                );
            }
            None => {
                acts.push(CtxAct::Project(Act::CompareWith(path.to_path_buf())));
                out.push(
                    MenuRow::new("Compare With…", acts.len() - 1)
                        .keys("⌘D")
                        .enabled(file && files.len() == 1)
                        .into(),
                );
            }
        }
        let editor = self.editors.active().map(|d| d.path.clone());
        acts.push(CtxAct::Project(Act::CompareWithEditor(path.to_path_buf())));
        out.push(
            MenuRow::new("Compare File with Editor", acts.len() - 1)
                .enabled(file && editor.is_some_and(|e| e != path))
                .into(),
        );
        out
    }

    /// Do a row (D-733, D-734).
    pub(crate) fn run_project_act(&mut self, tree: &mut WidgetTree, act: Act) {
        match act {
            Act::FindUsages(p) => self.find_file_usages(tree, &p),
            Act::FindInDir(dir, replacing) => {
                let window = tree.root().map_or((1000.0, 700.0), |r| {
                    let f = tree.frame(r);
                    (f.w, f.h)
                });
                let shown = rel(&self.root_dir, &dir)
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| dir.display().to_string());
                self.find_in_files.set_directory(&shown);
                let scopes = self.scope_choices(tree);
                self.find_in_files.set_scopes(scopes);
                self.find_in_files.open(tree, window, None, replacing);
            }
            Act::InspectCode(paths) => self.inspect_paths(tree, &paths),
            Act::Copy(p) => {
                let (Some(dir), n) = (p.parent(), name(&p)) else {
                    return;
                };
                let free = crate::free_name(dir, &n);
                let stem = if p.is_dir() {
                    free.len()
                } else {
                    crate::stem_len(&free)
                };
                let f = tree.frame(self.editors.container);
                let at = oxide_render::Rect::new(f.x + f.w / 2.0 - 130.0, f.y + 8.0, 1.0, 1.0);
                self.file_prompt
                    .show_titled_with(tree, at, "Copy", "New name", &free, 0..stem);
                self.file_prompt_for = Some(FilePrompt::CopyAs(p.clone(), dir.to_path_buf()));
            }
            Act::Bookmark(paths, add) => {
                self.set_bookmarks_on(&paths, add);
                if self.persist {
                    self.save_state(tree);
                }
            }
            Act::ShowBookmarks => self.show_bookmarks(tree),
            Act::Format(paths, reformat) => self.format_paths(tree, paths, reformat),
            Act::Copyright(paths) => self.update_copyright_in(tree, paths),
            Act::CompareWith(p) => {
                self.pv.compare_pick = Some(p);
                self.pv.compare_asked = true;
            }
            Act::CompareFiles(a, b) => self.compare_files(tree, &a, &b),
            Act::CompareWithEditor(p) => {
                let Some(active) = self.editors.active().map(|d| d.path.clone()) else {
                    return;
                };
                let Ok((text, _)) = oxide_text::read_text(&p) else {
                    self.notice = Some(format!("Can't read {}", name(&p)));
                    return;
                };
                self.open_diff(tree, &active, text, &name(&p));
            }
            Act::LocalHistory(paths) => match paths.as_slice() {
                [p] if p.is_file() => {
                    if self.open(tree, p).is_ok() {
                        self.perform_action_without_cx(tree, &crate::LOCAL_HISTORY);
                    }
                }
                [] => {}
                _ => self.show_folder_history(tree, paths),
            },
            Act::PutLabel => self.ask_label(tree),
            Act::RunTool(action, path) => {
                if let Some(t) = self.external_tool(&action).cloned() {
                    self.start_external_tool(tree, t, Some(path));
                }
            }
            Act::Reload(paths) => self.reload_paths(tree, paths, false),
            Act::ChooseFileType(p) => self.show_file_types(tree, &p),
            Act::FileType(p, ext) => self.override_file_type(tree, &p, ext),
        }
    }

    // ── Find Usages of a file (D-733) ───────────────────────────────────

    /// Find Usages on a file or folder, as IntelliJ's: what refers to it.
    /// The language servers are asked what renaming it would change (a
    /// module's `mod` line and paths, an import), and the languages say
    /// which of their file references (`#[path]`, `include_str!`) name it;
    /// those places are its usages.
    fn find_file_usages(&mut self, tree: &mut WidgetTree, path: &Path) {
        let Some(parent) = path.parent() else { return };
        // A name nothing has, its kind kept.
        let probe = match path.extension().filter(|_| path.is_file()) {
            Some(e) => {
                let stem = path
                    .file_stem()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                parent.join(format!("{stem}_oxide_usages.{}", e.to_string_lossy()))
            }
            None => parent.join(format!("{}_oxide_usages", name(path))),
        };
        let moves = vec![(path.to_path_buf(), probe)];
        let edits = self.file_ref_edits(tree, &moves);
        let waiting = self.analysis.will_rename(&moves);
        let deadline = Instant::now() + USAGES_WAIT;
        tree.invalidate_at(oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0), deadline);
        self.pv.usages = Some(FileUsages {
            path: path.to_path_buf(),
            waiting,
            edits,
            deadline,
        });
        self.notice = Some(format!("Finding usages of {}…", name(path)));
    }

    fn poll_file_usages(&mut self, tree: &mut WidgetTree) {
        if !self.pv.usages_abandoned.is_empty() {
            let gone = &mut self.pv.usages_abandoned;
            self.analysis.will_rename_results.retain(|(s, id, _)| {
                let late = gone.iter().position(|w| *w == (*s, *id));
                if let Some(i) = late {
                    gone.swap_remove(i);
                }
                late.is_none()
            });
        }
        let Some(u) = &mut self.pv.usages else {
            return;
        };
        let results = std::mem::take(&mut self.analysis.will_rename_results);
        for (s, id, edit) in results {
            if let Some(i) = u.waiting.iter().position(|&w| w == (s, id)) {
                u.waiting.remove(i);
                u.edits.extend(edit);
            } else if self.file_move.is_some() {
                self.analysis.will_rename_results.push((s, id, edit));
            }
        }
        if !u.waiting.is_empty() && Instant::now() < u.deadline {
            return;
        }
        let u = self.pv.usages.take().expect("there");
        self.pv.usages_abandoned.extend(u.waiting.iter().copied());
        let mut found: Vec<usages::Usage> = Vec::new();
        for e in &u.edits {
            for c in &e.changes {
                let oxide_lsp::FileChange::Edit { uri, edits, .. } = c else {
                    continue;
                };
                let Some(p) = oxide_lsp::uri_to_path(uri) else {
                    continue;
                };
                for (r, _) in edits {
                    found.push(usages::Usage {
                        path: p.clone(),
                        line: r.start.line,
                        start: r.start.character,
                        end: if r.end.line == r.start.line {
                            r.end.character
                        } else {
                            u32::MAX
                        },
                    });
                }
            }
        }
        found.sort_by(|a, b| (&a.path, a.line, a.start).cmp(&(&b.path, b.line, b.start)));
        found.dedup();
        let title = name(&u.path);
        if found.is_empty() {
            self.notice = Some(format!("No usages of {title} found"));
            return;
        }
        self.notice = None;
        let open = self.open_texts(tree);
        let text_of = |p: &Path| {
            open.get(p)
                .cloned()
                .or_else(|| oxide_text::read_text(p).ok().map(|(t, _)| t))
        };
        let root = self.root_dir.clone();
        self.set_usage_looks(tree);
        self.usages.show(tree, &title, found, &root, &text_of);
        self.show_tool_window(tree, &usages::Usages::action(), true);
        if let Some(list) = self.usages.list() {
            tree.set_focus(Some(list));
        }
    }

    // ── Inspect Code (D-734) ────────────────────────────────────────────

    /// Inspect Code… on the tree's files or folders (D-737): IntelliJ's
    /// dialog, its scope set to them. Several are a selection whose
    /// folders the run walks, off the UI thread (D-739).
    fn inspect_paths(&mut self, tree: &mut WidgetTree, paths: &[PathBuf]) {
        use crate::inspect_code::InspectScope;
        let preset = match paths {
            [] => return,
            [p] if p.is_dir() => InspectScope::Directory(p.clone()),
            [p] => InspectScope::File(p.clone()),
            many => InspectScope::Selection(many.to_vec()),
        };
        self.show_inspect_dialog(tree, None, false, Some(preset));
    }

    // ── Reformat Code and Optimize Imports (D-734) ──────────────────────

    /// On one file: at once, as the editor's. On folders or several
    /// files: IntelliJ's dialog first (subfolders, a file mask).
    fn format_paths(&mut self, tree: &mut WidgetTree, paths: Vec<PathBuf>, reformat: bool) {
        if let [one] = paths.as_slice()
            && one.is_file()
        {
            if self.open(tree, one).is_err() {
                return;
            }
            let Some(editor) = self.editors.active().map(|d| d.editor) else {
                return;
            };
            self.start_format_run(
                tree,
                vec![editor],
                FormatRun::asked(reformat, !reformat, false),
            );
            return;
        }
        let what = match paths.as_slice() {
            [one] => format!("directory {}", name(one)),
            many => format!("{} items", many.len()),
        };
        let dirs = paths.iter().any(|p| p.is_dir());
        self.pv.format_dialog = Some(FormatDialog {
            dialog: crate::reformat_dialog::FilesDialog::show(tree, reformat, &what, dirs),
            paths,
        });
    }

    fn poll_format_dialog(&mut self, tree: &mut WidgetTree) {
        let Some(d) = &mut self.pv.format_dialog else {
            return;
        };
        let Some(answer) = d.dialog.sync(tree) else {
            return;
        };
        let d = self.pv.format_dialog.take().expect("there");
        let Some(c) = answer else { return };
        let mask = c.mask.filter(|m| !m.trim().is_empty());
        let mask = mask.as_deref().map(crate::find_in_files::Mask::new);
        let mut files: Vec<PathBuf> = Vec::new();
        for p in &d.paths {
            if p.is_file() {
                files.push(p.clone());
                continue;
            }
            let found = if c.subdirectories {
                oxide_index::walk_in(&self.root_dir, p, &self.excluded)
            } else {
                std::fs::read_dir(p)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| !oxide_index::is_ignored_name(n, &self.excluded))
                    .collect()
            };
            files.extend(found.into_iter().map(|r| p.join(r)));
        }
        files.retain(|f| {
            mask.as_ref().is_none_or(|m| m.matches(&name(f))) && self.analysis.serves(f)
        });
        files.sort();
        files.dedup();
        if files.is_empty() {
            self.notice = Some("No files to process".into());
            return;
        }
        let reformat = d.dialog.reformat;
        self.pv.format = Some(DirFormat {
            queue: files.into(),
            batch: Vec::new(),
            opened: Vec::new(),
            since: Instant::now(),
            formatting: false,
            reformat,
            imports: !reformat || c.optimize_imports,
            done: 0,
            failed: Vec::new(),
        });
    }

    /// Each frame: the next batch opened, waited for, formatted, saved
    /// and closed.
    fn poll_dir_format(&mut self, tree: &mut WidgetTree) {
        let Some(mut run) = self.pv.format.take() else {
            return;
        };
        let waker = self.waker.clone();
        if run.formatting {
            if self.format_run.is_some() {
                self.pv.format = Some(run);
                return;
            }
            // The batch is done: those saved counted, those that couldn't
            // be (still unsaved) named; its hidden editors closed.
            for e in &run.batch {
                let unsaved = tree
                    .get_mut_quiet::<EditorView>(*e)
                    .is_some_and(|v| v.is_dirty());
                match self.path_of(*e) {
                    Some(p) if unsaved => run.failed.push(p),
                    _ => run.done += 1,
                }
            }
            for e in run.opened.drain(..) {
                self.check_docs.retain(|(d, _)| *d != e);
                tree.remove(e);
            }
            run.batch.clear();
            run.formatting = false;
        }
        if run.batch.is_empty() {
            if run.queue.is_empty() {
                let what = if run.reformat {
                    "Reformatted"
                } else {
                    "Optimized imports in"
                };
                let n = run.done;
                let s = |n: usize| if n == 1 { "" } else { "s" };
                let mut note = format!("{what} {n} file{}", s(n));
                if let Some(first) = run.failed.first() {
                    let k = run.failed.len();
                    note.push_str(&format!(
                        "; {k} file{} couldn't be saved ({}{})",
                        s(k),
                        name(first),
                        if k > 1 { ", …" } else { "" }
                    ));
                }
                self.notice = Some(note);
                return;
            }
            let open = self.all_docs();
            for _ in 0..FORMAT_BATCH {
                let Some(p) = run.queue.pop_front() else {
                    break;
                };
                if let Some((e, _)) = open.iter().find(|(_, q)| *q == p) {
                    run.batch.push(*e);
                } else if let Some(e) = self.editor_for_check(tree, &p) {
                    run.batch.push(e);
                    run.opened.push(e);
                }
            }
            if let Some(w) = &waker {
                for e in &run.batch {
                    if let Some(p) = self.path_of(*e) {
                        self.analysis.ensure_server(&p, w);
                    }
                }
            }
            run.since = Instant::now();
            let what = if run.reformat {
                "Reformatting code"
            } else {
                "Optimizing imports"
            };
            self.notice = Some(format!(
                "{what}… {} left",
                run.queue.len() + run.batch.len()
            ));
        }
        // Each file's server up and idle, or not coming.
        let waited = run.since.elapsed();
        let ready = run
            .batch
            .iter()
            .all(|e| self.analysis.diagnostics_ready(*e).is_some() && self.analysis.settled(*e));
        if !ready && waited < FORMAT_OPEN_WAIT {
            tree.invalidate_at(
                oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                Instant::now() + Duration::from_millis(200),
            );
            self.pv.format = Some(run);
            return;
        }
        let editors = run.batch.clone();
        self.start_format_run(tree, editors, FormatRun::saving(run.reformat, run.imports));
        run.formatting = true;
        self.pv.format = Some(run);
    }

    // ── Compare (D-734) ─────────────────────────────────────────────────

    /// Compare With…'s chooser, which needs the window (D-734).
    pub(crate) fn project_view_cx(&mut self, cx: &oxide_ui::Cx) {
        if !std::mem::take(&mut self.pv.compare_asked) {
            return;
        }
        let Some(p) = self.pv.compare_pick.take() else {
            return;
        };
        let (chosen, waker) = (self.pv.compare_chosen.clone(), cx.waker());
        oxide_ui::choose_files(&cx.window, "Compare", &[], move |paths| {
            if let Some(other) = paths.into_iter().next() {
                chosen.borrow_mut().push((p, other));
                waker.wake();
            }
        });
    }

    /// A diff of two files: `a` (as the document, editable) on the
    /// right, `b` on the left.
    pub(crate) fn compare_files(&mut self, tree: &mut WidgetTree, a: &Path, b: &Path) {
        let Ok((text, _)) = oxide_text::read_text(b) else {
            self.notice = Some(format!("Can't read {}", name(b)));
            return;
        };
        let title = rel(&self.root_dir, b).unwrap_or_else(|| b.display().to_string());
        self.open_diff(tree, a, text, &title);
    }

    // ── Reload from Disk (D-734) ────────────────────────────────────────

    /// The open files under `paths` read again from the disk; unsaved
    /// edits are lost, so that's asked first. A folder's tree is read
    /// again too.
    fn reload_paths(&mut self, tree: &mut WidgetTree, paths: Vec<PathBuf>, confirmed: bool) {
        let docs: Vec<(WidgetId, PathBuf)> = self
            .all_docs()
            .into_iter()
            .filter(|(_, p)| paths.iter().any(|q| p.starts_with(q)))
            .collect();
        let dirty = docs.iter().any(|(e, _)| {
            tree.get_mut_quiet::<EditorView>(*e)
                .is_some_and(|v| v.is_dirty())
        });
        if dirty && !confirmed {
            let (dialog, choice) = oxide_ui::kit::widgets::Dialog::show(
                tree,
                "Reload from Disk",
                &["Unsaved changes will be lost. Reload from disk?"],
                &["Reload", "Cancel"],
                0,
                1,
            );
            self.pv.reload_ask = Some((dialog, choice, paths));
            return;
        }
        let mut seen = HashSet::new();
        for (e, p) in docs {
            if !seen.insert(p.clone()) {
                continue;
            }
            if let Ok((disk, format)) = oxide_text::read_text(&p) {
                Self::load_from_disk(tree, e, &disk, format);
            }
        }
        if paths.iter().any(|p| p.is_dir()) {
            self.rescan_project(tree);
        }
    }

    fn poll_reload_ask(&mut self, tree: &mut WidgetTree) {
        let Some((dialog, choice, _)) = &self.pv.reload_ask else {
            return;
        };
        let Some(c) = choice.get() else { return };
        let dialog = *dialog;
        tree.close_overlay(dialog);
        let (_, _, paths) = self.pv.reload_ask.take().expect("there");
        if c == 0 {
            self.reload_paths(tree, paths, true);
        }
    }

    // ── Override File Type (D-734) ──────────────────────────────────────

    /// The file types to choose from, searchable, as IntelliJ's list.
    fn show_file_types(&mut self, tree: &mut WidgetTree, path: &Path) {
        let mut acts: Vec<CtxAct> = Vec::new();
        let mut entries: Vec<MenuEntry> = Vec::new();
        let icons = self.file_icons.borrow().clone();
        let mut choices = vec![("Plain text".to_string(), "txt")];
        choices.extend(crate::language::file_type_choices());
        for (title, ext) in choices {
            acts.push(CtxAct::Project(Act::FileType(
                path.to_path_buf(),
                Some(ext),
            )));
            let icon = crate::language::icon_for_name(&icons, &format!("x.{ext}"));
            entries.push(MenuRow::new(title, acts.len() - 1).icon(&icon).into());
        }
        if let Some((m, ..)) = self.ctx_menu.take() {
            tree.close_overlay(m);
        }
        let at = {
            let f = tree.frame(self.editors.container);
            (f.x + f.w / 2.0 - 130.0, f.y + 8.0)
        };
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = oxide_ui::kit::widgets::ContextMenu::new(entries, chosen.clone())
            .searchable("Search file type");
        let menu = oxide_ui::kit::widgets::ContextMenu::show_menu(tree, menu, at);
        self.ctx_menu = Some((menu, chosen, acts));
    }

    /// `path` treated as a file with `ext` (`None`: as its name says),
    /// remembered with the project; open, it's opened again as that.
    fn override_file_type(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        ext: Option<&'static str>,
    ) {
        crate::language::set_file_type_override(path, ext.map(str::to_string));
        let was_open = self.all_docs().iter().any(|(_, p)| p == path);
        if was_open {
            self.reopen_as_type(tree, path);
        }
        if self.persist {
            self.save_state(tree);
        }
    }

    /// An open file's tabs closed and it opened again (its highlighting,
    /// language server and the rest follow its new type), saved first.
    fn reopen_as_type(&mut self, tree: &mut WidgetTree, path: &Path) {
        self.editors.save_under(tree, path);
        for g in &mut self.other_groups {
            g.save_under(tree, path);
        }
        let views: Vec<WidgetId> = self
            .all_docs()
            .into_iter()
            .filter(|(_, p)| p == path)
            .map(|(e, _)| e)
            .collect();
        for v in views {
            self.close_tab(tree, v);
        }
        if let Err(e) = self.open(tree, path) {
            self.notice = Some(format!("Can't open {}: {e}", path.display()));
        }
    }

    // ── The Scopes and File Colors pages (D-735, D-736) ─────────────────

    pub(crate) fn show_custom_page(&mut self, tree: &mut WidgetTree, path: &str, parent: WidgetId) {
        let facts = self.scope_facts(tree);
        let files: Vec<String> = self
            .search
            .files()
            .unwrap_or_default()
            .iter()
            .filter_map(|p| rel(&self.root_dir, p))
            .collect();
        let draft = self.settings_dialog.draft();
        let working = self
            .pv
            .working
            .get_or_insert_with(|| Rc::new(RefCell::new(self.pv.scopes.clone())))
            .clone();
        let root = self.root_dir.clone();
        if let Some(t) = self.settings_dialog.tree(tree) {
            self.pv.page = Some(crate::scopes_page::Page::build(
                t, parent, path, working, facts, files, root, draft,
            ));
        }
    }

    pub(crate) fn sync_scopes_page(&mut self, tree: &mut WidgetTree) {
        if let (Some(p), Some(t)) = (&mut self.pv.page, self.settings_dialog.tree(tree)) {
            p.sync(t);
        }
    }

    /// The Settings window applied (`keep`) or cancelled: the pages'
    /// working copy kept (saved, shared ones to `.oxide/scopes.toml`) or
    /// dropped; it stays open after Apply.
    pub(crate) fn custom_pages_closed(
        &mut self,
        tree: &mut WidgetTree,
        keep: bool,
        still_open: bool,
    ) {
        let working = self.pv.working.as_ref().map(|w| w.borrow().clone());
        if keep && let Some(w) = working.filter(|w| *w != self.pv.scopes) {
            let before = std::mem::replace(&mut self.pv.scopes, w);
            self.pv.generation += 1;
            if let Err(e) = self.pv.scopes.save_shared(&self.root_dir, &before) {
                self.notice = Some(format!("Can't save the shared scopes: {e}"));
            }
            if self.persist {
                self.save_state(tree);
            }
        }
        if !still_open {
            self.pv.page = None;
            self.pv.working = None;
        }
    }

    /// The scopes Find in Files and the Project view offer (D-735): the
    /// predefined ones and the user's, ready to match.
    pub(crate) fn scope_choices(&self, tree: &mut WidgetTree) -> Vec<Matcher> {
        let facts = self.scope_facts(tree);
        self.pv
            .scopes
            .names()
            .iter()
            .filter_map(|n| Matcher::named(n, facts.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anchor, Controls, ToolWindow};
    use oxide_ui::kit::widgets::PopUpButton;
    use oxide_ui::tree::FileTree;

    /// A project with sources, tests, a README and files the default
    /// ignored names leave out, its Project window open (a tree, and its
    /// title a switch of views).
    fn bench(name: &str) -> (WidgetTree, Workbench, PathBuf) {
        let dir = std::env::temp_dir().join(format!("oxide-pv-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (p, t) in [
            ("src/main.rs", "fn main() {}\n"),
            ("src/handlers/a.rs", "// a\n"),
            ("tests/t.rs", "// t\n"),
            ("README.md", "# Hi\n"),
            (".DS_Store", "x"),
            ("cache/x.pyc", "x"),
        ] {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        let root = dir.clone();
        let project = ToolWindow {
            controls: Controls::default(),
            id: "project".into(),
            title: "Project".into(),
            anchor: Anchor::Left,
            icon: None,
            stripe_label: "P".into(),
            keys: None,
            open: true,
            title_widget: Some(Box::new(|tree: &mut WidgetTree, _| {
                tree.add(PopUpButton::new(vec!["Project".into()], 0))
            })),
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                let t = FileTree::scan(&root).unwrap();
                // A click previews or opens, as the app's (D-587, D-730).
                let previews = wb.clone();
                tree.add(
                    TreeView::new(t)
                        .multi_select()
                        .on_preview(move |_, path, space| previews.preview(path, space)),
                )
            }),
        };
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            vec![project],
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        wb.apply_settings(&mut tree);
        (tree, wb, dir)
    }

    fn view(wb: &Workbench, tree: &mut WidgetTree) -> WidgetId {
        wb.project_tree_view(tree).expect("the project's tree")
    }

    fn paths(wb: &Workbench, tree: &mut WidgetTree) -> Vec<String> {
        let v = view(wb, tree);
        let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
        (1..t.tree.nodes.len() as u32)
            .map(|n| t.tree.path(n))
            .collect()
    }

    fn error_at(line: u32) -> oxide_lsp::Diagnostic {
        let at = oxide_lsp::Position { line, character: 0 };
        oxide_lsp::Diagnostic {
            range: oxide_lsp::Range { start: at, end: at },
            severity: Severity::Error,
            message: "bad".into(),
            code: None,
            source: None,
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related: Vec::new(),
        }
    }

    /// Options ▸ Appearance and Sort By (S22): nesting by default,
    /// excluded folders hidden, folders among files, by type, and file
    /// details, each applied to the tree.
    #[test]
    fn appearance_options_rearrange_the_tree() {
        let (mut tree, mut wb, dir) = bench("appearance");
        std::fs::write(dir.join("pkg.lock"), "# lock\n").unwrap();
        std::fs::write(dir.join("pkg.json"), "{}\n").unwrap();
        // A profile's rule (a manifest's lock file under it).
        wb.profile_nesting = vec!["pkg.json: pkg.lock".into()];
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        wb.folders
            .marks
            .insert("target".into(), Some(oxide_ui::tree::FolderKind::Excluded));
        wb.sync_project_view(&mut tree);
        wb.rescan_project(&mut tree);
        wb.apply_project_view_appearance(&mut tree);
        let top = |wb: &Workbench, tree: &mut WidgetTree| -> Vec<String> {
            let v = view(wb, tree);
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            t.tree.nodes[0]
                .children
                .iter()
                .map(|&c| t.tree.nodes[c as usize].name.to_string())
                .collect()
        };
        let names = top(&wb, &mut tree);
        assert!(names.contains(&"target".to_string()), "{names:?}");
        assert!(
            !names.contains(&"pkg.lock".to_string()),
            "nested: {names:?}"
        );
        {
            let v = view(&wb, &mut tree);
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            let lock = t.tree.find(&dir.join("pkg.lock")).unwrap();
            let holder = t.tree.nodes[lock as usize].parent;
            assert_eq!(&*t.tree.nodes[holder as usize].name, "pkg.json");
            assert_eq!(t.tree.path(lock), "pkg.lock");
        }
        wb.toggle_view_option(&mut tree, SHOW_EXCLUDED);
        wb.toggle_view_option(&mut tree, FILE_NESTING);
        let names = top(&wb, &mut tree);
        assert!(!names.contains(&"target".to_string()), "{names:?}");
        assert!(names.contains(&"pkg.lock".to_string()), "{names:?}");
        wb.toggle_view_option(&mut tree, FOLDERS_ON_TOP);
        wb.set_view_sort(&mut tree, "type");
        let names = top(&wb, &mut tree);
        let at = |n: &str| names.iter().position(|x| x == n).unwrap();
        // Folders among the files, by extension: "src" (none) first,
        // then .json, .lock, .md.
        assert!(at("src") < at("pkg.json") && at("pkg.json") < at("pkg.lock"));
        assert!(at("pkg.lock") < at("README.md"), "{names:?}");
        // File Details: sizes after the files' names.
        wb.toggle_view_option(&mut tree, FILE_DETAILS);
        wb.sync_project_view(&mut tree);
        let v = view(&wb, &mut tree);
        let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
        let lock = t.tree.find(&dir.join("pkg.lock")).unwrap();
        let d = t.node_details()[lock as usize].clone().unwrap();
        assert_eq!(d[0], "7 B");
        let src = t.tree.find(&dir.join("src")).unwrap();
        assert!(t.node_details()[src as usize].is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nesting_rules_read_from_their_rows() {
        let r = nesting_rules(&json!([
            ".ts: .js; .js.map",
            "bad",
            "x:",
            "pkg.json:pkg.lock"
        ]));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].children, [".js", ".js.map"]);
        assert_eq!(r[1].parent, "pkg.json");
        assert_eq!(nesting_rules(&nesting_default()).len(), 6);
    }

    /// Options ▸ Behavior (D-730): the toggles, checked as their settings
    /// are; a single click on a folder opens it when that's on; Always
    /// Select Opened File selects the editor's file in the tree.
    #[test]
    fn behavior_options_follow_their_settings() {
        let (mut tree, mut wb, dir) = bench("options");
        let mut acts = Vec::new();
        let rows = wb.project_view_options(&mut acts);
        assert_eq!(
            rows.len(),
            4,
            "Appearance ▸, Sort By ▸, Behavior ▸ and a separator"
        );
        assert_eq!(acts.len(), 5 + 3 + 4);
        assert!(!wb.settings.bool("project_view.single_click_dirs"));
        wb.toggle_view_option(&mut tree, "project_view.single_click_dirs");
        assert!(wb.settings.bool("project_view.single_click_dirs"));
        // Always Select Opened File.
        wb.toggle_view_option(&mut tree, "project_view.autoscroll_from_source");
        let main = dir.join("src/main.rs");
        wb.open(&mut tree, &main).unwrap();
        wb.sync_project_view(&mut tree);
        let v = view(&wb, &mut tree);
        let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
        assert_eq!(t.tree.path(t.selected_node()), "src/main.rs");
        // Open Files with Single Click goes by its setting: off, a click
        // only selects; on, it opens the file, the focus staying in the
        // tree.
        assert!(!wb.single_click_opens());
        let readme = dir.join("README.md");
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        let mut click = |wb: &mut Workbench, tree: &mut WidgetTree| {
            let v = view(wb, tree);
            // The Project window open, not sliding; laid out and drawn,
            // as on screen: the rows where they are.
            oxide_ui::kit::widgets::set_pane_visible(tree, wb.areas[0].split, true, false);
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            tree.paint(&mut scene, &mut text);
            let at = {
                let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
                let n = t.tree.find(&readme).unwrap();
                let r = t.node_rect(n).expect("README's row shown");
                (r.x + 60.0, r.y + r.h / 2.0)
            };
            tree.set_focus(Some(v));
            tree.mouse_down(at, winit::event::MouseButton::Left, 1);
            tree.mouse_up(at, winit::event::MouseButton::Left);
            wb.run_open_queues(tree);
            v
        };
        click(&mut wb, &mut tree);
        assert!(!wb.all_docs().iter().any(|(_, p)| *p == readme), "off");
        wb.toggle_view_option(&mut tree, "project_view.single_click_open");
        assert!(wb.single_click_opens());
        let v = click(&mut wb, &mut tree);
        assert_eq!(
            wb.editors.active().map(|d| d.path.clone()),
            Some(readme.clone())
        );
        assert_eq!(tree.focused(), Some(v), "the focus stays in the tree");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Problem files (D-731): a file with an error and its folders are
    /// marked; warnings aren't; fixed, the marks go.
    #[test]
    fn files_with_errors_and_their_folders_are_marked() {
        let (mut tree, mut wb, dir) = bench("problems");
        let a = dir.join("src/handlers/a.rs");
        wb.analysis.checked.insert(a.clone(), vec![error_at(0)]);
        let mut warning = error_at(0);
        warning.severity = Severity::Warning;
        wb.analysis
            .checked
            .insert(dir.join("README.md"), vec![warning]);
        wb.analysis.diagnostics_generation += 1;
        wb.sync_project_view(&mut tree);
        let v = view(&wb, &mut tree);
        let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
        for p in ["src/handlers/a.rs", "src/handlers", "src"] {
            assert!(t.has_problem(p), "{p}");
        }
        assert!(!t.has_problem("README.md") && !t.has_problem("src/main.rs"));
        wb.analysis.checked.insert(a, Vec::new());
        wb.analysis.diagnostics_generation += 1;
        wb.sync_project_view(&mut tree);
        let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
        assert!(!t.has_problem("src"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ignored names (D-732): IntelliJ's defaults leave `.DS_Store` and
    /// `*.pyc` out of the tree and the excluded list search uses; a
    /// changed setting reads the tree again.
    #[test]
    fn ignored_names_are_left_out() {
        let (mut tree, mut wb, dir) = bench("ignored");
        let shown = paths(&wb, &mut tree);
        assert!(shown.contains(&"README.md".to_string()));
        assert!(
            !shown
                .iter()
                .any(|p| p.ends_with(".DS_Store") || p.ends_with(".pyc"))
        );
        assert!(wb.excluded.contains(&"=*.pyc".to_string()));
        let files = oxide_index::walk(&dir, &wb.excluded);
        assert!(
            !files
                .iter()
                .any(|f| f.ends_with(".pyc") || f.ends_with(".DS_Store"))
        );
        // Ignore Markdown too.
        wb.settings.set(
            "files.ignored",
            Some(Value::from("*.md;.DS_Store")),
            settings::Scope::Global,
        );
        wb.apply_settings(&mut tree);
        let shown = paths(&wb, &mut tree);
        assert!(!shown.contains(&"README.md".to_string()));
        assert!(
            shown.contains(&"cache/x.pyc".to_string()),
            "no longer ignored"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn menu_acts(wb: &Workbench) -> Vec<CtxAct> {
        wb.ctx_menu
            .as_ref()
            .map(|m| m.2.clone())
            .unwrap_or_default()
    }

    /// A profile's rows (S22): in their submenu, on files by their ending
    /// and on folders, each run its way.
    #[test]
    fn profile_rows_go_in_their_submenu() {
        use crate::profile::{FileAction, FileRun};
        use oxide_ui::kit::Action;
        let (mut tree, mut wb, dir) = bench("profile-rows");
        let src = dir.join("src");
        let main = src.join("main.rs");
        let row = |names, title, run| FileAction {
            names,
            title,
            prefix: "",
            submenu: Some("Tool"),
            run: Some(run),
        };
        let cmd = Action::new("tool.share");
        wb.file_actions = vec![
            row(vec!["*.rs"], "Format It", FileRun::Reformat),
            row(
                vec!["*.rs", "/"],
                "Whole Project",
                FileRun::Action(Action::new("tool.all")),
            ),
            row(vec!["*.rs"], "Share", FileRun::Command(cmd.clone())),
        ];
        assert!(wb.file_actions[1].applies("x", true) && !wb.file_actions[0].applies("x", true));
        assert!(!wb.file_actions[0].applies("main.rsx", false));
        wb.show_project_menu(&mut tree, &main, (10.0, 10.0));
        let acts = menu_acts(&wb);
        assert!(acts.contains(&CtxAct::Project(Act::Format(vec![main.clone()], true))));
        assert!(acts.contains(&CtxAct::Action(Action::new("tool.all"))));
        assert!(acts.contains(&CtxAct::FileCommand(main.clone(), cmd)));
        wb.show_project_menu(&mut tree, &src, (10.0, 10.0));
        let acts = menu_acts(&wb);
        assert!(acts.contains(&CtxAct::Action(Action::new("tool.all"))));
        assert!(!acts.iter().any(|a| matches!(a, CtxAct::FileCommand(..))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The context menu's rows (D-733, D-734) for a folder and a file,
    /// and what they do: bookmarks on files (a badge in the tree), Copy…
    /// asks a name, Override File Type changes what the file is, Reload
    /// from Disk reads it again, Find in Files opens on the folder,
    /// Compare Files opens a diff, Inspect Code lists the problems.
    #[test]
    fn the_menu_rows_do_their_work() {
        let (mut tree, mut wb, dir) = bench("menu");
        let src = dir.join("src");
        let main = src.join("main.rs");
        wb.show_project_menu(&mut tree, &src, (10.0, 10.0));
        let acts = menu_acts(&wb);
        for want in [
            CtxAct::Project(Act::FindInDir(src.clone(), false)),
            CtxAct::Project(Act::FindInDir(src.clone(), true)),
            CtxAct::Project(Act::FindUsages(src.clone())),
            CtxAct::Project(Act::InspectCode(vec![src.clone()])),
            CtxAct::Project(Act::Format(vec![src.clone()], true)),
            CtxAct::Project(Act::Format(vec![src.clone()], false)),
            CtxAct::Project(Act::Reload(vec![src.clone()])),
            CtxAct::Project(Act::Bookmark(vec![src.clone()], true)),
        ] {
            assert!(acts.contains(&want), "{want:?}");
        }
        assert!(
            !acts
                .iter()
                .any(|a| matches!(a, CtxAct::Project(Act::ChooseFileType(_))))
        );
        wb.show_project_menu(&mut tree, &main, (10.0, 10.0));
        let acts = menu_acts(&wb);
        assert!(acts.contains(&CtxAct::Project(Act::ChooseFileType(main.clone()))));
        assert!(acts.contains(&CtxAct::Project(Act::CompareWith(main.clone()))));
        assert!(acts.contains(&CtxAct::Project(Act::Copy(main.clone()))));
        // Bookmarks on a folder: a badge.
        wb.run_project_act(&mut tree, Act::Bookmark(vec![src.clone()], true));
        assert!(wb.bookmarks.contains(&(src.clone(), WHOLE)));
        wb.sync_project_view(&mut tree);
        wb.show_project_menu(&mut tree, &src, (10.0, 10.0));
        assert!(menu_acts(&wb).contains(&CtxAct::Project(Act::Bookmark(vec![src.clone()], false))));
        wb.run_project_act(&mut tree, Act::Bookmark(vec![src.clone()], false));
        assert!(wb.bookmarks.is_empty());
        // Copy…: a name asked, a free one offered.
        wb.run_project_act(&mut tree, Act::Copy(main.clone()));
        assert_eq!(
            wb.file_prompt_for,
            Some(FilePrompt::CopyAs(main.clone(), src.clone()))
        );
        // Override File Type, and back.
        wb.open(&mut tree, &main).unwrap();
        wb.run_project_act(&mut tree, Act::FileType(main.clone(), Some("txt")));
        assert_eq!(crate::language::file_ext(&main).as_deref(), Some("txt"));
        assert!(wb.all_docs().iter().any(|(_, p)| *p == main), "open again");
        assert_eq!(wb.pv.to_json(&dir)["file_types"]["src/main.rs"], "txt");
        wb.run_project_act(&mut tree, Act::FileType(main.clone(), None));
        assert_eq!(crate::language::file_ext(&main).as_deref(), Some("rs"));
        // Reload from Disk: the open file reads the disk again.
        std::fs::write(&main, "fn main() { changed() }\n").unwrap();
        wb.run_project_act(&mut tree, Act::Reload(vec![src.clone()]));
        let e = wb.editors.active().unwrap().editor;
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(e).unwrap().buffer.text(),
            "fn main() { changed() }\n"
        );
        // Unsaved edits: asked first.
        tree.get_mut::<EditorView>(e)
            .unwrap()
            .buffer
            .insert("// mine\n");
        wb.run_project_act(&mut tree, Act::Reload(vec![main.clone()]));
        assert!(wb.pv.reload_ask.is_some());
        wb.pv.reload_ask.as_ref().unwrap().1.set(Some(0));
        wb.sync_project_view(&mut tree);
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(e).unwrap().buffer.text(),
            "fn main() { changed() }\n"
        );
        // Compare Files: a diff tab.
        let before = wb.diffs.len();
        wb.run_project_act(
            &mut tree,
            Act::CompareFiles(main.clone(), dir.join("README.md")),
        );
        assert_eq!(wb.diffs.len(), before + 1);
        // Inspect Code (D-737): IntelliJ's dialog, the folder its scope,
        // first; the named scopes offered after the others.
        wb.run_project_act(&mut tree, Act::InspectCode(vec![src.clone()]));
        let offered = wb.inspect_dialog.as_ref().unwrap().scopes_for_tests();
        assert_eq!(
            offered[0],
            crate::inspect_code::InspectScope::Directory(src.clone())
        );
        assert!(offered.iter().any(|s| matches!(
            s,
            crate::inspect_code::InspectScope::Named(m) if m.name == "Project Files"
        )));
        // Several: the selection, walked when the run starts (D-739).
        let tests = dir.join("tests");
        wb.run_project_act(
            &mut tree,
            Act::InspectCode(vec![src.clone(), tests.clone()]),
        );
        let offered = wb.inspect_dialog.as_ref().unwrap().scopes_for_tests();
        assert_eq!(
            offered[0],
            crate::inspect_code::InspectScope::Selection(vec![src.clone(), tests])
        );
        // A pattern scope's files: only those it matches.
        let facts = wb.scope_facts(&mut tree);
        let m = crate::scopes::Matcher::pattern("file:src/handlers//*", facts).unwrap();
        let files = crate::inspect_code::scope_files(
            &dir,
            &[],
            &crate::inspect_code::InspectScope::Named(m),
            true,
            &[],
            &|_| true,
        );
        assert!(!files.is_empty());
        assert!(files.iter().all(|f| f.starts_with(src.join("handlers"))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Scopes (D-735): a project's scope is offered by Find in Files and
    /// narrows its files; the Project window's title offers the scopes,
    /// and one chosen shows only its files; File Colors tint the tabs of
    /// files in a scope.
    #[test]
    fn scopes_reach_find_in_files_the_tree_and_tabs() {
        let (mut tree, mut wb, dir) = bench("scopes");
        // The shared scopes read first (none here).
        wb.sync_project_view(&mut tree);
        wb.pv.scopes.scopes.push(scopes::ScopeDef {
            name: "Handlers".into(),
            pattern: "file:src/handlers//*".into(),
            shared: false,
        });
        wb.pv.generation += 1;
        let names: Vec<String> = wb
            .scope_choices(&mut tree)
            .iter()
            .map(|m| m.name.clone())
            .collect();
        assert!(
            names.contains(&"Handlers".to_string())
                && names.contains(&"Project Test Files".to_string())
        );
        // Find in Files: the scope chosen narrows the files.
        let choices = wb.scope_choices(&mut tree);
        wb.find_in_files.set_scopes(choices);
        wb.find_in_files.choose_scope("Handlers");
        let search = wb.find_in_files.current_for_tests();
        assert!(
            matches!(&search.scope, crate::find_in_files::Scope::Named(m) if m.name == "Handlers")
        );
        let all = vec![dir.join("src/main.rs"), dir.join("src/handlers/a.rs")];
        let files =
            crate::find_in_files::files_for(&search, &dir, &|| Some(all.clone()), &[], None)
                .unwrap();
        assert_eq!(files, [dir.join("src/handlers/a.rs")]);
        // The Project window's switch: the scopes after Project.
        wb.sync_project_view(&mut tree);
        let title = wb.pv.title.unwrap();
        let options = tree
            .get_mut_quiet::<PopUpButton>(title)
            .unwrap()
            .options()
            .to_vec();
        assert_eq!(options[0], "Project");
        let at = options.iter().position(|o| o == "Handlers").unwrap();
        tree.get_mut::<PopUpButton>(title).unwrap().set_selected(at);
        wb.sync_project_view(&mut tree);
        assert_eq!(
            paths(&wb, &mut tree),
            ["src", "src/handlers", "src/handlers/a.rs"]
        );
        // Back to Project: everything.
        tree.get_mut::<PopUpButton>(title).unwrap().set_selected(0);
        wb.sync_project_view(&mut tree);
        assert!(paths(&wb, &mut tree).contains(&"README.md".to_string()));
        // File Colors: the tab of a file in the scope.
        wb.pv.scopes.colors.push(scopes::FileColor {
            scope: "Handlers".into(),
            color: "Blue".into(),
            shared: false,
        });
        wb.pv.generation += 1;
        let a = dir.join("src/handlers/a.rs");
        wb.open(&mut tree, &a).unwrap();
        wb.open(&mut tree, &dir.join("README.md")).unwrap();
        wb.sync_project_view(&mut tree);
        let tints = wb.editors.tints.borrow().clone();
        assert!(tints.contains_key(&a) && tints.len() == 1, "{tints:?}");
        // Kept with the project: local in its state.
        let saved = wb.pv.to_json(&dir);
        let mut back = State::default();
        back.load_json(&saved, &dir);
        assert_eq!(back.scopes, wb.pv.scopes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn perform(wb: &mut Workbench, tree: &mut WidgetTree, a: &oxide_ui::kit::Action) {
        if tree.perform_action(a).is_none() {
            assert!(wb.perform_action_without_cx(tree, a), "{a} handled");
        }
    }

    /// A bookmark on a file stays when an edit moves the file's line
    /// bookmarks (D-739).
    #[test]
    fn a_whole_file_bookmark_survives_an_edit() {
        let (mut tree, mut wb, dir) = bench("bookmark");
        let main = dir.join("src/main.rs");
        std::fs::write(&main, "a\nb\nc\n").unwrap();
        wb.run_project_act(&mut tree, Act::Bookmark(vec![main.clone()], true));
        wb.open(&mut tree, &main).unwrap();
        let e = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(e));
        let caret = |tree: &mut WidgetTree, at: usize| {
            tree.get_mut_quiet::<EditorView>(e)
                .unwrap()
                .buffer
                .set_caret(at, false);
        };
        caret(&mut tree, 2);
        perform(&mut wb, &mut tree, &oxide_ui::kit::actions::TOGGLE_BOOKMARK);
        assert!(wb.bookmarks.contains(&(main.clone(), 1)));
        caret(&mut tree, 0);
        perform(&mut wb, &mut tree, &oxide_ui::kit::actions::INSERT_NEWLINE);
        wb.sync_bookmarks(&mut tree);
        assert!(
            wb.bookmarks.contains(&(main.clone(), 2)),
            "the line's moved"
        );
        assert!(
            wb.bookmarks.contains(&(main.clone(), WHOLE)),
            "the file's kept"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A scope's view worked out again (its scopes changed, a file
    /// opened for Open Files) reads the folders' kinds from the whole
    /// tree, not the part on screen (D-739); file colours too.
    #[test]
    fn a_scope_view_stays_right_when_worked_out_again() {
        let (mut tree, mut wb, dir) = bench("scope-view");
        wb.sync_project_view(&mut tree);
        let v = view(&wb, &mut tree);
        {
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            for i in 1..t.tree.nodes.len() {
                match t.tree.path(i as u32).as_str() {
                    "src" => t.tree.nodes[i].kind = Some(oxide_ui::tree::FolderKind::Sources),
                    "tests" => t.tree.nodes[i].kind = Some(oxide_ui::tree::FolderKind::TestSources),
                    _ => {}
                }
            }
        }
        wb.pv.generation += 1;
        wb.pv.scopes.scopes.push(scopes::ScopeDef {
            name: "OpenProduction".into(),
            pattern: "$Production||file:*.md".into(),
            shared: false,
        });
        let title = wb.pv.title.unwrap();
        wb.sync_project_view(&mut tree);
        let choose = |tree: &mut WidgetTree, name: &str| {
            let b = tree.get_mut::<PopUpButton>(title).unwrap();
            let at = b.options().iter().position(|o| o == name).unwrap();
            b.set_selected(at);
        };
        choose(&mut tree, scopes::PRODUCTION);
        wb.sync_project_view(&mut tree);
        let tests_shown = |wb: &Workbench, tree: &mut WidgetTree| {
            paths(wb, tree).iter().any(|p| p.starts_with("tests"))
        };
        assert!(!tests_shown(&wb, &mut tree));
        assert!(paths(&wb, &mut tree).contains(&"src/main.rs".to_string()));
        // Worked out again: the scopes changed.
        wb.pv.generation += 1;
        wb.sync_project_view(&mut tree);
        assert!(!tests_shown(&wb, &mut tree), "tests shown after a refresh");
        // A file colour on tests: the kinds from the whole tree too.
        wb.pv.scopes.colors.push(scopes::FileColor {
            scope: scopes::TESTS.into(),
            color: "Green".into(),
            shared: false,
        });
        wb.pv.generation += 1;
        let t_rs = dir.join("tests/t.rs");
        wb.open(&mut tree, &t_rs).unwrap();
        wb.sync_project_view(&mut tree);
        assert!(wb.editors.tints.borrow().contains_key(&t_rs), "a test file");
        // Back to Project: everything, kinds intact.
        tree.get_mut::<PopUpButton>(title).unwrap().set_selected(0);
        wb.sync_project_view(&mut tree);
        assert!(tests_shown(&wb, &mut tree));
        let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
        let n = t.tree.find(&dir.join("tests")).unwrap();
        assert_eq!(
            t.tree.nodes[n as usize].kind,
            Some(oxide_ui::tree::FolderKind::TestSources)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// File colours repaint the tree only when they're there or were,
    /// and when what they read changes (D-739): not on every tab opened.
    #[test]
    fn file_colours_repaint_only_when_they_change() {
        let (mut tree, mut wb, dir) = bench("tint-damage");
        wb.sync_project_view(&mut tree);
        let v = view(&wb, &mut tree);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        let mut tree_damaged = |tree: &mut WidgetTree| {
            let f = tree.frame(v);
            let covers = |d: &oxide_render::Rect| {
                d.x <= f.x && d.y <= f.y && d.x + d.w >= f.x + f.w && d.y + d.h >= f.y + f.h
            };
            match tree.paint(&mut scene, &mut text) {
                Some(rects) => rects.iter().any(covers),
                None => true,
            }
        };
        tree_damaged(&mut tree);
        wb.open(&mut tree, &dir.join("README.md")).unwrap();
        tree_damaged(&mut tree);
        wb.sync_project_view(&mut tree);
        assert!(!tree_damaged(&mut tree), "no colours: no repaint");
        wb.pv.scopes.colors.push(scopes::FileColor {
            scope: scopes::TESTS.into(),
            color: "Green".into(),
            shared: false,
        });
        wb.pv.generation += 1;
        wb.sync_project_view(&mut tree);
        assert!(tree_damaged(&mut tree), "colours: painted");
        wb.open(&mut tree, &dir.join("src/main.rs")).unwrap();
        tree_damaged(&mut tree);
        wb.sync_project_view(&mut tree);
        assert!(
            !tree_damaged(&mut tree),
            "a tab opened: Tests reads no tabs"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Find Usages of a file, end to end (D-733): the languages' file
    /// references to it found and shown in the Find window; a server's
    /// answer that comes after the wait is dropped, not kept (D-739).
    #[test]
    fn find_usages_of_a_file_shows_what_names_it() {
        let (mut tree, mut wb, dir) = bench("usages");
        std::fs::write(
            dir.join("src/main.rs"),
            "fn main() {}\nconst R: &str = include(\"../README.md\");\n",
        )
        .unwrap();
        // A language whose files name others with `include("…")`.
        fn refs(
            moves: &[(PathBuf, PathBuf)],
            read: &dyn Fn(&Path) -> Option<String>,
        ) -> Vec<(PathBuf, String)> {
            let (from, to) = &moves[0];
            let main = from.parent().unwrap().join("src/main.rs");
            let text = read(&main).unwrap_or_default();
            let old = format!("../{}", from.file_name().unwrap().to_string_lossy());
            let new = format!("../{}", to.file_name().unwrap().to_string_lossy());
            if text.contains(&old) {
                vec![(main, text.replace(&old, &new))]
            } else {
                Vec::new()
            }
        }
        wb.set_moves(vec![crate::language::MoveContribution {
            extensions: vec!["rs"],
            items_at: |_, _| Vec::new(),
            items_in: |_, _| Vec::new(),
            name_at: |_, _| None,
            new_target: |_, _| Err("no".into()),
            plan: |_| Err("no".into()),
            files_title: "Move",
            files_start: |_, _| None,
            file_refs: Some(refs),
            plan_files: |_| Err("no".into()),
        }]);
        let readme = dir.join("README.md");
        wb.run_project_act(&mut tree, Act::FindUsages(readme.clone()));
        wb.sync_project_view(&mut tree);
        let (title, found) = wb.usages.current_for_tests().expect("results shown");
        assert_eq!(title, "Usages of 'README.md'");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].path.clone(), found[0].line),
            (dir.join("src/main.rs"), 1)
        );
        // Nothing names `tests/t.rs`: said so.
        wb.run_project_act(&mut tree, Act::FindUsages(dir.join("tests/t.rs")));
        wb.sync_project_view(&mut tree);
        assert_eq!(wb.notice.as_deref(), Some("No usages of t.rs found"));
        // A server's answer after the wait: dropped once it comes.
        wb.pv.usages_abandoned.push((0, 7));
        wb.analysis.will_rename_results.push((0, 7, None));
        wb.analysis.will_rename_results.push((0, 8, None));
        wb.sync_project_view(&mut tree);
        assert_eq!(wb.analysis.will_rename_results.len(), 1, "another's kept");
        assert!(wb.pv.usages_abandoned.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Reformat Code on a folder counts only the files it saved; those
    /// it couldn't save are named (D-739).
    #[test]
    fn reformatting_a_folder_counts_honestly() {
        let (mut tree, mut wb, dir) = bench("format-count");
        let (a, b) = (dir.join("src/main.rs"), dir.join("README.md"));
        wb.open(&mut tree, &a).unwrap();
        wb.open(&mut tree, &b).unwrap();
        let editors: Vec<WidgetId> = wb.editors.docs.iter().map(|d| d.editor).collect();
        // `README.md`'s save failed: still unsaved.
        tree.get_mut::<EditorView>(editors[1])
            .unwrap()
            .buffer
            .insert("x");
        wb.pv.format = Some(DirFormat {
            queue: Default::default(),
            batch: editors,
            opened: Vec::new(),
            since: Instant::now(),
            formatting: true,
            reformat: true,
            imports: false,
            done: 0,
            failed: Vec::new(),
        });
        wb.poll_dir_format(&mut tree);
        wb.poll_dir_format(&mut tree);
        assert_eq!(
            wb.notice.as_deref(),
            Some("Reformatted 1 file; 1 file couldn't be saved (README.md)")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Scopes and File Colors pages' edits survive a visit to
    /// another page before OK (D-738), and Cancel drops them.
    #[test]
    fn scope_edits_survive_another_page_until_ok() {
        use crate::scopes_page::Req;
        use crate::settings_dialog::{Outcome, SCOPES_PAGE};
        let (mut tree, mut wb, dir) = bench("pages");
        let edit = |wb: &mut Workbench, tree: &mut WidgetTree, name: &str| {
            wb.settings_dialog.show(tree, &wb.settings, true);
            wb.settings_dialog.select_page(tree, SCOPES_PAGE);
            wb.run_settings_dialog(tree);
            wb.run_settings_dialog(tree);
            let mut p = wb.pv.page.take().expect("the Scopes page");
            let win = wb.settings_dialog.tree(tree).unwrap();
            p.ask_for_tests(win, Req::Add);
            p.ask_for_tests(win, Req::Name(name.into()));
            p.ask_for_tests(win, Req::Pattern("file:*.md".into()));
            wb.pv.page = Some(p);
            wb.settings_dialog.select_page(tree, "Editor/General");
            wb.run_settings_dialog(tree);
            wb.run_settings_dialog(tree);
            assert!(wb.pv.page.is_none(), "another page shown");
        };
        edit(&mut wb, &mut tree, "Docs");
        wb.settings_dialog.press_for_tests(Outcome::Ok);
        wb.run_settings_dialog(&mut tree);
        assert_eq!(wb.pv.scopes.scopes.len(), 1, "kept by OK");
        assert_eq!(wb.pv.scopes.scopes[0].name, "Docs");
        assert!(wb.pv.working.is_none());
        edit(&mut wb, &mut tree, "More");
        wb.settings_dialog.press_for_tests(Outcome::Cancel);
        wb.run_settings_dialog(&mut tree);
        assert_eq!(wb.pv.scopes.scopes.len(), 1, "dropped by Cancel");
        assert!(wb.pv.working.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Scopes page (D-735): Add, a pattern checked as it's typed,
    /// Include from the tree; the working copy kept on OK, not on Cancel.
    #[test]
    fn the_scopes_page_edits_a_working_copy() {
        let (mut tree, mut wb, dir) = bench("page");
        let parent = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let facts = wb.scope_facts(&mut tree);
        let files = vec![
            "src/main.rs".to_string(),
            "src/handlers/a.rs".into(),
            "README.md".into(),
        ];
        let working = Rc::new(RefCell::new(wb.pv.scopes.clone()));
        let mut page = crate::scopes_page::Page::build(
            &mut tree,
            parent,
            crate::settings_dialog::SCOPES_PAGE,
            working.clone(),
            facts,
            files,
            dir.clone(),
            None,
        );
        use crate::scopes_page::Req;
        page.ask_for_tests(&mut tree, Req::Add);
        assert_eq!(working.borrow().scopes[0].name, "Scope");
        page.ask_for_tests(&mut tree, Req::Pattern("file:src//*".into()));
        assert_eq!(page.status_for_tests(&mut tree), "2 files in the scope");
        page.ask_for_tests(&mut tree, Req::Pattern("file:src//* &&".into()));
        assert!(
            page.status_for_tests(&mut tree)
                .starts_with("Pattern expected")
        );
        page.ask_for_tests(&mut tree, Req::Pattern("file:src//*".into()));
        page.select_file_for_tests(&mut tree, "src/handlers");
        page.ask_for_tests(&mut tree, Req::Include(false, true));
        assert_eq!(
            working.borrow().scopes[0].pattern,
            "file:src//*&&!file:src/handlers//*"
        );
        assert_eq!(page.status_for_tests(&mut tree), "1 file in the scope");
        page.ask_for_tests(&mut tree, Req::Name("Mine".into()));
        page.ask_for_tests(&mut tree, Req::Shared(true));
        // A second scope: a name `$` can refer to; names taken, or a
        // predefined scope's, refused (D-738).
        page.ask_for_tests(&mut tree, Req::Add);
        assert_eq!(working.borrow().scopes[1].name, "Scope");
        page.ask_for_tests(&mut tree, Req::Copy);
        assert_eq!(working.borrow().scopes[2].name, "ScopeCopy");
        page.ask_for_tests(&mut tree, Req::Name("Mine".into()));
        assert_eq!(
            page.status_for_tests(&mut tree),
            "A scope named 'Mine' already exists"
        );
        page.ask_for_tests(&mut tree, Req::Name(scopes::OPEN_FILES.into()));
        assert_eq!(
            page.status_for_tests(&mut tree),
            "'Open Files' is a predefined scope"
        );
        assert_eq!(working.borrow().scopes[2].name, "ScopeCopy", "kept");
        page.ask_for_tests(&mut tree, Req::Select(1));
        // References round to itself: an error, at once.
        page.ask_for_tests(&mut tree, Req::Pattern("$Mine||$Scope||$Scope".into()));
        assert_eq!(
            page.status_for_tests(&mut tree),
            "'Scope' refers to itself (at 8)"
        );
        page.ask_for_tests(&mut tree, Req::Pattern("$Mine&&!file:*.md".into()));
        assert_eq!(page.status_for_tests(&mut tree), "1 file in the scope");
        // Renaming a scope renames the references to it.
        page.ask_for_tests(&mut tree, Req::Select(0));
        page.ask_for_tests(&mut tree, Req::Name("Ours".into()));
        assert_eq!(working.borrow().scopes[1].pattern, "$Ours&&!file:*.md");
        page.ask_for_tests(&mut tree, Req::Name("Our scope".into()));
        assert!(
            page.status_for_tests(&mut tree)
                .starts_with("Other scopes refer to $Ours"),
            "a name references couldn't follow"
        );
        page.ask_for_tests(&mut tree, Req::Name("Ours".into()));
        page.ask_for_tests(&mut tree, Req::Select(2));
        page.ask_for_tests(&mut tree, Req::Remove);
        wb.pv.working = Some(working.clone());
        wb.pv.page = Some(page);
        wb.custom_pages_closed(&mut tree, true, false);
        assert!(wb.pv.working.is_none(), "dropped with the window");
        assert_eq!(wb.pv.scopes.scopes[0].name, "Ours");
        assert_eq!(wb.pv.scopes.scopes.len(), 2);
        assert!(
            scopes::shared_file(&dir).is_file(),
            "shared: in .oxide/scopes.toml"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Local History of a folder (D-815, D-817): a file's save and its
    /// folder's deletion are changes; Revert Selection brings the deleted
    /// file back as it was, and the revert is a change too; Revert of the
    /// whole deletion brings both; Put Label shows in the project's
    /// history; a file's diff opens.
    #[test]
    fn a_folders_history_lists_changes_and_restores_deleted_files() {
        let (mut tree, mut wb, dir) = bench("history");
        let a = dir.join("src/handlers/a.rs");
        let b = dir.join("src/handlers/b.rs");
        std::fs::write(&b, "// b\n").unwrap();
        wb.open(&mut tree, &a).unwrap();
        wb.run_history(&mut tree);
        let editor = wb.editors.active().unwrap().editor;
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            let n = e.buffer.len_chars();
            e.buffer.apply_edits(vec![(0..n, "// a2\n".to_string())], 0);
        }
        wb.history.clock = Some(1_000);
        wb.save_all(&mut tree);
        wb.run_history(&mut tree);
        // The folder deleted, as the Project view's Delete does (tests
        // delete rather than use the Trash).
        wb.history.clock = Some(2_000);
        let handlers = dir.join("src/handlers");
        wb.delete_paths(&mut tree, vec![handlers.clone()]);
        assert!(!handlers.exists());
        // The watcher seeing it changes nothing more.
        wb.history_watch(std::slice::from_ref(&handlers));
        wb.run_project_act(&mut tree, Act::LocalHistory(vec![dir.join("src")]));
        let w = wb.folder_history.as_mut().expect("the folder's history");
        let (changes, files) = w.rows_for_tests(&mut tree);
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert!(changes[0].contains("Deleting   2 files"), "{changes:?}");
        assert!(changes[1].contains("Saved   a.rs"), "{changes:?}");
        assert_eq!(files, ["D   src/handlers/a.rs", "D   src/handlers/b.rs"]);
        // Revert Selection on a.rs: only it comes back, as last saved.
        w.press_for_tests(&mut tree, 0, Some(0), "Revert Selection");
        wb.history.clock = Some(3_000);
        wb.run_folder_history(&mut tree);
        assert!(wb.folder_history.is_none(), "closed");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "// a2\n");
        assert!(!b.exists());
        assert_eq!(
            wb.notice
                .as_deref()
                .map(|n| n.starts_with("Reverted 1 file")),
            Some(true)
        );
        // The revert is a change of its own; reverting the deletion
        // (Revert) brings b.rs back too.
        wb.run_project_act(&mut tree, Act::LocalHistory(vec![dir.join("src")]));
        let w = wb.folder_history.as_mut().unwrap();
        let (changes, files) = w.rows_for_tests(&mut tree);
        assert!(changes[0].contains("Revert to"), "{changes:?}");
        assert_eq!(files, ["A   src/handlers/a.rs"]);
        w.press_for_tests(&mut tree, 1, None, "Revert");
        wb.run_folder_history(&mut tree);
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "// b\n");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "// a2\n");
        // Put Label: on the project, shown in its history (the root).
        wb.history.clock = Some(4_000);
        wb.run_project_act(&mut tree, Act::PutLabel);
        wb.label_dialog
            .as_ref()
            .unwrap()
            .answer_for_tests("Before refactoring");
        wb.run_folder_history(&mut tree);
        assert_eq!(wb.notice.as_deref(), Some("Label 'Before refactoring' put"));
        wb.run_project_act(&mut tree, Act::LocalHistory(vec![dir.clone()]));
        let w = wb.folder_history.as_mut().unwrap();
        let (changes, _) = w.rows_for_tests(&mut tree);
        assert!(
            changes[0].contains("Label: Before refactoring"),
            "{changes:?}"
        );
        // A file's diff in a change: a diff tab.
        let diffs = wb.diffs.len();
        w.press_for_tests(&mut tree, 1, Some(0), "Show Difference");
        wb.run_folder_history(&mut tree);
        assert_eq!(wb.diffs.len(), diffs + 1, "a diff opened");
        // One file's Show History is still its revisions' popup.
        wb.run_project_act(&mut tree, Act::LocalHistory(vec![a.clone()]));
        assert!(wb.folder_history.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Scratch files (S12): New Scratch File offers the languages (the
    /// last used first) and opens `scratch.<ext>` in the scratches'
    /// folder, outside the project; the Project view shows them after the
    /// project under Scratches and Consoles ▸ Scratches, again after the
    /// project's tree is replaced; their folder can't be renamed or
    /// deleted, its files can; a deleted one leaves the tree.
    #[test]
    fn scratches_are_made_shown_and_kept_apart() {
        let (mut tree, mut wb, dir) = bench("scratches");
        let sdir = dir.with_file_name(format!("oxide-pv-scratch-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&sdir);
        wb.scratches.dir_override = Some(sdir.clone());
        wb.perform_action_without_cx(&mut tree, &crate::scratches::NEW_SCRATCH);
        let kinds = wb.scratches.popup.as_ref().map(|p| p.1.clone()).unwrap();
        let txt = kinds.iter().position(|(_, e)| e == "txt").unwrap();
        let path = wb.new_scratch(&mut tree, &kinds[txt].1, "note\n").unwrap();
        assert_eq!(path, sdir.join("scratch.txt"));
        assert_eq!(
            wb.editors.active().map(|d| d.path.clone()),
            Some(path.clone())
        );
        assert_eq!(
            wb.scratches.recent().first().map(String::as_str),
            Some("txt")
        );
        wb.sync_project_view(&mut tree);
        let v = view(&wb, &mut tree);
        let rows = |tree: &mut WidgetTree| -> Vec<String> {
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            (0..t.row_count())
                .map(|r| t.node_name(t.node_at(r)).unwrap_or("").to_string())
                .collect()
        };
        assert_eq!(
            rows(&mut tree).last().map(String::as_str),
            Some(crate::scratches::TOP)
        );
        {
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            assert_eq!(
                t.tree.find(&path).map(|n| t.tree.root.join(t.tree.path(n))),
                Some(path.clone())
            );
        }
        // Select Opened File finds it under its folder.
        assert!(wb.select_opened_file(&mut tree));
        {
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            assert_eq!(t.node_name(t.selected_node()), Some("scratch.txt"));
        }
        // A second one, and the tree replaced (a rescan): still there.
        let second = wb.new_scratch(&mut tree, "txt", "").unwrap();
        assert_eq!(second, sdir.join("scratch_1.txt"));
        wb.pv.generation += 1;
        wb.sync_project_view(&mut tree);
        {
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            assert!(t.tree.find(&second).is_some());
            assert_eq!(t.tree.mount_tops().count(), 1, "mounted once");
        }
        // Its folder is a root; its files aren't.
        let acts = |wb: &Workbench| {
            wb.ctx_menu
                .as_ref()
                .map(|m| m.2.clone())
                .unwrap_or_default()
        };
        wb.show_project_menu(&mut tree, &sdir, (10.0, 10.0));
        assert!(
            !acts(&wb)
                .iter()
                .any(|a| matches!(a, CtxAct::Rename(_) | CtxAct::Delete(_)))
        );
        wb.show_project_menu(&mut tree, &second, (10.0, 10.0));
        assert!(acts(&wb).contains(&CtxAct::Rename(second.clone())));
        assert!(acts(&wb).contains(&CtxAct::Action(crate::scratches::NEW_SCRATCH)));
        std::fs::remove_file(&second).unwrap();
        wb.scratches.generation += 1;
        wb.sync_project_view(&mut tree);
        {
            let t = tree.get_mut_quiet::<TreeView>(v).unwrap();
            assert!(t.tree.find(&second).is_none());
        }
        let _ = std::fs::remove_dir_all(&sdir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
