//! The IDE frame (D-074): tool-window stripes and docking areas, the
//! editor area with tabs, and the status bar.
//!
//! ```text
//! ┌──┬───────────┬──────────────────────────┬───────────┬──┐
//! │  │           │ tabs                     │           │  │
//! │s │  left     │ editor                   │  right    │s │
//! │t │  tool     │                          │  tool     │t │
//! │r │  windows  ├──────────────────────────┤  windows  │r │
//! │i │           │ bottom tool windows      │           │i │
//! ├──┴───────────┴──────────────────────────┴───────────┴──┤
//! │ status bar                                              │
//! └─────────────────────────────────────────────────────────┘
//! ```
//!
//! Nothing here names a language (D-070). Tool windows, highlighters and
//! status segments are contributed: built-in generic ones (Project) by the
//! app, language ones by Language Profiles.

pub mod agent_tools;
pub mod agents;
mod analysis;
mod auto_import;
mod background;
mod branch_widget;
mod branches;
mod breadcrumbs;
mod build;
pub mod builds;
mod bulb;
mod call_hierarchy;
mod change_signature;
mod code_vision;
pub mod color_scheme;
pub mod color_scheme_page;
mod commit;
mod completion;
pub mod components;
pub mod components_page;
pub mod consent;
mod console;
pub mod debug;
mod debug_breakpoints;
mod diff;
pub mod docs;
pub mod downloads;
mod editors;
pub mod extensions;
mod find;
mod find_in_files;
pub mod folders;
mod gear;
mod git;
mod git_branches;
mod git_console;
mod git_worktrees;
mod hierarchy;
pub mod hierarchy_query;
mod history;
mod hover;
mod import_dialog;
mod intentions;
pub mod intentions_query;
mod keymap_page;
pub mod language;
mod list_popup;
pub mod live_preview;
pub mod live_templates;
pub mod live_templates_page;
mod log;
mod log_filters;
mod merge;
mod move_dialog;
mod navigation;
mod notifications;
mod params;
pub mod plugins_page;
mod preview_panel;
mod problems;
pub mod profile;
pub mod profiles;
mod project_widget;
pub mod reformat_dialog;
mod rename;
mod run;
pub mod run_configs;
mod run_configs_dialog;
mod run_widget;
mod search;
mod semantic;
mod services;
pub mod settings;
mod settings_dialog;
pub mod shader_pane;
pub mod sounds;
pub mod state;
mod status;
mod stripe;
mod structure;
pub mod syntax;
pub mod syntax_theme;
pub mod table_file;
mod terminal;
pub mod test_runner;
pub mod themes;
mod usages;
pub mod viewers;
mod watch;
pub mod welcome;
mod workspace_edit;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::{EditorView, Highlighter};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Axis, FindActionEntry, Label, Panel, SearchScope, Side, SplitOptions, is_pane_visible,
    set_pane_visible, split,
};
use oxide_ui::kit::{
    Action, ActionRegistry, Keymap, MenuBar, MenuItem, WidgetId, WidgetTree, WindowDelegate,
    actions,
};
use oxide_ui::{Cx, Waker, theme};

use analysis::Analysis;
use language::{GrammarContribution, LanguageServer};
use profile::BackgroundTask;
use syntax::Syntax;

pub use editors::{Document, EditorArea, TabMenu, TabRequest};
use stripe::StripeButton;

/// Workbench actions, with IntelliJ's macOS keys (bound in
/// [`Workbench::install`]).
pub mod workbench_actions {
    use oxide_ui::kit::Action;
    /// IntelliJ `CloseContent` (⌘W).
    pub const CLOSE_TAB: Action = Action::new("editor.closeTab");
    /// IntelliJ `NextTab` (⌃→, ⌘⇧]).
    pub const NEXT_TAB: Action = Action::new("editor.nextTab");
    /// IntelliJ `PreviousTab` (⌃←, ⌘⇧[).
    pub const PREVIOUS_TAB: Action = Action::new("editor.previousTab");
    /// IntelliJ `HideAllWindows` (⌘⇧F12).
    pub const HIDE_ALL_TOOL_WINDOWS: Action = Action::new("toolwindow.hideAll");
    /// Hide the tool window with the focus (⇧⎋, IntelliJ's
    /// HideActiveWindow; a header's — does it to its own, D-241).
    pub const HIDE_ACTIVE_TOOL_WINDOW: Action = Action::new("toolwindow.hideActive");
    /// The Project tree: select the active editor's file (D-241).
    pub const SELECT_OPENED_FILE: Action = Action::new("project.selectOpenedFile");
    /// The Project header's New (+): a file or folder in the selected
    /// folder (D-244).
    pub const PROJECT_NEW: Action = Action::new("project.new");
    /// The Git window's Console and Worktrees tabs, shown (opened again if
    /// closed, D-428).
    pub const GIT_SHOW_CONSOLE: Action = Action::new("git.showConsole");
    pub const GIT_SHOW_WORKTREES: Action = Action::new("git.showWorktrees");
    /// View ▸ Minimap: show or hide the editors' minimap (D-147).
    pub const TOGGLE_MINIMAP: Action = Action::new("editor.toggleMinimap");
    /// View › Appearance › Compact Mode (D-188).
    pub const TOGGLE_COMPACT: Action = Action::new("ide.toggleCompactMode");
    /// Git ▸ Annotate with Git Blame: who last changed each line (D-156).
    pub const GIT_ANNOTATE: Action = Action::new("git.annotate");
    /// Git ▸ Resolve Conflicts…: the merge view for the conflicted file
    /// you're in, else the first (D-308).
    pub const GIT_RESOLVE: Action = Action::new("git.resolveConflicts");
    /// OxIDE ▸ Settings… (⌘,; ADR 0008).
    pub const SETTINGS: Action = Action::new("ide.settings");
    /// The Documentation window (D-431).
    pub const DOCUMENTATION: Action = Action::new("ide.documentation");
    /// Git ▸ Create Git Repository… (D-158).
    pub const GIT_INIT: Action = Action::new("git.init");
    /// Git ▸ Branches…: the branches popup (D-156).
    pub const GIT_BRANCHES: Action = Action::new("git.branches");
    /// IntelliJ `GotoLine`, Navigate ▸ Line/Column… (⌘L).
    pub const GOTO_LINE: Action = Action::new("editor.gotoLine");
    /// Git ▸ Show Diff: the active file against `HEAD` (D-153).
    pub const GIT_SHOW_DIFF: Action = Action::new("git.showDiff");
    /// In a diff: the next and previous difference (F7, ⇧F7; D-297).
    pub const DIFF_NEXT: Action = Action::new("diff.next");
    pub const DIFF_PREV: Action = Action::new("diff.previous");
    /// Git ▸ Fetch, Pull, Push… (IntelliJ's ⌘⇧K; D-152).
    pub const GIT_FETCH: Action = Action::new("git.fetch");
    pub const GIT_PULL: Action = Action::new("git.pull");
    pub const GIT_PUSH: Action = Action::new("git.push");
    /// Git ▸ Commit… (⌘K): the Commit tool window, its message focused.
    pub const GIT_COMMIT: Action = Action::new("git.commit");
    /// File ▸ Local History ▸ Show History, Revert… (D-219).
    pub const LOCAL_HISTORY: Action = Action::new("localHistory.show");
    pub const LOCAL_HISTORY_REVERT: Action = Action::new("localHistory.revert");
    /// File ▸ Open… (D-375): a folder, opened in a new window.
    pub const OPEN_PROJECT: Action = Action::new("ide.openProject");
    /// File ▸ New Project… and Clone Repository… (D-376), also the
    /// welcome screen's.
    pub const NEW_PROJECT: Action = Action::new("ide.newProject");
    pub const CLONE_REPOSITORY: Action = Action::new("ide.cloneRepository");
    /// File ▸ Close Project (D-376): the window closes and the welcome
    /// screen opens.
    pub const CLOSE_PROJECT: Action = Action::new("ide.closeProject");
    /// File ▸ Welcome Screen (D-568): the welcome screen in a window of
    /// its own, this project left open.
    pub const SHOW_WELCOME: Action = Action::new("ide.showWelcome");
}
use workbench_actions::*;

/// Where a tool window docks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Left,
    Bottom,
    Right,
    /// In the left column under the `Left` one (IntelliJ's second group
    /// of left stripe buttons, D-220): either fills the column alone, or
    /// both share it.
    LeftSplit,
    /// In the right column under the `Right` one (IntelliJ's Right
    /// Bottom, D-394), as `LeftSplit` is on the left.
    RightSplit,
    /// Beside the `Bottom` one, at the right (IntelliJ's Bottom Right,
    /// D-394): its buttons at the right stripe's foot.
    BottomRight,
}

/// How many areas: one per anchor.
const AREAS: usize = 6;

impl Anchor {
    fn index(self) -> usize {
        match self {
            Anchor::Left => 0,
            Anchor::Bottom => 1,
            Anchor::Right => 2,
            Anchor::LeftSplit => 3,
            Anchor::RightSplit => 4,
            Anchor::BottomRight => 5,
        }
    }

    fn of_index(a: usize) -> Anchor {
        [
            Anchor::Left,
            Anchor::Bottom,
            Anchor::Right,
            Anchor::LeftSplit,
            Anchor::RightSplit,
            Anchor::BottomRight,
        ][a]
    }

    /// Its stripe: 0 left, 1 right (D-394).
    fn side(self) -> usize {
        match self {
            Anchor::Left | Anchor::LeftSplit | Anchor::Bottom => 0,
            Anchor::Right | Anchor::RightSplit | Anchor::BottomRight => 1,
        }
    }

    /// Its group on its stripe: 0 the first, 1 the second (after the
    /// divider), 2 the foot (the bottom windows').
    fn group(self) -> usize {
        match self {
            Anchor::Left | Anchor::Right => 0,
            Anchor::LeftSplit | Anchor::RightSplit => 1,
            Anchor::Bottom | Anchor::BottomRight => 2,
        }
    }

    fn at(side: usize, group: usize) -> Anchor {
        match (side, group) {
            (0, 0) => Anchor::Left,
            (0, 1) => Anchor::LeftSplit,
            (0, _) => Anchor::Bottom,
            (_, 0) => Anchor::Right,
            (_, 1) => Anchor::RightSplit,
            _ => Anchor::BottomRight,
        }
    }
}

/// Areas that share a place (D-220, D-394): the first fills it alone,
/// the second alone, or both share it, split. The left column, the right
/// column and the bottom row; the first area's split shows the place, the
/// second's divides it.
const PAIRS: [(usize, usize); 3] = [(0, 3), (2, 4), (1, 5)];

/// The pair `a` is in, and whether it's the pair's second.
fn pair_of(a: usize) -> (usize, bool) {
    let p = PAIRS
        .iter()
        .position(|(x, y)| *x == a || *y == a)
        .unwrap_or(0);
    (p, PAIRS[p].1 == a)
}

/// A tool window's own header control (D-241): its icon, its name (the
/// tooltip, shortcut after two spaces) and the action it performs. `Expand
/// All` and `Collapse All` act on the window's tree.
#[derive(Clone)]
pub struct ToolControl {
    pub icon: oxide_render::Icon,
    pub title: String,
    pub action: Action,
}

/// A tool window's header controls (D-241), shown while it's hovered or
/// focused, as IntelliJ's: its own, then the standard Options (⋮: Move To,
/// Hide) and Hide (—), which a window can turn off.
///
/// When the header is too narrow for them all, they're dropped (D-423):
/// first those in `drop_first`, in its order; then its other own
/// controls, the last first; then Hide; Options last (its menu has Hide).
#[derive(Clone)]
pub struct Controls {
    pub custom: Vec<ToolControl>,
    pub options: bool,
    pub hide: bool,
    /// Own controls (by action) to drop first, in this order (D-423).
    pub drop_first: Vec<Action>,
    /// Own controls that open a menu (D-426): the corner triangle, and
    /// the menu under the button.
    pub menus: Vec<Action>,
    /// Own controls followed by a divider (D-426), as Project's New.
    pub divider_after: Vec<Action>,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            custom: Vec::new(),
            options: true,
            hide: true,
            drop_first: Vec::new(),
            menus: Vec::new(),
            divider_after: Vec::new(),
        }
    }
}

impl Controls {
    /// Each control's drop weight (D-423), in `ControlKind` order: the
    /// lowest go first.
    fn weights(&self, kinds: &[ControlKind]) -> Vec<u32> {
        let rest = self.drop_first.len() as u32 + 1;
        kinds
            .iter()
            .map(|k| match k {
                ControlKind::Custom(a) => self
                    .drop_first
                    .iter()
                    .position(|d| d == a)
                    .map_or(rest, |p| p as u32 + 1),
                ControlKind::Hide => 1000,
                ControlKind::Options => 1001,
            })
            .collect()
    }
}

/// What a header control does.
#[derive(Clone, Debug, PartialEq)]
enum ControlKind {
    Custom(Action),
    Options,
    Hide,
}

impl Anchor {
    /// Its name in saved state and menus (D-241).
    fn key(self) -> &'static str {
        match self {
            Anchor::Left => "left",
            Anchor::Bottom => "bottom",
            Anchor::Right => "right",
            Anchor::LeftSplit => "left_split",
            Anchor::RightSplit => "right_split",
            Anchor::BottomRight => "bottom_right",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        Some(match k {
            "left" => Anchor::Left,
            "bottom" => Anchor::Bottom,
            "right" => Anchor::Right,
            "left_split" => Anchor::LeftSplit,
            "right_split" => Anchor::RightSplit,
            "bottom_right" => Anchor::BottomRight,
            _ => return None,
        })
    }

    /// IntelliJ's names, in Options ▸ Move To.
    fn title(self) -> &'static str {
        match self {
            Anchor::Left => "Left Top",
            Anchor::LeftSplit => "Left Bottom",
            Anchor::Bottom => "Bottom Left",
            Anchor::BottomRight => "Bottom Right",
            Anchor::Right => "Right Top",
            Anchor::RightSplit => "Right Bottom",
        }
    }

    const ALL: [Anchor; 6] = [
        Anchor::Left,
        Anchor::LeftSplit,
        Anchor::Bottom,
        Anchor::BottomRight,
        Anchor::Right,
        Anchor::RightSplit,
    ];
}

/// Builds a tool window's content (an unparented widget), once.
pub type ToolWindowContent = Box<dyn FnOnce(&mut WidgetTree, &WorkbenchHandle) -> WidgetId>;

/// A tool window contribution.
pub struct ToolWindow {
    /// Stable id, e.g. `"project"`. Its toggle action is `toolwindow.<id>`.
    pub id: String,
    pub title: String,
    pub anchor: Anchor,
    /// The stripe button's icon (IntelliJ's are 20×20; smaller ones are
    /// centred), else its short label.
    pub icon: Option<oxide_render::Icon>,
    /// Short label on the stripe button when there's no icon.
    pub stripe_label: String,
    /// Keys for the toggle action, e.g. `"cmd+1"`.
    pub keys: Option<String>,
    /// Shown when the workbench opens.
    pub open: bool,
    /// Builds the content (an unparented widget) once.
    pub content: ToolWindowContent,
    /// Builds a widget for the header, after the title (D-130): e.g. the
    /// Terminal's session tabs, IntelliJ's tool window tabs and toolbars.
    /// It gets the header's height and the width left.
    pub title_accessory: Option<ToolWindowContent>,
    /// Builds the header's title in place of the plain bold label (D-423):
    /// e.g. a `PopUpButton::heading` choosing between views, as IntelliJ's
    /// Project ▾. `None`: the title as a label.
    pub title_widget: Option<ToolWindowContent>,
    /// Its header's controls (D-241).
    pub controls: Controls,
}

impl ToolWindow {
    pub fn action(&self) -> Action {
        Action(format!("toolwindow.{}", self.id).into())
    }
}

/// "Debugging code" in the Debug window's empty state (D-239): RustRover's
/// guide, until OxIDE has documentation of its own.
/// A tool window's empty state (D-239): over `parent` (made a positioning
/// container), below its top hairline, opaque and on its own layer,
/// `content` centred. Hidden and shown by its owner.
pub(crate) fn empty_state(tree: &mut WidgetTree, parent: WidgetId, content: WidgetId) -> WidgetId {
    use oxide_ui::kit::taffy::{JustifyContent, Position};
    if let Some(p) = tree.get_mut_quiet::<Panel>(parent) {
        p.style.position = Position::Relative;
    }
    let zero = LengthPercentageAuto::length(0.0);
    let overlay = tree.add_child(
        parent,
        Panel::new(Style {
            position: Position::Absolute,
            inset: oxide_ui::kit::taffy::Rect {
                left: zero,
                right: zero,
                top: LengthPercentageAuto::length(1.0),
                bottom: zero,
            },
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            ..Default::default()
        })
        .background(theme::PANEL)
        .over_content()
        .labeled("Empty"),
    );
    tree.append(overlay, content);
    overlay
}

/// A Find in Files search running again for the Find window (D-236).
type FindRerun = (
    String,
    find_in_files::Search,
    std::sync::mpsc::Receiver<Vec<usages::Usage>>,
);

/// What + ▸ Attach Image… may choose: images and videos (D-287).
const IMAGE_TYPES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tiff", "tif", "bmp", "svg", "mov", "mp4",
    "m4v", "webm",
];

/// Files a picker chose for a chat (D-285).
type Chosen = (usize, Vec<PathBuf>);

/// What a context menu's row does (D-244): an action (the editor's menu,
/// through the focused editor then the workbench), or a file operation.
#[derive(Clone, Debug, PartialEq)]
enum CtxAct {
    Action(Action),
    NewFile(PathBuf),
    NewDir(PathBuf),
    /// New ▸ a language's kind of file (D-426): the folder, its title and
    /// extension.
    NewTyped(PathBuf, &'static str, &'static str),
    Rename(PathBuf),
    /// Move… (F6, D-612): the project tree's selected files and folders.
    MoveFiles(Vec<PathBuf>),
    /// Delete, Cut and Copy take the project tree's selected files (D-251).
    Delete(Vec<PathBuf>),
    /// Cut, Copy, Paste of files in the project tree (D-248): the files,
    /// and the folder to paste into.
    CutFile(Vec<PathBuf>),
    CopyFile(Vec<PathBuf>),
    PasteInto(PathBuf),
    CopyAbsolute(PathBuf),
    CopyRelative(PathBuf),
    CopyName(PathBuf),
    Reveal(PathBuf),
    Terminal(PathBuf),
    /// Run or debug (true) a file's program from the Project tree (D-620).
    RunMarker(profile::RunMarker, bool),
    /// + ▸ Attach Image…: the file picker for chat `usize` (D-285, D-287).
    ChooseFiles(usize),
    /// + ▸ Reference a File: `@` in chat `usize`'s prompt (D-287).
    StartMention(usize),
    /// An agent session's Rename… and Delete (its id, title).
    RenameSession(String, String),
    DeleteSession(String, String),
    /// New Session with an agent (its index, D-262); the agents' settings.
    AgentNew(usize),
    AgentSettings,
    /// A chat's changes reviewed (false) or undone (true).
    AgentChanges(usize, bool),
    /// References and artifacts (D-264): a link opened or copied, a file
    /// opened, text put in a chat's prompt.
    OpenUrl(String),
    CopyText(String),
    OpenFile(PathBuf),
    AgentInsert(usize, String),
    /// A changed file's diff, or its rollback (confirmed first).
    AgentFileDiff(usize, PathBuf),
    AgentRollback(usize, Option<PathBuf>, usize),
    /// A message's action in a chat (D-265); a prompt sent in one.
    AgentMessage(usize, usize, agents::MessageAct),
    AgentSend(usize, String),
    /// A table's row or column command (D-387): the table view, what.
    Table(WidgetId, editors::TableAct),
    /// Mark Directory as ▸ (D-382): a folder, its new kind (`None`:
    /// unmarked).
    MarkFolder(PathBuf, Option<oxide_ui::tree::FolderKind>),
}

/// The consent question on screen (D-379): the server's spec, the
/// dialog, and the answer.
type ConsentDialog = (usize, WidgetId, Rc<std::cell::Cell<Option<usize>>>);

/// File ▸ New Project… or Clone Repository…'s dialog (D-376).
/// This Window / New Window asked about a project (ADR 0022).
struct OpenPrompt {
    path: PathBuf,
    overlay: WidgetId,
    choice: Rc<std::cell::Cell<Option<usize>>>,
    remember: Rc<std::cell::Cell<bool>>,
}

enum ProjectDialog {
    New(welcome::NewProjectDialog),
    Clone(welcome::CloneDialog),
}

/// A name being asked for (D-244): a new file or folder in a folder, or
/// a file's new name.
#[derive(Clone, Debug, PartialEq)]
enum FilePrompt {
    NewFile(PathBuf),
    /// A new file of a kind (D-426): its folder and extension, added to a
    /// name typed without it.
    NewTyped(PathBuf, &'static str),
    NewDir(PathBuf),
    Rename(PathBuf),
    /// A copy's name, where its own is taken (D-248): the file, the folder.
    CopyAs(PathBuf, PathBuf),
    /// An agent session's new title (its id, D-261).
    RenameSession(String),
    /// A table column's new title (D-387): the table view, the column.
    RenameColumn(WidgetId, usize),
    /// A new worktree's branch (D-428): made beside the repository.
    NewWorktree,
    /// New SSH Session…'s host (D-444): `user@host`.
    SshSession,
}

/// A move under way (D-248): files or folders (from, to), waiting for the
/// language servers' edits (a module's `mod` line) until `deadline`.
struct FileMove {
    moves: Vec<(PathBuf, PathBuf)>,
    waiting: Vec<(usize, oxide_lsp::RequestId)>,
    edits: Vec<oxide_lsp::WorkspaceEdit>,
    deadline: std::time::Instant,
}

/// The length of a file name without its extension (all of it for
/// `.gitignore` and names without one): what Rename selects (D-248).
fn stem_len(name: &str) -> usize {
    match name.rfind('.') {
        Some(i) if i > 0 => i,
        _ => name.len(),
    }
}

/// A name like `name` that's free in `dir`: `main_copy.rs`, then
/// `main_copy2.rs`… (D-248).
fn free_name(dir: &Path, name: &str) -> String {
    let (stem, ext) = name.split_at(stem_len(name));
    (1..)
        .map(|i| {
            let n = if i == 1 { String::new() } else { i.to_string() };
            format!("{stem}_copy{n}{ext}")
        })
        .find(|n| !dir.join(n).exists())
        .unwrap()
}

/// A cut or copied file's path on the system clipboard, as IntelliJ's;
/// not from tests (they'd overwrite the real one).
fn path_to_clipboard(paths: &[PathBuf]) {
    let text = paths
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    #[cfg(not(test))]
    oxide_ui::clipboard::set(&text);
    #[cfg(test)]
    let _ = text;
}

/// A chat's title as its tab's (file) name: a slash in it ("src/main.rs")
/// would make folders of it.
fn tab_name(title: &str) -> String {
    title.replace(['/', '\\'], "\u{2215}")
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// An editor's selection for an agent's prompt (D-261): its lines
/// (1-based; a selection ending at a line's start leaves that line out)
/// and text. `None` without one.
fn selection_attachment(e: &EditorView, path: &Path) -> Option<agents::Attachment> {
    let r = e.buffer.selected_range();
    if r.is_empty() {
        return None;
    }
    let (first, _) = e.buffer.char_to_line_col(r.start);
    let (mut last, col) = e.buffer.char_to_line_col(r.end);
    if col == 0 && last > first {
        last -= 1;
    }
    Some(agents::Attachment::Selection {
        path: path.to_path_buf(),
        lines: (first + 1, last + 1),
        text: e.buffer.selected_text(),
    })
}

/// Copy a file, or a folder and everything in it (D-248).
fn copy_recursively(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_recursively(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// How long a move waits for the servers' edits before going without.
const MOVE_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// An open context menu: its overlay, the row chosen, what each row does.
type OpenCtxMenu = (WidgetId, Rc<std::cell::Cell<Option<usize>>>, Vec<CtxAct>);
/// Delete's confirmation (D-244): its dialog, the button chosen, the file.
type DeleteConfirm = (WidgetId, Rc<std::cell::Cell<Option<usize>>>, Vec<PathBuf>);
/// Delete's confirmation for an agent session (D-261): its dialog, the
/// button chosen, the session's id.
type SessionDelete = (WidgetId, Rc<std::cell::Cell<Option<usize>>>, String);
/// Accept's confirmation (D-267).
type AcceptConfirm = (
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
    Vec<(PathBuf, Option<String>)>,
    Vec<PathBuf>,
);
/// Rollback's confirmation (D-264).
type RollbackConfirm = (
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
    usize,
    Option<PathBuf>,
);
/// Right-clicks in the project tree (D-244): the file and where.
type MenuQueue = Rc<RefCell<Vec<(PathBuf, (f32, f32))>>>;
/// Recent Files' or Bookmarks' open popup (D-251), and each row's file
/// and line.
type OpenList = (list_popup::ListPopup, Vec<(PathBuf, Option<usize>)>);
/// Rows dropped on folders in the project tree (D-248): file, folder.
type DropQueue = Rc<RefCell<Vec<(Vec<PathBuf>, PathBuf)>>>;

/// What a tool window's Options menu does (D-241).
#[derive(Clone, Copy, Debug, PartialEq)]
enum ToolMenuAct {
    MoveTo(Anchor),
    Hide,
}

/// An open tool window Options menu: its overlay, the row chosen, the
/// window's toggle, and what each row id does.
type OpenToolMenu = (
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
    Action,
    Vec<ToolMenuAct>,
);

/// An open tab menu (D-231): its overlay, the row chosen, its tab's file,
/// and what each row id does.
type OpenTabMenu = (
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
    PathBuf,
    Vec<TabMenu>,
);

/// How editors look, from the settings (D-589): the font family list
/// (the user's choice, their fallback, then the default), ligatures, the
/// size before zoom and what's shown besides text.
#[derive(Clone, Debug, PartialEq)]
struct EditorLook {
    family: String,
    ligatures: bool,
    size: f32,
    line_height: f32,
    visuals: oxide_editor::Visuals,
    separators: bool,
}

impl Default for EditorLook {
    fn default() -> Self {
        Self {
            family: theme::MONO_FONT.to_string(),
            ligatures: true,
            size: 13.0,
            line_height: 20.0,
            visuals: oxide_editor::Visuals::default(),
            separators: false,
        }
    }
}

/// The smallest and largest font sizes zooming reaches (points).
const ZOOM_SIZES: (f32, f32) = (6.0, 72.0);

impl EditorLook {
    fn from_settings(s: &settings::Settings) -> Self {
        let family = [
            s.text("editor.font.family"),
            s.text("editor.font.fallback"),
            theme::MONO_FONT.to_string(),
        ]
        .into_iter()
        .filter(|f| !f.trim().is_empty())
        .collect::<Vec<_>>()
        .join(", ");
        Self {
            family,
            ligatures: s.bool("editor.font.ligatures"),
            size: s.int("editor.font.size") as f32,
            line_height: s.int("editor.font.line_height") as f32,
            visuals: oxide_editor::Visuals {
                line_numbers: s.bool("editor.line_numbers"),
                whitespace: s.bool("editor.whitespace"),
                right_margin: s
                    .bool("editor.right_margin.show")
                    .then(|| s.int("editor.right_margin").max(1) as usize),
                zoom_gestures: s.bool("editor.font.zoom_gestures"),
                inline_problems: s.bool("editor.inline_problems"),
            },
            separators: s.bool("editor.method_separators"),
        }
    }

    /// The font size and line height with `zoom` points added, the line
    /// height growing in step.
    fn size(&self, zoom: f32) -> (f32, f32) {
        let size = (self.size + zoom).clamp(ZOOM_SIZES.0, ZOOM_SIZES.1).round();
        (size, (self.line_height * size / self.size.max(1.0)).round())
    }
}

/// The byte of an LSP position (UTF-16) in `text`.
fn byte_at(text: &str, p: oxide_lsp::Position) -> usize {
    let mut line_start = 0;
    for _ in 0..p.line {
        match text[line_start..].find('\n') {
            Some(i) => line_start += i + 1,
            None => return text.len(),
        }
    }
    let mut units = 0;
    for (i, c) in text[line_start..].char_indices() {
        if units >= p.character as usize || c == '\n' {
            return line_start + i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The LSP position (UTF-16) of byte `b` of `text`.
fn lsp_position(text: &str, b: usize) -> oxide_lsp::Position {
    let b = b.min(text.len());
    let before = &text[..b];
    let line = before.matches('\n').count() as u32;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    oxide_lsp::Position {
        line,
        character: text[start..b].encode_utf16().count() as u32,
    }
}

/// Error Description (D-598): of the problems on the caret's line, the
/// one around the caret (else the line's first), errors first, as
/// Markdown: its message in full, then where it's from with its code
/// linked to its explanation.
fn error_description(diagnostics: &[oxide_lsp::Diagnostic], at: (u32, u32)) -> Option<String> {
    use oxide_lsp::Severity;
    let on_line: Vec<&oxide_lsp::Diagnostic> = diagnostics
        .iter()
        .filter(|d| d.range.start.line <= at.0 && at.0 <= d.range.end.line)
        .collect();
    let rank = |d: &oxide_lsp::Diagnostic| {
        let around = (d.range.start.line, d.range.start.character) <= at
            && at <= (d.range.end.line, d.range.end.character);
        let severity = match d.severity {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Information => 2,
            Severity::Hint => 3,
        };
        (!around, severity)
    };
    let d = on_line.into_iter().min_by_key(|d| rank(d))?;
    let kind = match d.severity {
        Severity::Error => "Error",
        Severity::Warning => "Warning",
        Severity::Information => "Information",
        Severity::Hint => "Hint",
    };
    // The message as written (servers break lines on purpose).
    let message = d.message.trim_end().replace('\n', "  \n");
    let mut md = format!("**{kind}:** {message}");
    let from = d.source.as_deref().unwrap_or("");
    let code = match (&d.code, &d.href) {
        (Some(c), Some(h)) => format!("[{c}]({h})"),
        (Some(c), None) => format!("`{c}`"),
        (None, Some(h)) => format!("[Explanation]({h})"),
        (None, None) => String::new(),
    };
    if !from.is_empty() || !code.is_empty() {
        md.push_str(&format!("\n\n{from} {code}"));
    }
    Some(md.trim_end().to_string())
}

/// Type Info (D-595): the hover's first code block (the type or the
/// signature), without its documentation.
fn type_info(hover: &serde_json::Value) -> language::ServerAnswer {
    let Some(md) = oxide_lsp::hover_markdown(&hover["contents"]) else {
        return language::ServerAnswer::Nothing("No type information here".into());
    };
    let mut lines = md.lines();
    let block: Option<String> = lines.by_ref().find(|l| l.starts_with("```")).map(|fence| {
        let body: Vec<&str> = lines.take_while(|l| !l.starts_with("```")).collect();
        format!("{fence}\n{}\n```", body.join("\n"))
    });
    language::ServerAnswer::Markdown(block.unwrap_or(md))
}

/// Quick Definition (D-595): the definition's code, from a `definition`
/// answer (a link's whole target range, else up to 12 lines from a
/// location), read by `read`, with where it is.
fn quick_definition(
    answer: &serde_json::Value,
    read: &dyn Fn(&Path) -> Option<String>,
    root: &Path,
) -> language::ServerAnswer {
    let first = match answer {
        serde_json::Value::Array(a) => a.first(),
        v if v.is_object() => Some(v),
        _ => None,
    };
    let Some(first) = first else {
        return language::ServerAnswer::Nothing("No definition found".into());
    };
    let (uri, range, whole) = match first.get("targetUri") {
        Some(u) => (u, &first["targetRange"], true),
        None => (&first["uri"], &first["range"], false),
    };
    let Some(path) = uri.as_str().and_then(oxide_lsp::uri_to_path) else {
        return language::ServerAnswer::Nothing("No definition found".into());
    };
    let line = |k: &str| range[k]["line"].as_u64().unwrap_or(0) as usize;
    let (from, to) = if whole {
        (line("start"), line("end").min(line("start") + 40))
    } else {
        (line("start"), line("start") + 11)
    };
    let Some(text) = read(&path) else {
        return language::ServerAnswer::Nothing(format!("Can't read {}", path.display()));
    };
    let code: Vec<&str> = text.lines().skip(from).take(to + 1 - from).collect();
    let fence = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let shown = path.strip_prefix(root).unwrap_or(&path).display();
    language::ServerAnswer::Markdown(format!(
        "```{fence}\n{}\n```\n\n`{shown}:{}`",
        code.join("\n"),
        from + 1
    ))
}

/// Files reformatted and their imports optimized, one at a time, before
/// saving them (Actions on Save) or as Reformat File and Optimize Imports
/// ask (D-593). Each step waits for its server's answer, at most
/// [`RUN_WAIT`]; a file that can't be done is left (and saved) as it is.
struct FormatRun {
    queue: std::collections::VecDeque<WidgetId>,
    /// The file being done, what for, and since when.
    step: Option<(WidgetId, RunStep, std::time::Instant)>,
    imports: bool,
    reformat: bool,
    /// Only the selected text (Reformat File).
    selection: bool,
    save: bool,
    /// Say what happened (a command), else quiet (saving).
    tell: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunStep {
    /// The imports action asked for.
    Imports,
    /// Its edit asked for (resolve).
    Resolve,
    /// Formatting to ask for, on the next frame (once an edit made has
    /// reached the server).
    FormatNext,
    /// Formatting asked for.
    Format,
}

/// How long a format run waits for a server's answer.
const RUN_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

impl FormatRun {
    /// Actions on Save.
    fn saving(reformat: bool, imports: bool) -> Self {
        Self {
            queue: Default::default(),
            step: None,
            imports,
            reformat,
            selection: false,
            save: true,
            tell: false,
        }
    }

    /// Reformat File or Optimize Imports.
    fn asked(reformat: bool, imports: bool, selection: bool) -> Self {
        Self {
            save: false,
            tell: true,
            selection,
            ..Self::saving(reformat, imports)
        }
    }
}

/// Next / Previous Method's stop from byte `at` (D-587): the first
/// start after it, or the last before it.
fn next_stop(starts: &[usize], at: usize, down: bool) -> Option<usize> {
    if down {
        starts.iter().copied().find(|&s| s > at)
    } else {
        starts.iter().rev().copied().find(|&s| s < at)
    }
}

/// Read the editor font's choices off the UI thread (D-589), at startup.
pub use oxide_render::warm_fonts;

/// A file and a position in it (line, UTF-16 column).
type Goto = (PathBuf, (u32, u32));

/// Shared with tool-window content: lets a widget ask the workbench to
/// open a file (e.g. the Project view's `on_open`).
#[derive(Clone, Default)]
pub struct WorkbenchHandle {
    open_queue: Rc<RefCell<Vec<PathBuf>>>,
    /// Files to preview (D-587), and whether Space asked.
    preview_queue: Rc<RefCell<Vec<(PathBuf, bool)>>>,
    /// Right-clicks on the project tree's files: their menus (D-244).
    menu_queue: MenuQueue,
    /// Rows dragged onto folders in the project tree (D-248).
    drop_queue: DropQueue,
    /// Files to open at a position, navigating.
    goto_queue: Rc<RefCell<Vec<Goto>>>,
}

impl WorkbenchHandle {
    /// A file's (or folder's) context menu at `at` (window px), as the
    /// project tree's right-click (D-244).
    pub fn project_menu(&self, path: PathBuf, at: (f32, f32)) {
        self.menu_queue.borrow_mut().push((path, at));
    }

    /// A file or folder dropped on a folder in the project tree: moved
    /// there (D-248).
    pub fn project_drop(&self, paths: Vec<PathBuf>, dir: PathBuf) {
        self.drop_queue.borrow_mut().push((paths, dir));
    }

    /// Open a file in the editor area (on the next frame).
    pub fn open(&self, path: PathBuf) {
        self.open_queue.borrow_mut().push(path);
    }

    /// A file clicked once in the Project view, or Space on it (D-587):
    /// shown in the preview tab (a click only with the setting on).
    pub fn preview(&self, path: PathBuf, space: bool) {
        self.preview_queue.borrow_mut().push((path, space));
    }

    /// Go to a position in a file (on the next frame), remembering where
    /// we were for Back (e.g. a usage in the Find tool window).
    pub fn open_at(&self, path: PathBuf, at: (u32, u32)) {
        self.goto_queue.borrow_mut().push((path, at));
    }
}

/// One docking area: its split, the tool windows in it, which one shows.
struct Area {
    split: WidgetId,
    deck: WidgetId,
    windows: Vec<(Action, WidgetId, WidgetId)>, // (toggle action, content, stripe button)
    shown: Option<usize>,
}

/// The File Cache Conflict dialog showing: the file, the dialog, and the
/// cell its choice lands in.
type Conflict = (PathBuf, WidgetId, Rc<std::cell::Cell<Option<usize>>>);

/// A message's first line with text (git's errors run on).
fn first_line(s: &str) -> &str {
    s.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

/// A question asked: its dialog, answer, and what each button does.
type BranchAsk = (
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
    Vec<BranchAnswer>,
);

/// What a button of the Branches popup's questions does (D-319).
#[derive(Clone, Debug)]
enum BranchAnswer {
    Nothing,
    Checkout(git::CheckoutReq),
    /// Rebase a local branch onto the remote one it's ahead of.
    RebaseOntoRemote {
        local: String,
        remote: String,
    },
    /// Drop Local Commits: the local branch reset to the remote one.
    DropLocal {
        remote: String,
    },
    DeleteRemote(String),
}

/// A conflict being asked about (D-310).
struct Resolution {
    path: PathBuf,
    overlay: WidgetId,
    choice: Rc<std::cell::Cell<Option<usize>>>,
    how: [Option<oxide_git::merge::Resolution>; 3],
}

/// Chooses a highlighter for a file (contributed by languages).
pub type HighlighterFor = Box<dyn Fn(&Path) -> Highlighter>;

/// The selected configuration's destination field, its choices (value,
/// label) and its value (ADR 0016).
type SelectedDestination = (run_configs::Destinations, Vec<(String, String)>, String);

pub struct Workbench {
    pub root_dir: PathBuf,
    /// The current editor group (where files open and tab actions apply).
    pub editors: EditorArea,
    /// The other groups of a split (D-107), in no particular order (the
    /// tree has their places).
    other_groups: Vec<EditorArea>,
    /// Holds the groups: one group, or a tree of splits of them (D-340).
    groups_box: WidgetId,
    /// The splits between groups (their gaps follow the density).
    group_splits: Vec<WidgetId>,
    /// Splits whose closed group is sliding out: (split, the other side),
    /// the split replaced by the other side once it's done.
    closing_splits: Vec<(WidgetId, WidgetId)>,
    /// The band under the transparent title bar, the system title bar's
    /// height, and the project's name in it.
    title_row: WidgetId,
    title_height: f32,
    /// The agents' tool calls waiting on the preview (D-368): each with
    /// the pane's generation when asked, and when.
    preview_waits: Vec<(agent_tools::ToolCall, u64, std::time::Instant)>,
    /// What the agents' open-files list was last made for: the active
    /// file and every tab's.
    open_files_for: (Option<PathBuf>, Vec<PathBuf>),
    /// The title bar's project widget (D-568), where it was clicked, and
    /// its popup.
    project_widget: WidgetId,
    project_clicked: Rc<std::cell::Cell<Option<oxide_render::Rect>>>,
    project_popup: Option<project_widget::ProjectPopup>,
    /// The left and right tool window stripes.
    stripes: [WidgetId; 2],
    /// The row under it: stripes and the islands' splits.
    main: WidgetId,
    /// The view each file is registered under with the language servers
    /// and the syntax layer; other views of it are aliases.
    primaries: std::collections::HashMap<PathBuf, WidgetId>,
    areas: [Area; AREAS],
    status_left: WidgetId,
    /// The navigation bar in the status bar (D-143), and clicks on it.
    crumbs: WidgetId,
    crumb_clicks: Rc<RefCell<Vec<usize>>>,
    crumb_popup: breadcrumbs::CrumbPopup,
    /// Languages' symbol icons, for breadcrumbs (D-145).
    symbol_icons: Vec<language::SymbolIcons>,
    status_right: WidgetId,
    status_clicks: Rc<RefCell<Vec<status::Button>>>,
    /// The status bar's popups (D-146).
    line_endings: status::Choices<oxide_text::LineEnding>,
    encodings: status::Choices<oxide_text::Encoding>,
    indents: status::Choices<oxide_text::Indent>,
    goto_line: status::GoToLine,
    /// Set by a stripe button just before it sends its toggle action: a
    /// click hides a shown tool window even when it isn't focused.
    stripe_clicked: Rc<std::cell::Cell<bool>>,
    /// Stripe buttons' drags (D-383), and the preview while one goes on.
    stripe_drags: stripe::Drags,
    dock_preview: Option<WidgetId>,
    /// While a button is dragged: the gap it would land in, and the
    /// button (hidden meanwhile), as IntelliJ's stripes open up.
    drag_gap: Option<(WidgetId, WidgetId)>,
    /// The stripe group the gap's in (side, group), and the slots left
    /// shrinking where it was (D-435), out of the layout.
    drag_group: Option<(usize, usize)>,
    drag_ghosts: Vec<WidgetId>,
    /// The background tasks indicator and its popup (D-118).
    background: background::Background,
    /// The language servers' button and popup, beside it (D-123).
    services: services::Services,
    /// Extra right-hand status text (e.g. a language server's state).
    pub status_segments: Vec<String>,
    handle: WorkbenchHandle,
    highlighter_for: HighlighterFor,
    /// Tool windows to register as actions/keys/menu items in `install`.
    registered: Vec<(Action, String, Option<String>)>,
    /// Profile actions (registered in `install`, handled by `tasks`).
    profile_actions: Vec<(Action, String, Option<String>)>,
    /// Profile background tasks, their latest status text, and the waker
    /// they were started with (first frame).
    tasks: Vec<(Box<dyn BackgroundTask>, Option<String>)>,
    waker: Option<Waker>,
    /// A chat whose file picker opens on the next frame, and what pickers
    /// chose, by chat (D-285).
    choose_files: Option<usize>,
    /// File ▸ Open… asked, and the folder chosen (`Some(None)`: cancelled;
    /// D-375).
    open_asked: bool,
    open_chosen: Rc<RefCell<Option<Option<PathBuf>>>>,
    /// New Project's templates, the languages' (D-376), and its or Clone
    /// Repository's dialog while open.
    project_templates: Vec<language::ProjectTemplate>,
    /// New ▸'s kinds of file (D-426), from the languages.
    new_file_types: Vec<language::NewFileType>,
    /// Where a menu opened from a header control goes (under the button,
    /// D-426), for the action it performs.
    menu_anchor: Option<(f32, f32)>,
    /// Header controls fading out (D-426): hidden once faded.
    controls_fading: Vec<WidgetId>,
    project_dialog: Option<ProjectDialog>,
    /// File ▸ Close Project asked (D-376): handled on the next frame.
    close_asked: bool,
    /// Windows asked for (ADR 0022): each a command line for the app (a
    /// folder, `--welcome`), handed to the host when next drawn.
    windows_asked: Vec<Vec<String>>,
    /// Projects to open, each in a new window or this one as the setting
    /// says, else as asked (`open_prompt`).
    projects_to_open: Vec<PathBuf>,
    /// This Window / New Window asked about a project: its folder, the
    /// dialog, the choice and "don't ask again".
    open_prompt: Option<OpenPrompt>,
    /// Asking whether a plugin may run its language server (D-379): the
    /// server's spec, the dialog, and the answer.
    consent_dialog: Option<ConsentDialog>,
    /// A configuration waiting for its debugger's download (D-525): its
    /// name and the download; the question's dialog and answer while it's
    /// asked; the downloads.
    debug_waiting: Option<(String, language::ServerDownload)>,
    debug_consent: Option<(WidgetId, Rc<std::cell::Cell<Option<usize>>>)>,
    debug_downloads: downloads::Downloads,
    /// What the project's folders are (D-382): excluded names, profiles'
    /// kinds, the user's marks.
    folders: folders::Folders,
    /// Settings ▸ Plugins (D-381): who manages plugins (the app's), the
    /// page while it shows, and Restart OxIDE asked.
    plugin_manager: Option<Box<dyn plugins_page::PluginManager>>,
    /// Draws diagram languages' code blocks (D-384).
    diagrams: Option<oxide_ui::kit::widgets::DiagramRenderer>,
    plugins_page: Option<plugins_page::PluginsPage>,
    /// Settings ▸ Components while it shows, and the installs (D-570).
    components_page: Option<components_page::ComponentsPage>,
    /// Files being reformatted or having imports optimized, before saving
    /// or for Reformat File and Optimize Imports (D-593).
    format_run: Option<FormatRun>,
    /// Reformat File's dialog, and its last choices.
    reformat_dialog: Option<reformat_dialog::ReformatDialog>,
    reformat_choice: reformat_dialog::Choice,
    /// How Optimize Imports is asked, by language (D-593).
    imports: Vec<language::ImportsContribution>,
    /// Languages' requests of their servers' own, as actions (D-595).
    server_requests: Vec<language::ServerRequest>,
    /// The popup showing a request's answer: it, its editor, and the text
    /// version and caret it's for (it goes when they change).
    request_popup: Option<(WidgetId, WidgetId, u64, usize)>,
    /// Settings ▸ Editor ▸ Color Scheme while it shows (D-592).
    color_scheme_page: Option<color_scheme_page::ColorSchemePage>,
    /// Settings ▸ Editor ▸ Live Templates while it shows (D-628), and a
    /// template Save as Live Template made for it.
    pub live_templates_page: Option<live_templates_page::LiveTemplatesPage>,
    live_template_to_add: Option<live_templates::LiveTemplate>,
    /// What the Live Templates page's working copy can't apply (D-647).
    live_templates_problem: Rc<RefCell<Option<String>>>,
    component_jobs: components::Jobs,
    restart_asked: bool,
    chosen: Rc<RefCell<Vec<Chosen>>>,
    /// Active profiles' names, shown in the status bar.
    pub profiles: Vec<&'static str>,
    /// Language servers for open documents (D-076).
    analysis: Analysis,
    /// Syntax highlighting for open documents (D-077).
    syntax: Syntax,
    /// Search Everywhere (D-081).
    search: search::Search,
    /// Files with unsaved edits that changed on disk, waiting to be asked
    /// about, and the conflict dialog showing (D-126).
    conflicts: Vec<PathBuf>,
    conflict: Option<Conflict>,
    /// Changes on disk from other apps (D-117); started on the first
    /// frame, leaving out `excluded` folders.
    watch: Option<watch::Watch>,
    excluded: Vec<String>,
    /// Go to declaration, Back/Forward (D-082).
    nav: navigation::Navigation,
    /// The active editor and its text's version last frame (D-585).
    edit_seen: Option<(WidgetId, u64)>,
    /// How editors look, from the settings (D-589).
    look: EditorLook,
    /// The system's appearance the theme last followed (D-591).
    system_dark_seen: Option<bool>,
    /// The editors' font zoom in points (⌘-wheel, pinch, ⌥⇧. / ⌥⇧,) and
    /// the zoom last applied.
    font_zoom: Rc<std::cell::Cell<f32>>,
    zoom_applied: f32,
    /// Method separators were worked out for this many parses and
    /// documents (D-589).
    separators_seen: Option<(u64, usize)>,
    /// A go-to asked for this frame, sent after the frame's edits.
    pending_goto: Option<(oxide_lsp::Goto, WidgetId)>,
    /// The last ⌘-hover word asked about (editor, char).
    last_probe: Option<(WidgetId, usize)>,
    /// Hover docs and Quick Documentation (D-085).
    hover: hover::Hover,
    /// Parameter Info (D-090).
    params: params::ParamInfo,
    /// ⌥Enter's list (D-095).
    intentions: intentions::Intentions,
    /// ⌥Enter in this editor, asked after the frame's edits are sent.
    pending_actions: Option<WidgetId>,
    /// A refactoring's actions to ask for (D-597), sent with ⌥Enter's.
    pending_refactor: Option<(WidgetId, intentions::Refactoring)>,
    /// Languages' own intentions (D-505), and the ⌥Enter request being
    /// answered by the server and by them (D-506).
    intention_finders: Vec<language::IntentionContribution>,
    ctx_actions: Option<CtxActions>,
    native_found: (
        std::sync::mpsc::Sender<NativeFound>,
        std::sync::mpsc::Receiver<NativeFound>,
    ),
    /// In-place rename (D-097).
    rename: rename::Rename,
    /// ⇧F6 in this editor, asked after the frame's edits are sent.
    pending_rename: Option<WidgetId>,
    /// ⌥⌘L, asked after this frame's edits reach the server (D-124).
    pending_format: Option<WidgetId>,
    /// Find Usages' tool window (D-099).
    usages: usages::Usages,
    /// ⌥F7 asked for usages of this name: they go to the tool window.
    usages_for: Option<String>,
    /// Usage highlights (D-586): the editor, version and caret last
    /// looked at, and the editor and version the shown ones are for.
    usages_seen: Option<(WidgetId, u64, usize)>,
    usages_shown: Option<(WidgetId, u64)>,
    /// The Problems tool window (D-104).
    problems: problems::Problems,
    /// The Structure tool window and File Structure popup (D-218).
    structure: structure::Structure,
    /// Call Hierarchy (⌃⌥H, D-596).
    call_hierarchy: call_hierarchy::CallHierarchy,
    /// Imports added on the fly and for pasted code (D-601).
    auto_import: auto_import::AutoImport,
    /// Select Imports to Add, open (D-606): its editor and the offers.
    import_dialog: Option<(
        WidgetId,
        import_dialog::ImportDialog,
        Vec<auto_import::Offer>,
    )>,
    /// Change Signature (D-603, D-610): languages' engines, and its
    /// progress.
    signatures: Vec<language::SignatureContribution>,
    sig_flow: Option<SigFlow>,
    /// A run (or debug: true) asked about, to show the question for on
    /// the next frame.
    rerun_ask_name: Option<(String, bool)>,
    /// IntelliJ's "Process 'X' Is Running" question (D-642): its dialog,
    /// the choice, the configuration, and "Do not show this dialog in the
    /// future".
    rerun_ask: Option<RerunAsk>,
    /// Refactoring previews' tags, for the Find window's Do Refactor.
    next_refactor_tag: u64,
    /// Move (D-604, D-608): languages' movers; the target list (and the
    /// new file's name) open for a file's items; the moves under way.
    moves: Vec<language::MoveContribution>,
    /// Live templates (D-627): languages' and the user's, and ⌘J's popup.
    pub live_templates: live_templates::Engine,
    /// The dialog open (D-609), for its file; the preview being worked
    /// out.
    move_flow: Option<MoveFlow>,
    /// Moving files and folders from the Project tool window (D-612).
    files_flow: Option<FilesFlow>,
    /// Local History (D-219): revisions kept, each editor's saved text as
    /// last kept, and the revisions popup (a revision, and whether to
    /// revert to it rather than compare).
    history: history::History,
    history_seen: std::collections::HashMap<WidgetId, u64>,
    history_choices: status::Choices<(history::Revision, bool)>,
    /// An editor tab's context menu open (D-230, D-231): its overlay, the
    /// row chosen, its tab's file, and what each row id does.
    tab_menu: Option<OpenTabMenu>,
    /// The left split's share of the column (D-222; half at first,
    /// D-221), and the height it last set with the height it had to
    /// share: a drag sets a new share, a column resize keeps it.
    /// Each pair's second area's share of their place (D-222, D-394),
    /// and the size last set and the room it was set in.
    pair_fraction: [f32; 3],
    pair_set: [Option<(f32, f32)>; 3],
    /// Tool windows' header controls (D-241): the window's toggle, the
    /// controls' box and what each does; their clicks (control box, button).
    /// Each window's controls: its action, their group, what each does
    /// and each one's button (D-423).
    tool_controls: Vec<(Action, WidgetId, Vec<ControlKind>, Vec<WidgetId>)>,
    /// Tool windows' header tabs (D-451): the window and the bar; the
    /// selected tab is blue while the window has the focus.
    tool_tab_bars: Vec<(WidgetId, WidgetId)>,
    /// The focus they were last set for.
    tool_tabs_focus: Option<Option<WidgetId>>,
    control_clicks: Rc<RefCell<Vec<(usize, usize)>>>,
    /// A tool window's Options menu open: its overlay, the row chosen, the
    /// window, and what each row does.
    tool_menu: Option<OpenToolMenu>,
    /// The left stripe's divider before its second group, and the spacer
    /// before the bottom ones' buttons (where moved buttons go, D-241).
    /// Each stripe's divider (before its second group) and space (before
    /// its foot, the bottom windows'; D-394).
    stripe_marks: [(WidgetId, WidgetId); 2],
    /// Tool windows moved from where they start, by id (remembered).
    moved: std::collections::BTreeMap<String, Anchor>,
    /// The project tree's and the editor's context menus (D-244), the name
    /// being asked for, and a deletion being confirmed (its dialog, the
    /// choice, the file).
    ctx_menu: Option<OpenCtxMenu>,
    file_prompt: status::GoToLine,
    file_prompt_for: Option<FilePrompt>,
    delete_confirm: Option<DeleteConfirm>,
    /// Delete's confirmation for an agent session (its id, D-261).
    session_delete: Option<SessionDelete>,
    /// Rollback's confirmation for a chat's changes (D-264): its dialog,
    /// the button chosen, the chat, the file (`None`: all).
    rollback_confirm: Option<RollbackConfirm>,
    /// Accept's confirmation for a worktree's changes (D-267): its dialog,
    /// the button chosen, the files (new text or deleted), those left out.
    accept_confirm: Option<AcceptConfirm>,
    /// The project tree's cut or copied files (D-248, D-251), and whether
    /// they're cut.
    file_clipboard: Option<(Vec<PathBuf>, bool)>,
    /// A rename or move waiting for the language servers (D-248).
    file_move: Option<FileMove>,
    /// Tool windows whose header lies over their tree (D-223): the header
    /// and the tree; blurred edges or a hairline (the setting, D-227).
    panel_edges: Vec<(WidgetId, WidgetId)>,
    panel_edges_blur: bool,
    /// The Terminal tool window's sessions (D-129).
    terminal: terminal::Terminal,
    /// The Run tool window, and profiles' run markers with each editor's
    /// (for its text version) (D-142).
    run: run::Run,
    /// The project's Git repository (ADR 0007, D-152).
    git: git::Git,
    hunk_popup: git::HunkPopup,
    /// The Commit tool window (D-154), and the file icons it shows.
    commit: commit::Commit,
    file_icons: Rc<RefCell<Rc<Vec<language::FileIcon>>>>,
    /// Languages' comment syntax (D-251).
    comments: Vec<language::CommentContribution>,
    /// What types in pairs, by language (D-583).
    pairs: Vec<language::PairsContribution>,
    /// How statements end, by language (D-587).
    statements: Vec<language::StatementsContribution>,
    /// Code to preview colour schemes on (D-592).
    scheme_demos: Vec<language::SchemeDemo>,
    /// Files shown in an editor, most recent first (D-251): Recent Files.
    recent_files: Vec<PathBuf>,
    /// Bookmarked lines (D-251), by file.
    bookmarks: Vec<(PathBuf, usize)>,
    /// Editors given their bookmarks, and their text's version then: once
    /// the text changes, theirs (moved by the edit) are the ones.
    bookmarks_shown: std::collections::HashMap<WidgetId, u64>,
    /// Extend Selection's way back for Shrink (D-251): the editor, the
    /// selections it grew from, the one it made.
    extended: Option<(
        WidgetId,
        Vec<std::ops::Range<usize>>,
        std::ops::Range<usize>,
    )>,
    /// Recent Files' or Bookmarks' popup (D-251), and where each row goes.
    list_popup: Option<OpenList>,
    /// Whether the list showing is Recent Locations, and changed only
    /// (D-587).
    recent_locations_open: bool,
    recent_changed_only: bool,
    /// Paste from History's list, its texts and the editor (D-587).
    paste_popup: Option<(list_popup::ListPopup, Vec<String>, WidgetId)>,
    /// The Git tool window's Log (D-155), and whether it has asked for the
    /// log since it was built.
    git_log: log::Log,
    log_asked: bool,
    /// Editors showing blame, by the file they show; blame by file (each
    /// `HEAD` line's commit, the commits) (D-156).
    annotate: std::collections::HashMap<WidgetId, PathBuf>,
    blames: std::collections::HashMap<PathBuf, (Vec<usize>, Vec<oxide_git::Commit>)>,
    /// Bumped as blame lands (hints over declarations show authors, D-481).
    blame_gen: u64,
    /// Hints over declarations: usages and authors (D-481).
    code_vision: code_vision::CodeVision,
    /// The Branches popup (D-318), when open, and what it remembers.
    branches_popup: Option<branches::popup::BranchesPopup>,
    branch_memory: branches::model::Memory,
    /// The Branches popup's name dialog (D-319), and a question it asked:
    /// its dialog, answer, and what each button does.
    name_dialog: Option<branches::dialogs::NameDialog>,
    /// The commits popup (D-320) and what it lists.
    commits_popup: Option<(branches::commits::CommitsPopup, git::ListKind)>,
    branch_ask: Option<BranchAsk>,
    /// The branches popup and the new branch prompt (D-156).
    branch_prompt: status::GoToLine,
    /// Open diffs (D-153), and the ones waiting for their old text: (path,
    /// the revision it's from, the title for the old side).
    diffs: Vec<diff::DiffTab>,
    /// Open merges of conflicted files (D-308).
    merges: Vec<merge::MergeTab>,
    /// A conflict without lines to merge, being asked about (D-310): the
    /// file, the dialog, its answer, and what each button does.
    resolution: Option<Resolution>,
    diff_wanted: Vec<(PathBuf, Option<String>, String)>,
    run_markers: Vec<(Vec<&'static str>, profile::RunMarkers)>,
    /// What implements what, in the gutter (D-482).
    hierarchy: hierarchy::Hierarchy,
    /// The intention bulb on the caret's line (D-508).
    bulb: bulb::Bulb,
    /// Each editor's run icons, and what its gutter shows was made from:
    /// the run markers' key and the hierarchy's generation.
    run_gutter: std::collections::HashMap<WidgetId, Vec<(usize, oxide_render::Icon)>>,
    gutter_keys: std::collections::HashMap<WidgetId, GutterKey>,
    /// Clicks on hierarchy markers: (editor, line, the icon's rect).
    /// (editor, line, which of the line's hierarchy markers, its rect).
    hierarchy_clicks: Vec<(WidgetId, usize, usize, oxide_render::Rect)>,
    /// Where a hierarchy click's chooser goes, while the server answers.
    hierarchy_anchor: oxide_render::Rect,
    /// The debugger (ADR 0009, D-167): breakpoints, the session, the Debug
    /// window; languages' adapters.
    debug: debug::Debug,
    /// The Build tool window (D-252).
    build: build::Build,
    /// Builds (D-614): the one under way, and the active profiles' project
    /// builds; their commands for Run Anything (D-618).
    builder: builds::Builder,
    project_builds: Vec<profile::ProjectBuild>,
    run_anything: Vec<profile::RunAnything>,
    /// Profiles' configurations for a file's or folder's tests (D-621).
    tests_in: Vec<profile::TestsIn>,
    /// The Build window was shown for the build under way.
    build_shown: bool,
    /// Configurations waiting on their steps before launch (D-615).
    launching: Vec<Launching>,
    launch_seq: u64,
    /// A launch whose settings page shows first (D-637: "Show the
    /// run/debug configuration settings before start"): the
    /// configuration, whether it's debugged, and whether Edit
    /// Configurations is still to open.
    launch_editing: Option<(String, bool)>,
    launch_edit_open: bool,
    /// Coding agents (ADR 0014, D-260).
    agents: agents::Agents,
    /// The Notifications tool window (D-326).
    notifications: notifications::Notifications,
    /// Profiles' environment for the agents (D-267).
    agent_env: Vec<(String, String)>,
    /// Active profiles' gutter checkboxes and status bar choices (D-602).
    gutter_toggles: Vec<profile::GutterToggles>,
    status_choices: Vec<profile::StatusChoice>,
    /// Each editor's checkboxes: (text version, settings generation),
    /// and (line, item, on, which contribution).
    toggle_marks: std::collections::HashMap<WidgetId, ToggleMarks>,
    /// The status bar choice open: its popup (value chosen) and which.
    choice_popup: status::Choices<String>,
    choice_open: Option<usize>,
    /// Bumped each time settings are applied.
    settings_gen: u64,
    debug_adapters: Vec<language::DebugAdapter>,
    /// Run configurations (ADR 0010, D-170): the list, the title bar's run
    /// widget and its clicks, and the popups (its dropdown, a ▶'s menu,
    /// Run…/Debug…).
    run_configs: run_configs::RunConfigs,
    run_widget: WidgetId,
    /// The title bar's gear (D-327), its click, and its open menu.
    gear: WidgetId,
    gear_clicked: Rc<std::cell::Cell<Option<oxide_render::Rect>>>,
    gear_menu: Option<(WidgetId, Rc<std::cell::Cell<Option<usize>>>)>,
    /// The title bar's branch (D-257), and where it was clicked.
    branch_widget: WidgetId,
    branch_clicked: Rc<std::cell::Cell<Option<branch_widget::Click>>>,
    /// Switching profiles live (D-345): the title bar's picker, its
    /// choice, and what the switch needs.
    profile_picker: WidgetId,
    profile_asked: Rc<std::cell::Cell<Option<usize>>>,
    profile_state: profiles::State,
    run_clicks: Rc<RefCell<Vec<run_widget::Click>>>,

    run_menu: status::Choices<run_widget::Choice>,
    /// Run Anything (⌃⌃, D-618): its popup, and the command lines run
    /// from it, latest first.
    anything: status::Choices<Anything>,
    anything_recent: Vec<String>,
    /// What Run Anything's rows were last made for (D-639: completions
    /// follow what's typed).
    anything_typed: String,
    /// The recent projects Run Anything lists, read when it opens.
    anything_projects: Vec<std::path::PathBuf>,
    run_dialog: run_configs_dialog::RunConfigsDialog,
    /// The debugger's hover asked about (editor, word, its rect), and the
    /// stopped file's inline values with what they were computed from
    /// (D-179).
    debug_hover: Option<(WidgetId, std::ops::Range<usize>, oxide_render::Rect)>,
    /// The breakpoint popup and the Breakpoints dialog (D-180).
    bp_ui: debug_breakpoints::BreakpointsUi,
    inline_key: Option<(WidgetId, u64, u64)>,
    inline_values: Vec<(usize, String)>,
    /// Detecting the project's configurations (D-175): the worker's answer,
    /// whether it has run since the project opened, and what it found last
    /// (to tell an edited one).
    run_detect: Option<std::sync::mpsc::Receiver<Vec<run_configs::RunConfiguration>>>,
    run_detect_started: bool,
    run_detected: Vec<run_configs::RunConfiguration>,
    markers: std::collections::HashMap<WidgetId, (u64, Vec<profile::RunMarker>)>,
    /// Each editor's live preview markers (D-333), beside its run markers.
    preview_markers: std::collections::HashMap<WidgetId, Vec<live_preview::PreviewMarker>>,
    /// The Preview tool window (D-352): the live preview sent from the
    /// gutter's ▶.
    preview_panel: preview_panel::PreviewPanel,
    /// Files' runnables and live preview markers, found on a worker
    /// (D-205; every file since D-358, so opening one never waits on its
    /// grammar's queries): the latest for each editor with the text
    /// version it's for; the scans running.
    runnables: std::collections::HashMap<
        WidgetId,
        (
            u64,
            Vec<language::Runnable>,
            Vec<live_preview::PreviewMarker>,
        ),
    >,
    runnable_scans: std::collections::HashSet<WidgetId>,
    /// The test results and editors failed lines were last marked for
    /// (D-622).
    failed_lines_for: (u64, Vec<WidgetId>),
    /// Each editor's failed-line marks by their message (D-631), for
    /// their quick fixes; and the fixes in the ⌥⏎ list now.
    failed_marks: std::collections::HashMap<WidgetId, Vec<(String, run::FailedLine)>>,
    /// The ⌥⏎ and Surround With lists' own rows by their tags: a failed
    /// line's quick fixes (D-631), live templates (D-646).
    ctx_commands: Vec<CtxCommand>,
    /// The next diff of texts is titled by its path alone (D-623).
    diff_tab_as_path: bool,
    /// Collapsed folds per file, remembered (D-214), and each open
    /// editor's fold generation as last seen.
    fold_memory: std::collections::HashMap<PathBuf, Vec<(usize, usize)>>,
    fold_seen: std::collections::HashMap<WidgetId, u64>,
    /// Find in Files' preview, being parsed on a worker: its file (D-208).
    preview_parse: Option<(PathBuf, std::sync::mpsc::Receiver<oxide_syntax::SyntaxDoc>)>,
    /// A Find window search running again (D-236): its query's text, the
    /// search, and its results when the worker's done.
    find_rerun: Option<FindRerun>,
    runnables_found: (
        std::sync::mpsc::Sender<FoundRunnables>,
        std::sync::mpsc::Receiver<FoundRunnables>,
    ),
    /// The find bar (D-115).
    find: find::Find,
    /// Find in Files (D-116).
    find_in_files: find_in_files::FindInFiles,
    /// The project's trigram index, for Find in Files (ADR 0012).
    index: Option<oxide_index::IndexService>,
    /// Remember open tabs and the tool-window layout (D-105). Off for
    /// headless snapshots unless `OXIDE_STATE_DIR` points elsewhere.
    pub persist: bool,
    /// Editors show a minimap (D-147).
    minimap: bool,
    /// Settings (ADR 0008, D-160), the version last applied, the global
    /// file's watcher and whether it fired.
    pub settings: settings::Settings,
    settings_seen: u64,
    settings_watch: Option<notify::RecommendedWatcher>,
    settings_changed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The theme in use (D-339; empty until the first is applied), and
    /// whether a file in the themes folder changed.
    theme_name: String,
    themes_changed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    settings_dialog: settings_dialog::SettingsDialog,
    /// The Documentation window (D-431), the docs it and agents read, and
    /// what they're made from.
    docs_window: docs::DocsWindow,
    docs: Rc<docs::Docs>,
    doc_pages: Vec<docs::DocPage>,
    doc_actions: Vec<(Action, String, Option<String>)>,
    /// What the docs were last built for (the actions' count and the
    /// keymap's overrides), to build them again when it changes.
    docs_built: Option<(usize, usize, serde_json::Value)>,
    doc_pages_version: usize,
    /// Built again while the window was open: it shows them next frame.
    docs_fresh: bool,
    /// Alert sounds for events (D-377).
    sounds: sounds::Sounds,
    /// Plugins' inspections and actions (D-380), and their runner.
    extensions: std::sync::Arc<extensions::Extensions>,
    runner: extensions::Runner,
    /// The keymap before overrides, the actions it can show, the overrides
    /// applied to the window's keymap, and the Keymap page while it shows
    /// (D-162).
    keymap_data: Option<keymap_page::KeymapData>,
    keymap_applied: Option<std::collections::BTreeMap<String, Vec<String>>>,
    keymap_page: Option<keymap_page::KeymapPage>,
    /// Language servers as contributed, and how settings configure them.
    base_servers: Vec<LanguageServer>,
    server_configs: Vec<language::ServerConfig>,
    /// Settings applied: breadcrumbs shown, Git status colours and change
    /// markers, and whether the fetch on opening ran.
    show_crumbs: bool,
    git_colors: bool,
    git_markers: bool,
    fetched_on_start: bool,
    /// A message for the status bar (e.g. nothing to go to), until the
    /// next action.
    notice: Option<String>,
}

fn column(grow: bool) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_grow: if grow { 1.0 } else { 0.0 },
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..Default::default()
    }
}

/// A tool window's header (its title row).
const PANEL_HEADER: f32 = 30.0;
/// The blur at a tool window's foot while there's more below (D-223).
const PANEL_FOOT: f32 = 28.0;

/// A tool window's blurred header and foot (D-223, D-224): kit-spike's header
/// blur (D-138, D-139) over the islands' colour.
fn panel_blur() -> (f32, theme::Paint, theme::Paint) {
    (
        16.0,
        theme::Paint::Faded(theme::BG, 0.6),
        theme::Paint::Faded(theme::BG, 0.25),
    )
}

/// A tool window's header over its tree (D-223, D-227): blurred, with the
/// tree's foot blurred too, or opaque with a hairline under it once the
/// rows are scrolled.
fn set_panel_edges(tree: &mut WidgetTree, header: WidgetId, body: WidgetId, blur: bool) {
    if let Some(p) = tree.get_mut_quiet::<Panel>(header) {
        if blur {
            p.backdrop = Some(panel_blur());
            p.background = None;
        } else {
            p.backdrop = None;
            p.background = Some(theme::PANEL.into());
            // Over the rows' text too.
            p.layer = true;
        }
    }
    if let Some(view) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(body) {
        view.set_top_hairline(!blur);
        if blur {
            let (radius, tint, overlay) = panel_blur();
            view.set_foot(PANEL_FOOT, radius, tint, overlay);
        } else {
            view.clear_foot();
        }
    }
}

/// The trees a tool window's header goes over (D-223, D-549): its body if
/// that's a tree, else the trees the body holds, if every child it shows
/// is one (children hidden when it's built, as Structure's note and the
/// Project window's other views, don't count).
fn edge_trees(tree: &mut WidgetTree, body: WidgetId) -> Vec<WidgetId> {
    let is_tree =
        |tree: &mut WidgetTree, id| tree.get_mut_quiet::<oxide_ui::tree::TreeView>(id).is_some();
    if is_tree(tree, body) {
        return vec![body];
    }
    let children = tree.children(body).to_vec();
    let mut trees = Vec::new();
    let mut shown_all_trees = true;
    for c in children {
        if is_tree(tree, c) {
            trees.push(c);
        } else if !tree.is_hidden(c) {
            shown_all_trees = false;
        }
    }
    if shown_all_trees { trees } else { Vec::new() }
}

/// An overlay along a tool window's top edge, full width.
fn top_overlay() -> oxide_ui::kit::taffy::Rect<LengthPercentageAuto> {
    let zero = LengthPercentageAuto::length(0.0);
    oxide_ui::kit::taffy::Rect {
        left: zero,
        right: zero,
        top: zero,
        bottom: LengthPercentageAuto::auto(),
    }
}

/// The left split's height before the column's laid out (then it's half
/// the column, D-221).
const LEFT_SPLIT_SIZE: f32 = 320.0;
/// The smallest an editor group's island drags to in a split (D-340).
const GROUP_MIN: f32 = 120.0;

/// The status bar's height, under the islands: RustRover's 25 px plus a pixel above and below (D-149), thinner
/// than the side rails (D-148, Chris's choice; supersedes D-133 for the
/// bottom edge).
const STATUS_BAR: f32 = 27.0;

/// A tool window stripe (D-188, IntelliJ's sizes; supersedes D-133's
/// 40 px rails): a column of buttons as wide as one, from the header down
/// (`top` cancels the islands' inset from the header), then half the
/// islands' gap before them, as IntelliJ's islands are inset by half their
/// border. 37 + 3 = 40 px by default; 32 + 2 = 34 compact.
fn stripe_style(right: bool, top: f32) -> Style {
    let m = theme::metrics();
    let half = LengthPercentage::length(m.island_gap / 2.0);
    let zero = LengthPercentage::length(0.0);
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        padding: oxide_ui::kit::taffy::Rect {
            left: if right { half } else { zero },
            right: if right { zero } else { half },
            top: zero,
            bottom: zero,
        },
        margin: oxide_ui::kit::taffy::Rect {
            left: LengthPercentageAuto::length(0.0),
            right: LengthPercentageAuto::length(0.0),
            top: LengthPercentageAuto::length(-top),
            bottom: LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::length(m.stripe_button.0 + m.island_gap / 2.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

/// The workbench's own actions, keys and titles: those that need no
/// workbench (its tool windows', plugins' and profiles' come with it), for
/// [`Workbench::install`] and for the documentation's keys without a window
/// (`oxide mcp`, D-431).
/// A Run Anything row (D-618).
#[derive(Clone, Debug, PartialEq)]
enum Anything {
    /// A configuration, by name.
    Configuration(String),
    /// A command line (a tool's suggestion, or one run before).
    Command(String),
    /// What's typed.
    Typed,
    /// A recent project, to open (D-639: IntelliJ's
    /// `RunAnythingRecentProjectProvider`).
    Project(std::path::PathBuf),
}

/// The "Process 'X' Is Running" question while it's open (D-642).
struct RerunAsk {
    overlay: WidgetId,
    choice: Rc<std::cell::Cell<Option<usize>>>,
    name: String,
    debug: bool,
    dont_ask: Rc<std::cell::Cell<bool>>,
}

/// A configuration launching after its steps (D-615).
struct Launching {
    id: u64,
    name: String,
    debug: bool,
    steps: std::collections::VecDeque<run_configs::BeforeLaunch>,
    waiting: Option<LaunchWait>,
    /// The title bar's configuration once it's launched: itself, or the
    /// compound it's in (D-617), or the configuration it's a step of.
    select: String,
    /// The configurations whose launch led here, itself last (D-637): a
    /// step that would launch one of them again is a cycle, skipped.
    chain: Vec<String>,
    /// The launch this one is a step of (D-637), which waits for it and
    /// fails with it.
    parent: Option<u64>,
}

/// What a launch waits for: a build it started, or runs to end (other
/// configurations as steps, launched after their own steps, or an
/// external command), each with exit code 0 (D-637).
enum LaunchWait {
    Build,
    Runs(Vec<String>),
}

pub fn install_builtin(keymap: &mut Keymap, registry: &mut ActionRegistry) {
    for (keys, action, title) in [
        ("cmd+w", CLOSE_TAB, "Close Tab"),
        ("cmd+t", terminal::NEW_SESSION, "New Terminal Session"),
        ("ctrl+r", run::RUN, "Run"),
        (
            "ctrl+shift+r",
            run::RUN_CONTEXT,
            "Run Context Configuration",
        ),
        ("cmd+f2", run::STOP, "Stop"),
        ("cmd+f9", builds::BUILD_PROJECT, "Build Project"),
        ("ctrl+alt+r", run::CHOOSE_RUN, "Run…"),
        ("ctrl+alt+d", run::CHOOSE_DEBUG, "Debug…"),
        (
            "shift+escape",
            HIDE_ACTIVE_TOOL_WINDOW,
            "Hide Active Tool Window",
        ),
        ("ctrl+d", debug::DEBUG, "Debug"),
        (
            "ctrl+shift+d",
            debug::DEBUG_CONTEXT,
            "Debug Context Configuration",
        ),
        ("alt+cmd+r", debug::RESUME, "Resume Program"),
        // A diff's own first (D-297): F7 steps into code elsewhere.
        ("f7", DIFF_NEXT, "Next Difference"),
        ("shift+f7", DIFF_PREV, "Previous Difference"),
        ("f8", debug::STEP_OVER, "Step Over"),
        ("f7", debug::STEP_INTO, "Step Into"),
        ("shift+f8", debug::STEP_OUT, "Step Out"),
        ("cmd+f8", debug::TOGGLE_BREAKPOINT, "Toggle Line Breakpoint"),
        ("alt+f8", debug::EVALUATE, "Evaluate Expression…"),
        ("alt+f9", debug::RUN_TO_CURSOR, "Run to Cursor"),
        ("cmd+shift+f8", debug::VIEW_BREAKPOINTS, "View Breakpoints…"),
        ("f2", debug::SET_VALUE, "Set Value…"),
        ("cmd+l", GOTO_LINE, "Line/Column…"),
        (
            "cmd+enter",
            find_in_files::OPEN_IN_FIND_WINDOW,
            "Open in Find Window",
        ),
        ("cmd+,", SETTINGS, "Settings…"),
        ("cmd+shift+k", GIT_PUSH, "Push…"),
        ("cmd+k", GIT_COMMIT, "Commit…"),
        ("ctrl+right", NEXT_TAB, "Select Next Tab"),
        ("cmd+shift+]", NEXT_TAB, "Select Next Tab"),
        ("ctrl+left", PREVIOUS_TAB, "Select Previous Tab"),
        ("cmd+shift+[", PREVIOUS_TAB, "Select Previous Tab"),
        (
            "cmd+shift+f12",
            HIDE_ALL_TOOL_WINDOWS,
            "Hide All Tool Windows",
        ),
    ] {
        keymap.bind(keys, action.clone());
        if registry.title(&action).is_none() {
            registry.register_owned(action, title.to_string());
        }
    }
    for (action, title) in [
        (TOGGLE_MINIMAP, "Minimap"),
        (TOGGLE_COMPACT, "Compact Mode"),
        (debug::PAUSE, "Pause Program"),
        (debug::RELOAD_CLASSES, "Reload Changed Classes"),
        (run::EDIT_CONFIGS, "Edit Configurations…"),
        (builds::BUILD_CONFIGURATION, "Build Selected Configuration"),
        (builds::BUILD_AGAIN, "Build Again"),
        (builds::STOP_BUILD, "Stop Build"),
        (GIT_SHOW_DIFF, "Show Diff"),
        (GIT_FETCH, "Fetch"),
        (GIT_PULL, "Pull"),
        (GIT_ANNOTATE, "Annotate with Git Blame"),
        (GIT_RESOLVE, "Resolve Conflicts…"),
        (GIT_BRANCHES, "Branches…"),
        (GIT_INIT, "Create Git Repository…"),
        (LOCAL_HISTORY, "Show History"),
        (SELECT_OPENED_FILE, "Select Opened File"),
        (PROJECT_NEW, "New…"),
        (GIT_SHOW_CONSOLE, "Show Git Console"),
        (GIT_SHOW_WORKTREES, "Show Git Worktrees"),
        (LOCAL_HISTORY_REVERT, "Revert to Revision…"),
        (OPEN_PROJECT, "Open…"),
        (NEW_PROJECT, "New Project…"),
        (CLONE_REPOSITORY, "Clone Repository…"),
        (CLOSE_PROJECT, "Close Project"),
        (SHOW_WELCOME, "Welcome Screen"),
        (agents::NEW_SESSION, "New Agent Session"),
        (agents::ADD_TO_CHAT, "Add to Agent Chat"),
        (DOCUMENTATION, "OxIDE Documentation"),
    ] {
        if registry.title(&action).is_none() {
            registry.register_owned(action, title.to_string());
        }
    }
}

impl Workbench {
    /// Build the frame as `tree`'s root, with these tool windows.
    pub fn build(
        tree: &mut WidgetTree,
        root_dir: PathBuf,
        tool_windows: Vec<ToolWindow>,
        highlighter_for: HighlighterFor,
    ) -> Self {
        let root_dir_for_search = root_dir.clone();
        // The shell (D-108): dark, with the editor groups and tool windows
        // as rounded islands on it.
        let root = tree.add(Panel::new(column(false)).background(theme::SHELL));
        tree.set_root(root);
        // Under the transparent title bar (D-111): the project's name,
        // centred, as tall as the title bar (0 until the window says).
        let title_row = tree.add_child(
            root,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                justify_content: oxide_ui::kit::taffy::JustifyContent::CENTER,
                flex_shrink: 0.0,
                // The run widget's absolute frame is the title bar's.
                position: oxide_ui::kit::taffy::Position::Relative,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(0.0),
                },
                ..Default::default()
            })
            .clipping()
            .labeled("Title"),
        );
        let project_name = root_dir.file_name().map_or_else(
            || root_dir.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        // The left group (D-560): the project (D-568), the Git branch
        // (D-257), then the project's profiles (D-345), past the window's
        // controls.
        let left_group = tree.add_child(
            title_row,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(2.0),
                    height: LengthPercentage::length(0.0),
                },
                position: oxide_ui::kit::taffy::Position::Absolute,
                inset: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(oxide_ui::title_bar_leading_inset() - 4.0),
                    right: LengthPercentageAuto::auto(),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .pass_through(),
        );
        let project_clicked: Rc<std::cell::Cell<Option<oxide_render::Rect>>> = Rc::default();
        let project_widget = tree.add_child(
            left_group,
            project_widget::ProjectWidget::new(project_name, project_clicked.clone()),
        );
        let branch_clicked: Rc<std::cell::Cell<Option<branch_widget::Click>>> = Rc::default();
        let branch_widget = tree.add_child(
            left_group,
            branch_widget::BranchWidget::new(branch_clicked.clone()),
        );
        let profile_asked: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let profile_picker = {
            let asked = profile_asked.clone();
            tree.add_child(
                left_group,
                oxide_ui::kit::widgets::PopUpButton::new(Vec::new(), 0)
                    .flat()
                    .chevron()
                    .on_change(move |_, i| asked.set(Some(i))),
            )
        };
        tree.set_hidden(profile_picker, true);
        // The run widget, right-aligned in the title bar (ADR 0010).
        let run_clicks: Rc<RefCell<Vec<run_widget::Click>>> = Rc::default();
        let run_widget = tree.add_child(title_row, run_widget::RunWidget::new(run_clicks.clone()));
        // The gear, at the title bar's right end (D-327).
        let gear_clicked: Rc<std::cell::Cell<Option<oxide_render::Rect>>> = Rc::default();
        let gear = tree.add_child(title_row, gear::Gear::new(gear_clicked.clone()));
        let main = tree.add_child(
            root,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(0.0),
                    right: LengthPercentage::length(0.0),
                    top: LengthPercentage::length(theme::metrics().island_gap),
                    bottom: LengthPercentage::length(0.0),
                },
                ..column(true)
            }),
        );
        let left_stripe = tree.add_child(
            main,
            Panel::new(stripe_style(false, 0.0)).background(theme::SHELL),
        );
        // left | (center: editor / bottom) | right
        let decks: Vec<WidgetId> = (0..AREAS)
            .map(|_| {
                tree.add(
                    Panel::new(column(true))
                        .background(theme::PANEL)
                        .island(theme::metrics().island_radius, theme::SHELL),
                )
            })
            .collect();
        let editors = EditorArea::new(tree);
        // The groups: one, or splits of them nested either way, islands
        // with the shell between (D-340).
        let groups_box = tree.add(Panel::new(column(true)));
        tree.append(groups_box, editors.container);
        // (left | editors | right) over bottom, between the stripes: the
        // bottom tool windows span every column and push them all up, as
        // in IntelliJ's new UI (D-128).
        // The right column: the right tool windows over the right split
        // ones (D-394), as the left column.
        let right_column = tree.add(Panel::new(column(true)));
        let right_split = split(
            tree,
            right_column,
            decks[2],
            decks[4],
            SplitOptions {
                gap: Some(theme::metrics().island_gap),
                ..SplitOptions::new(Axis::Vertical, Side::Trailing, LEFT_SPLIT_SIZE)
            },
        );
        let inner = split(
            tree,
            main,
            groups_box,
            right_column,
            SplitOptions {
                gap: Some(theme::metrics().island_gap),
                ..SplitOptions::new(Axis::Horizontal, Side::Trailing, 300.0)
            },
        );
        // `split` attached each to `main`; re-parent them as they nest.
        tree.detach(inner);
        // The left column: the left tool windows over the left split ones
        // (D-220), either alone filling it.
        let left_column = tree.add(Panel::new(column(true)));
        let left_split = split(
            tree,
            left_column,
            decks[0],
            decks[3],
            SplitOptions {
                gap: Some(theme::metrics().island_gap),
                ..SplitOptions::new(Axis::Vertical, Side::Trailing, LEFT_SPLIT_SIZE)
            },
        );
        let outer = split(
            tree,
            main,
            left_column,
            inner,
            SplitOptions {
                gap: Some(theme::metrics().island_gap),
                ..SplitOptions::new(Axis::Horizontal, Side::Leading, 260.0)
            },
        );
        tree.detach(outer);
        // The bottom row: the bottom tool windows beside the bottom right
        // ones (D-394), either alone filling it.
        let bottom_row = tree.add(Panel::new(column(true)));
        let bottom_split = split(
            tree,
            bottom_row,
            decks[1],
            decks[5],
            SplitOptions {
                gap: Some(theme::metrics().island_gap),
                ..SplitOptions::new(Axis::Horizontal, Side::Trailing, 400.0)
            },
        );
        let bottom = split(
            tree,
            main,
            outer,
            bottom_row,
            SplitOptions {
                min: 60.0,
                gap: Some(theme::metrics().island_gap),
                ..SplitOptions::new(Axis::Vertical, Side::Trailing, 220.0)
            },
        );
        let right_stripe = tree.add_child(
            main,
            Panel::new(stripe_style(true, 0.0)).background(theme::SHELL),
        );
        let splits = [outer, bottom, inner, left_split, right_split, bottom_split];

        // Status bar.
        let status = tree.add_child(
            root,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(STATUS_BAR),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(12.0),
                    right: LengthPercentage::length(12.0),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(0.0),
                },
                ..Default::default()
            })
            .background(theme::SHELL)
            .labeled("Status bar"),
        );
        // Breadcrumbs (D-143); messages replace them while they show.
        let crumb_clicks: Rc<RefCell<Vec<usize>>> = Rc::default();
        let crumbs = tree.add_child(status, breadcrumbs::Breadcrumbs::new(crumb_clicks.clone()));
        let status_left = tree.add_child(
            status,
            Label::new("")
                .color(theme::TEXT_MUTED)
                .size(12.0)
                .with_style(Style {
                    flex_grow: 1.0,
                    ..Default::default()
                }),
        );
        let background = background::Background::new(tree, status);
        let services = services::Services::new(tree, status);
        let status_clicks: Rc<RefCell<Vec<status::Button>>> = Rc::default();
        let status_right = tree.add_child(status, status::Segments::new(status_clicks.clone()));

        let mut areas: [Area; AREAS] = [0, 1, 2, 3, 4, 5].map(|i| Area {
            split: splits[i],
            deck: decks[i],
            windows: Vec::new(),
            shown: None,
        });
        let handle = WorkbenchHandle::default();
        // The workbench's own tool windows, after the contributed ones.
        let usages = usages::Usages::default();
        let problems = problems::Problems::default();
        let mut tool_windows = tool_windows;
        let file_icons: Rc<RefCell<Rc<Vec<language::FileIcon>>>> = Rc::default();
        let icon_for: Rc<dyn Fn(&str) -> oxide_render::Icon> = {
            let icons = file_icons.clone();
            Rc::new(move |name: &str| language::icon_for_name(&icons.borrow(), name))
        };
        tool_windows.push(problems.tool_window(icon_for.clone()));
        let structure = structure::Structure::default();
        tool_windows.push(structure.tool_window());
        let call_hierarchy = call_hierarchy::CallHierarchy::default();
        tool_windows.push(call_hierarchy.tool_window());
        tool_windows.push(usages.tool_window());
        let terminal = terminal::Terminal::default();
        tool_windows.push(terminal.tool_window());
        let mut run = run::Run::default();
        // Failures' places in the project (D-631).
        run.project = root_dir.clone();
        let git = git::Git::new(&root_dir);
        tool_windows.push(run.tool_window());
        let debug = debug::Debug::default();
        tool_windows.push(debug.tool_window());
        // Build (D-252): profiles' syncs and builds, at the bottom.
        let mut build = build::Build::default();
        build.icon_for = Some(icon_for.clone());
        tool_windows.push(build.tool_window());
        // Coding agents (ADR 0014): their window on the right; the agents
        // themselves come later (`set_agents`).
        let agents = agents::Agents::new(root_dir.clone(), Vec::new(), None);
        tool_windows.push(agents.tool_window());
        // Live previews (D-352): at the right, sent from the gutter's ▶;
        // offered while a profile has some.
        let preview_panel = preview_panel::PreviewPanel::new(tree);
        {
            let root = preview_panel.root;
            tool_windows.push(ToolWindow {
                controls: Controls::default(),
                id: preview_panel::ID.into(),
                title: "Preview".into(),
                anchor: Anchor::Right,
                icon: Some(oxide_ui::icons::preview().clone()),
                stripe_label: "Pv".into(),
                keys: None,
                open: false,
                title_widget: None,
                title_accessory: None,
                content: Box::new(move |_, _| root),
            });
        }
        // Commit, after Project on the left, in a repository (D-154).
        let commit = commit::Commit::new();
        let git_log = log::Log::new();
        // Always there, offering Create Git Repository… until there's one
        // (D-158).
        {
            let at = tool_windows.len().min(1);
            tool_windows.insert(at, commit.tool_window(root_dir.clone(), icon_for.clone()));
            // The Git tool window's Log, at the bottom (D-155).
            tool_windows.push(git_log.tool_window(root_dir.clone(), icon_for));
        }
        // Notifications, first on the right stripe (D-326, OpenIDEA's
        // order 0); only the right's order changes.
        let notifications = notifications::Notifications::default();
        tool_windows.insert(0, notifications.tool_window());
        let mut registered = Vec::new();
        let stripe_clicked: Rc<std::cell::Cell<bool>> = Rc::default();
        let stripe_drags: stripe::Drags = Rc::default();
        // Each stripe's groups (D-394): first, second, foot.
        let mut groups: [[Vec<WidgetId>; 3]; 2] = Default::default();
        let mut panel_edges = Vec::new();
        let mut tool_controls = Vec::new();
        let mut tool_tab_bars: Vec<(WidgetId, WidgetId)> = Vec::new();
        let control_clicks: Rc<RefCell<Vec<(usize, usize)>>> = Rc::default();
        let mut to_open = Vec::new();
        for tw in tool_windows {
            let action = tw.action();
            let a = tw.anchor.index();
            let button = StripeButton::new(&tw.stripe_label, &tw.title, action.clone())
                .right(tw.anchor.side() == 1)
                .icon(tw.icon.clone())
                .keys(tw.keys.as_deref())
                .on_click(stripe_clicked.clone())
                .on_drag(stripe_drags.clone());
            let button = tree.add(button);
            groups[tw.anchor.side()][tw.anchor.group()].push(button);
            // Header (title) over the content, as IntelliJ's tool windows.
            let content = tree.add_child(
                areas[a].deck,
                Panel::new(column(true)).labeled(tw.title.clone()),
            );
            // Dragged by its header to another place (D-395).
            let drags = stripe_drags.clone();
            let header_action = action.clone();
            let header = tree.add_child(
                content,
                Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::CENTER,
                    flex_shrink: 0.0,
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::length(PANEL_HEADER),
                    },
                    padding: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentage::length(12.0),
                        right: LengthPercentage::length(12.0),
                        top: LengthPercentage::length(0.0),
                        bottom: LengthPercentage::length(0.0),
                    },
                    ..Default::default()
                })
                .on_drag(move |d| {
                    let (pos, drop) = match d {
                        oxide_ui::kit::widgets::PanelDrag::Move(p) => (p, false),
                        oxide_ui::kit::widgets::PanelDrag::Drop(p) => (p, true),
                    };
                    drags.borrow_mut().push(stripe::StripeDrag::Header(
                        header_action.clone(),
                        pos,
                        drop,
                    ));
                }),
            );
            match tw.title_widget {
                // The window's own title (a choice of views, D-423).
                Some(title) => {
                    let t = title(tree, &handle);
                    tree.append(header, t);
                }
                None => {
                    tree.add_child(
                        header,
                        // Bold, as Chris asked (D-189).
                        Label::new(tw.title.clone())
                            .size(13.0)
                            .bold()
                            .color(theme::UI_TEXT),
                    );
                }
            }
            if let Some(accessory) = tw.title_accessory {
                let a = accessory(tree, &handle);
                // Its tabs (D-451), blue while the window has the focus.
                let mut stack = vec![a];
                while let Some(id) = stack.pop() {
                    if tree
                        .get_mut_quiet::<oxide_ui::kit::widgets::TabBar>(id)
                        .is_some()
                    {
                        tool_tab_bars.push((content, id));
                    }
                    stack.extend(tree.children(id).iter().copied());
                }
                let holder = tree.add_child(
                    header,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::CENTER,
                        flex_grow: 1.0,
                        // Gives up its room before the controls (D-423).
                        flex_shrink: 1000.0,
                        min_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::auto(),
                        },
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::auto(),
                            height: Dimension::percent(1.0),
                        },
                        margin: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentageAuto::length(8.0),
                            right: LengthPercentageAuto::length(0.0),
                            top: LengthPercentageAuto::length(0.0),
                            bottom: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                tree.append(holder, a);
            }
            // Its controls, right in the header, shown on hover (D-241).
            {
                let mut kinds: Vec<ControlKind> = Vec::new();
                let mut buttons: Vec<(oxide_render::Icon, String)> = Vec::new();
                for c in &tw.controls.custom {
                    kinds.push(ControlKind::Custom(c.action.clone()));
                    buttons.push((c.icon.clone(), c.title.clone()));
                }
                if tw.controls.options {
                    kinds.push(ControlKind::Options);
                    buttons.push((oxide_ui::icons::more_vertical().clone(), "Options".into()));
                }
                if tw.controls.hide {
                    kinds.push(ControlKind::Hide);
                    buttons.push((oxide_ui::icons::hide().clone(), "Hide  ⇧⎋".into()));
                }
                if !kinds.is_empty() {
                    // A weighted row taking what the header leaves (D-423):
                    // it gives up room only once an accessory has none
                    // left (the accessory shrinks 1000 times as hard),
                    // then drops controls, the least needed first.
                    let wrap = tree.add_child(
                        header,
                        oxide_ui::kit::widgets::Fade::new(Style {
                            flex_shrink: 1.0,
                            align_items: AlignItems::CENTER,
                            justify_content: oxide_ui::kit::taffy::JustifyContent::FLEX_END,
                            gap: oxide_ui::kit::taffy::Size {
                                width: LengthPercentage::length(2.0),
                                height: LengthPercentage::length(0.0),
                            },
                            min_size: oxide_ui::kit::taffy::Size {
                                width: LengthPercentageAuto::length(0.0),
                                height: LengthPercentageAuto::auto(),
                            },
                            overflow: oxide_ui::kit::taffy::Point {
                                x: oxide_ui::kit::taffy::Overflow::Hidden,
                                y: oxide_ui::kit::taffy::Overflow::Visible,
                            },
                            margin: oxide_ui::kit::taffy::Rect {
                                left: LengthPercentageAuto::auto(),
                                right: LengthPercentageAuto::length(-6.0),
                                top: LengthPercentageAuto::length(0.0),
                                bottom: LengthPercentageAuto::length(0.0),
                            },
                            ..Default::default()
                        })
                        .hidden()
                        .drops_by_weight()
                        .labeled("Controls"),
                    );
                    let index = tool_controls.len();
                    let weights = tw.controls.weights(&kinds);
                    let mut bars = Vec::new();
                    for (k, (button, weight)) in buttons.into_iter().zip(weights).enumerate() {
                        let q = control_clicks.clone();
                        let own = match &kinds[k] {
                            ControlKind::Custom(a) => Some(a),
                            _ => None,
                        };
                        let mut bar = oxide_ui::kit::widgets::IconBar::new(vec![button])
                            .on_click(move |_, _| q.borrow_mut().push((index, k)));
                        if own.is_some_and(|a| tw.controls.menus.contains(a)) {
                            bar = bar.menu_mark(0);
                        }
                        let bar = tree.add_child(wrap, bar);
                        tree.set_drop_weight(bar, Some(weight));
                        bars.push(bar);
                        // A divider after it (D-426), dropped with it (an
                        // equal weight, and the later goes first).
                        if own.is_some_and(|a| tw.controls.divider_after.contains(a)) {
                            let line = tree.add_child(
                                wrap,
                                Panel::new(Style {
                                    size: oxide_ui::kit::taffy::Size {
                                        width: Dimension::length(1.0),
                                        height: Dimension::length(16.0),
                                    },
                                    margin: oxide_ui::kit::taffy::Rect {
                                        left: LengthPercentageAuto::length(3.0),
                                        right: LengthPercentageAuto::length(3.0),
                                        top: LengthPercentageAuto::length(0.0),
                                        bottom: LengthPercentageAuto::length(0.0),
                                    },
                                    ..Default::default()
                                })
                                .background(theme::LINE)
                                .labeled("Separator"),
                            );
                            tree.set_drop_weight(line, Some(weight));
                        }
                    }
                    tree.set_hidden(wrap, true);
                    tool_controls.push((action.clone(), wrap, kinds, bars));
                }
            }
            let body = (tw.content)(tree, &handle);
            tree.append(content, body);
            // A tree scrolls under a blurred header, and blurs at its foot
            // while there's more below (D-223, an experiment).
            // The trees: the body, or the trees a body holds (D-549: the
            // Project window's views when a profile adds some, Structure
            // beside its "Nothing to show"), when everything it shows is
            // a tree; a toolbar or field over a tree keeps the header in
            // the flow, or the header would cover it.
            let trees = edge_trees(tree, body);
            if !trees.is_empty() {
                for &t in &trees {
                    if let Some(view) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(t) {
                        view.set_inset_top(PANEL_HEADER);
                    }
                }
                if let Some(p) = tree.get_mut_quiet::<Panel>(content) {
                    p.style.position = oxide_ui::kit::taffy::Position::Relative;
                }
                if let Some(p) = tree.get_mut_quiet::<Panel>(header) {
                    p.style.position = oxide_ui::kit::taffy::Position::Absolute;
                    p.style.inset = top_overlay();
                    p.style.size.width = Dimension::auto();
                }
                // Drawn after the body, over it.
                tree.detach(header);
                tree.append(content, header);
                // Opaque with a hairline, or blurred (the setting, D-227).
                for t in trees {
                    set_panel_edges(tree, header, t, false);
                    panel_edges.push((header, t));
                }
            }
            tree.set_hidden(content, true);
            areas[a].windows.push((action.clone(), content, button));
            registered.push((action.clone(), tw.title.clone(), tw.keys.clone()));
            if tw.open {
                to_open.push(action);
            }
        }
        // Each stripe: its first group, a divider, the second group (as
        // IntelliJ's; the divider hidden without any: a window can be
        // moved there, D-241), a space, then the bottom windows' (D-394).
        let stripe_marks: [(WidgetId, WidgetId); 2] = {
            let mut marks = Vec::new();
            for (side, stripe) in [left_stripe, right_stripe].into_iter().enumerate() {
                let [first, second, foot] = std::mem::take(&mut groups[side]);
                for b in first {
                    tree.append(stripe, b);
                }
                let sep = tree.add_child(
                    stripe,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::auto(),
                            height: Dimension::length(1.0),
                        },
                        margin: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentageAuto::length(9.0),
                            right: LengthPercentageAuto::length(9.0),
                            top: LengthPercentageAuto::length(4.0),
                            bottom: LengthPercentageAuto::length(4.0),
                        },
                        ..Default::default()
                    })
                    .background(theme::BORDER)
                    .labeled("Separator"),
                );
                tree.set_hidden(sep, second.is_empty());
                for b in second {
                    tree.append(stripe, b);
                }
                let spacer = tree.add_child(
                    stripe,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        ..Default::default()
                    }),
                );
                for b in foot {
                    tree.append(stripe, b);
                }
                marks.push((sep, spacer));
            }
            [marks[0], marks[1]]
        };
        // IntelliJ hides a stripe with no tool windows.
        let right_empty = tree
            .children(right_stripe)
            .iter()
            .all(|c| *c == stripe_marks[1].0 || *c == stripe_marks[1].1);
        if right_empty {
            tree.set_hidden(right_stripe, true);
        }
        // Areas start collapsed; tool windows marked `open` show.
        for area in &areas {
            set_pane_visible(tree, area.split, false, false);
        }
        let settings_root = root_dir.clone();
        let mut wb = Self {
            root_dir,
            editors,
            other_groups: Vec::new(),
            groups_box,
            group_splits: Vec::new(),
            closing_splits: Vec::new(),
            title_row,
            title_height: 0.0,
            open_files_for: (None, Vec::new()),
            preview_waits: Vec::new(),
            project_widget,
            project_clicked,
            project_popup: None,
            stripes: [left_stripe, right_stripe],
            main,
            primaries: std::collections::HashMap::new(),
            areas,
            status_left,
            crumbs,
            crumb_clicks,
            crumb_popup: breadcrumbs::CrumbPopup::default(),
            symbol_icons: Vec::new(),
            status_right,
            status_clicks,
            line_endings: status::Choices::default(),
            encodings: status::Choices::default(),
            indents: status::Choices::default(),
            goto_line: status::GoToLine::default(),
            background,
            services,
            status_segments: Vec::new(),
            handle,
            stripe_clicked,
            stripe_drags,
            dock_preview: None,
            drag_gap: None,
            drag_group: None,
            drag_ghosts: Vec::new(),
            highlighter_for,
            registered,
            profile_actions: Vec::new(),
            tasks: Vec::new(),
            waker: None,
            choose_files: None,
            open_asked: false,
            open_chosen: Rc::default(),
            project_templates: Vec::new(),
            new_file_types: Vec::new(),
            menu_anchor: None,
            controls_fading: Vec::new(),
            project_dialog: None,
            close_asked: false,
            windows_asked: Vec::new(),
            projects_to_open: Vec::new(),
            open_prompt: None,
            consent_dialog: None,
            debug_waiting: None,
            debug_consent: None,
            debug_downloads: Default::default(),
            folders: Default::default(),
            plugin_manager: None,
            diagrams: None,
            plugins_page: None,
            components_page: None,
            color_scheme_page: None,
            live_templates_page: None,
            live_template_to_add: None,
            live_templates_problem: Rc::default(),
            format_run: None,
            reformat_dialog: None,
            reformat_choice: Default::default(),
            imports: Vec::new(),
            server_requests: Vec::new(),
            request_popup: None,
            component_jobs: Default::default(),
            restart_asked: false,
            chosen: Rc::default(),
            profiles: Vec::new(),
            analysis: Analysis::new(Vec::new()),
            syntax: Syntax::new(Vec::new()),
            search: search::Search::new(root_dir_for_search),
            watch: None,
            conflicts: Vec::new(),
            conflict: None,
            excluded: Vec::new(),
            nav: navigation::Navigation::default(),
            edit_seen: None,
            look: EditorLook::default(),
            system_dark_seen: None,
            font_zoom: Rc::default(),
            zoom_applied: 0.0,
            separators_seen: None,
            pending_goto: None,
            intentions: intentions::Intentions::default(),
            pending_actions: None,
            pending_refactor: None,
            intention_finders: Vec::new(),
            ctx_actions: None,
            native_found: std::sync::mpsc::channel(),
            rename: rename::Rename::default(),
            pending_rename: None,
            pending_format: None,
            usages,
            usages_for: None,
            usages_seen: None,
            usages_shown: None,
            problems,
            structure,
            call_hierarchy,
            auto_import: auto_import::AutoImport::default(),
            import_dialog: None,
            signatures: Vec::new(),
            sig_flow: None,
            rerun_ask_name: None,
            rerun_ask: None,
            next_refactor_tag: 0,
            moves: Vec::new(),
            live_templates: live_templates::Engine::default(),
            move_flow: None,
            files_flow: None,
            history: history::History::default(),
            history_seen: std::collections::HashMap::new(),
            history_choices: status::Choices::default(),
            tab_menu: None,
            pair_fraction: [0.5; 3],
            pair_set: [None; 3],
            panel_edges,
            panel_edges_blur: false,
            tool_controls,
            tool_tab_bars,
            tool_tabs_focus: None,
            control_clicks,
            tool_menu: None,
            stripe_marks,
            moved: std::collections::BTreeMap::new(),
            ctx_menu: None,
            file_prompt: status::GoToLine::default(),
            file_prompt_for: None,
            delete_confirm: None,
            session_delete: None,
            rollback_confirm: None,
            accept_confirm: None,
            file_clipboard: None,
            file_move: None,
            terminal,
            run,
            git,
            hunk_popup: git::HunkPopup::default(),
            commit,
            file_icons,
            comments: Vec::new(),
            pairs: Vec::new(),
            statements: Vec::new(),
            scheme_demos: Vec::new(),
            recent_files: Vec::new(),
            bookmarks: Vec::new(),
            bookmarks_shown: Default::default(),
            extended: None,
            list_popup: None,
            recent_locations_open: false,
            recent_changed_only: false,
            paste_popup: None,
            git_log,
            log_asked: false,
            annotate: std::collections::HashMap::new(),
            blames: std::collections::HashMap::new(),
            blame_gen: 0,
            code_vision: Default::default(),
            branches_popup: None,
            branch_memory: Default::default(),
            name_dialog: None,
            commits_popup: None,
            branch_ask: None,
            branch_prompt: status::GoToLine::default(),
            diffs: Vec::new(),
            merges: Vec::new(),
            resolution: None,
            diff_wanted: Vec::new(),
            run_markers: Vec::new(),
            hierarchy: hierarchy::Hierarchy::default(),
            bulb: bulb::Bulb::default(),
            run_gutter: std::collections::HashMap::new(),
            gutter_keys: std::collections::HashMap::new(),
            hierarchy_clicks: Vec::new(),
            hierarchy_anchor: oxide_render::Rect::default(),
            debug,
            build,
            builder: builds::Builder::default(),
            project_builds: Vec::new(),
            run_anything: Vec::new(),
            tests_in: Vec::new(),
            build_shown: false,
            launching: Vec::new(),
            launch_seq: 0,
            launch_editing: None,
            launch_edit_open: false,
            agents,
            notifications,
            agent_env: Vec::new(),
            gutter_toggles: Vec::new(),
            status_choices: Vec::new(),
            toggle_marks: std::collections::HashMap::new(),
            choice_popup: status::Choices::default(),
            choice_open: None,
            settings_gen: 0,
            debug_adapters: Vec::new(),
            run_configs: run_configs::RunConfigs::default(),
            run_widget,
            gear,
            gear_clicked,
            gear_menu: None,
            branch_widget,
            profile_picker,
            profile_asked,
            profile_state: profiles::State::default(),
            branch_clicked,
            run_clicks,
            run_menu: status::Choices::default(),
            anything: status::Choices::default(),
            anything_recent: Vec::new(),
            anything_typed: String::new(),
            anything_projects: Vec::new(),
            run_dialog: run_configs_dialog::RunConfigsDialog::default(),
            debug_hover: None,
            bp_ui: debug_breakpoints::BreakpointsUi::default(),
            inline_key: None,
            inline_values: Vec::new(),
            run_detect: None,
            run_detect_started: false,
            run_detected: Vec::new(),
            markers: std::collections::HashMap::new(),
            preview_markers: std::collections::HashMap::new(),
            preview_panel,
            runnables: std::collections::HashMap::new(),
            runnable_scans: std::collections::HashSet::new(),
            failed_lines_for: (u64::MAX, Vec::new()),
            failed_marks: std::collections::HashMap::new(),
            ctx_commands: Vec::new(),
            diff_tab_as_path: false,
            preview_parse: None,
            find_rerun: None,
            fold_memory: std::collections::HashMap::new(),
            fold_seen: std::collections::HashMap::new(),
            runnables_found: std::sync::mpsc::channel(),
            find: find::Find::default(),
            find_in_files: find_in_files::FindInFiles::default(),
            index: None,
            persist: true,
            minimap: true,
            settings: {
                let mut s = settings::Settings::default();
                s.set_root(Some(settings_root));
                s
            },
            settings_seen: 0,
            settings_watch: None,
            settings_changed: Default::default(),
            theme_name: String::new(),
            themes_changed: Default::default(),
            settings_dialog: Default::default(),
            docs_window: Default::default(),
            docs: Rc::default(),
            doc_pages: Vec::new(),
            doc_actions: Vec::new(),
            docs_built: None,
            doc_pages_version: 0,
            docs_fresh: false,
            sounds: Default::default(),
            extensions: Default::default(),
            runner: Default::default(),
            keymap_data: None,
            keymap_applied: None,
            keymap_page: None,
            base_servers: Vec::new(),
            server_configs: Vec::new(),
            show_crumbs: true,
            git_colors: true,
            git_markers: true,
            fetched_on_start: false,
            last_probe: None,
            hover: hover::Hover::default(),
            params: params::ParamInfo::default(),
            notice: None,
        };
        for action in to_open {
            wb.show_tool_window(tree, &action, false);
        }
        wb.apply_density(tree);
        // The chat's `@` lookup finds files as Go to File does (D-287).
        let matcher = wb.search.file_matcher();
        wb.agents.set_file_matcher(Rc::new(matcher));
        // No agent yet: no Agents button (until `set_agents` gives one).
        wb.sync_available(tree, &agents::action());
        wb
    }

    pub fn handle(&self) -> WorkbenchHandle {
        self.handle.clone()
    }

    /// Grammars contributed by languages (D-077, ADR 0006).
    pub fn set_grammars(&mut self, grammars: Vec<GrammarContribution>) {
        self.syntax = Syntax::new(grammars);
    }

    /// Language servers contributed by languages and tuned by profiles
    /// (D-076, ADR 0006).
    pub fn set_language_servers(&mut self, specs: Vec<LanguageServer>) {
        self.base_servers = specs.clone();
        let specs = language::configured(&specs, &self.server_configs, &self.settings);
        self.analysis = Analysis::new(specs);
        self.analysis.project_root = Some(self.root_dir.clone());
    }

    /// Settings languages and profiles declare, and how they configure
    /// language servers (D-160). Call before `set_language_servers`.
    pub fn add_settings(
        &mut self,
        defs: Vec<settings::SettingDef>,
        configs: Vec<language::ServerConfig>,
    ) {
        self.settings.declare(defs);
        self.server_configs.extend(configs);
    }

    /// Each frame: the settings file edited by hand is read again, and
    /// changed settings are applied (D-160).
    fn run_settings(&mut self, tree: &mut WidgetTree) {
        if self.settings_watch.is_none()
            && let (Some(w), Some(file)) = (&self.waker, self.settings.file())
            && let Some(dir) = file.parent()
        {
            use notify::Watcher;
            let _ = std::fs::create_dir_all(dir);
            let (flag, w) = (self.settings_changed.clone(), w.clone());
            let name = file.file_name().map(|n| n.to_os_string());
            // Theme files too (D-339): edited, added or removed.
            let themes_dir = themes::dir();
            let themes_flag = self.themes_changed.clone();
            if let Ok(mut watcher) =
                notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
                    let Ok(e) = e else { return };
                    if e.paths.iter().any(|p| p.file_name() == name.as_deref()) {
                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                        w.wake();
                    } else if themes_dir
                        .as_ref()
                        .is_some_and(|d| e.paths.iter().any(|p| p.starts_with(d)))
                    {
                        themes_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                        w.wake();
                    }
                })
                && watcher
                    .watch(dir, notify::RecursiveMode::NonRecursive)
                    .is_ok()
            {
                if let Some(d) = themes::dir()
                    && std::fs::create_dir_all(&d).is_ok()
                {
                    let _ = watcher.watch(&d, notify::RecursiveMode::NonRecursive);
                }
                self.settings_watch = Some(watcher);
            }
        }
        if self
            .settings_changed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            self.settings.reload_if_changed();
            if let Some(e) = self.settings.error.take() {
                self.notice = Some(e);
            }
        }
        if self.settings.version() != self.settings_seen {
            self.settings_seen = self.settings.version();
            self.apply_settings(tree);
        }
        if self
            .themes_changed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            self.reload_themes();
            self.apply_theme(tree, true);
        }
    }

    /// Read the user's themes again (D-339); their problems as a notice.
    fn reload_themes(&mut self) {
        let problems = themes::reload();
        if !problems.is_empty() {
            self.notice = Some(format!("Themes: {}", problems.join("; ")));
        }
    }

    /// Use the theme the settings name (D-339): every window repaints in
    /// it, syntax and semantic colours included. `force`: even if it's the
    /// one in use (its file changed).
    fn apply_theme(&mut self, tree: &mut WidgetTree, force: bool) {
        if self.theme_name.is_empty() {
            self.reload_themes();
        }
        // Synced with the system: its light or dark theme (D-591).
        let s = &self.settings;
        let name = match theme::system_dark().filter(|_| s.bool("appearance.sync_os")) {
            Some(true) => s.text("appearance.theme_dark"),
            Some(false) => s.text("appearance.theme_light"),
            None => s.text("appearance.theme"),
        };
        if name == self.theme_name && !force {
            return;
        }
        self.theme_name = name;
        theme::set_current(themes::find(&self.theme_name));
        tree.theme_changed();
        // Diagrams in previews carry the theme's colours (D-384).
        self.editors.refresh_previews();
        for g in &mut self.other_groups {
            g.refresh_previews();
        }
        self.analysis.theme_changed();
    }

    /// The Settings dialog (D-161): Apply and OK adopt its draft (saved),
    /// Edit settings.toml opens the file.
    fn run_settings_dialog(&mut self, tree: &mut WidgetTree) {
        // The Settings window (D-324): its page built and synced in its
        // own tree.
        let (outcome, page) = self.settings_dialog.poll(tree);
        match page {
            Some(settings_dialog::PageEvent::ShowKeymap(parent)) => {
                self.build_keymap_page(tree, parent);
            }
            Some(settings_dialog::PageEvent::HideKeymap) => self.keymap_page = None,
            Some(settings_dialog::PageEvent::ShowPlugins(parent)) => {
                if let (Some(m), Some(t)) = (&self.plugin_manager, self.settings_dialog.tree(tree))
                {
                    self.plugins_page = Some(plugins_page::PluginsPage::build(t, parent, &**m));
                }
            }
            Some(settings_dialog::PageEvent::HidePlugins) => self.plugins_page = None,
            Some(settings_dialog::PageEvent::ShowComponents(parent)) => {
                if let Some(t) = self.settings_dialog.tree(tree) {
                    self.components_page = Some(components_page::ComponentsPage::build(
                        t,
                        parent,
                        &self.component_jobs,
                    ));
                }
            }
            Some(settings_dialog::PageEvent::HideComponents) => self.components_page = None,
            Some(settings_dialog::PageEvent::ShowColorScheme(parent)) => {
                let current = themes::find(&self.theme_name);
                let names = themes::all().into_iter().map(|t| t.name).collect();
                let styler = self.syntax.code_styler();
                if let Some(t) = self.settings_dialog.tree(tree) {
                    self.color_scheme_page = Some(color_scheme_page::ColorSchemePage::build(
                        t,
                        parent,
                        &current,
                        names,
                        &self.scheme_demos,
                        styler,
                    ));
                }
            }
            Some(settings_dialog::PageEvent::HideColorScheme) => self.color_scheme_page = None,
            Some(settings_dialog::PageEvent::ShowLiveTemplates(parent)) => {
                let new = self.live_template_to_add.take();
                if let (Some(draft), Some(t)) = (
                    self.settings_dialog.draft(),
                    self.settings_dialog.tree(tree),
                ) {
                    self.live_templates_page = Some(live_templates_page::LiveTemplatesPage::build(
                        t,
                        parent,
                        draft,
                        self.live_templates.built_in.clone(),
                        self.live_templates.types.clone(),
                        new,
                        self.live_templates_problem.clone(),
                    ));
                }
            }
            Some(settings_dialog::PageEvent::HideLiveTemplates) => {
                // Its working copy's problem stays until it's applied or
                // the window closes (D-647).
                self.live_templates_page = None;
            }
            None => {}
        }
        if let (Some(p), Some(w)) = (&mut self.components_page, &self.waker)
            && let Some(t) = self.settings_dialog.tree(tree)
        {
            let wake = w.clone();
            for o in p.sync(t, &mut self.component_jobs, move || wake.wake()) {
                let components_page::PageOutcome::Installed(command) = o;
                self.analysis.restart_missing(command, w);
            }
        }
        if let Some(p) = &mut self.keymap_page
            && let Some(t) = self.settings_dialog.tree(tree)
        {
            p.sync(t);
        }
        if let Some(p) = &mut self.live_templates_page
            && let Some(t) = self.settings_dialog.tree(tree)
        {
            p.sync(t);
        }
        // The colour scheme page's asks (D-592): the theme files changed
        // and applied, the page shown again.
        let asks = match (&mut self.color_scheme_page, self.settings_dialog.tree(tree)) {
            (Some(p), Some(t)) => p.sync(t),
            _ => Vec::new(),
        };
        if !asks.is_empty() {
            for a in asks {
                if let Err(e) = self.scheme_ask(tree, a) {
                    self.notice = Some(format!("Can't change the colour scheme: {e}"));
                }
            }
            let current = themes::find(&self.theme_name);
            let names = themes::all().into_iter().map(|t| t.name).collect();
            if let (Some(p), Some(t)) =
                (&mut self.color_scheme_page, self.settings_dialog.tree(tree))
            {
                p.refresh(t, &current, names);
            }
        }
        if let (Some(p), Some(m)) = (&mut self.plugins_page, &self.plugin_manager)
            && let Some(t) = self.settings_dialog.tree(tree)
        {
            let wake = self.waker.clone();
            let asked = p.sync(t, &**m, move || {
                if let Some(w) = &wake {
                    w.wake();
                }
            });
            // Restart OxIDE (D-381): saved as on quitting, then the app
            // again with every open project (ADR 0022).
            if asked == Some(plugins_page::PageOutcome::Restart) {
                self.restart_asked = true;
            }
        }
        let Some(outcome) = outcome else { return };
        use settings_dialog::Outcome;
        // Closing drops the page's working copy, and its problem (D-647).
        if outcome != Outcome::Apply {
            *self.live_templates_problem.borrow_mut() = None;
        }
        if outcome != Outcome::Cancel
            && let Some(draft) = self.settings_dialog.draft()
        {
            let draft = draft.borrow().clone();
            if self.settings.adopt(&draft) {
                self.save_settings();
                if self.persist {
                    self.save_state(tree);
                }
            }
        }
        if outcome == Outcome::Apply {
            return;
        }
        self.keymap_page = None;
        self.plugins_page = None;
        self.components_page = None;
        self.color_scheme_page = None;
        self.live_templates_page = None;
        self.settings_dialog.close(tree);
        if self.persist {
            self.save_state(tree);
        }
        self.focus_editor(tree);
        if outcome == Outcome::EditFile
            && let Some(file) = self.settings.file().map(Path::to_path_buf)
        {
            if !file.exists() {
                self.save_settings();
            }
            if let Err(e) = self.open(tree, &file) {
                self.notice = Some(format!("Can't open {}: {e}", file.display()));
            }
        }
    }

    /// The Keymap page (D-162), built into the dialog.
    /// What the colour scheme page asked (D-592): theme files written
    /// (`color_scheme`), read again and applied. A change to a built-in
    /// scheme first makes a copy of it, the user's own, to change.
    fn scheme_ask(
        &mut self,
        tree: &mut WidgetTree,
        ask: color_scheme_page::Ask,
    ) -> std::io::Result<()> {
        use color_scheme_page::Ask;
        let dir = themes::dir().ok_or_else(|| std::io::Error::other("no settings folder"))?;
        let current = themes::find(&self.theme_name);
        let taken: Vec<String> = themes::all().into_iter().map(|t| t.name).collect();
        // The scheme to change: the user's own, a copy of a built-in.
        let own = |wb: &mut Self, tree: &mut WidgetTree| -> std::io::Result<std::path::PathBuf> {
            if let Some(p) = &current.path {
                return Ok(p.clone());
            }
            let name = color_scheme::free_name(&format!("{} copy", current.name), &taken);
            let path = color_scheme::duplicate(&current, &name, &dir)?;
            themes::reload();
            wb.use_theme(tree, &name);
            Ok(path)
        };
        match ask {
            Ask::Use(name) => self.use_theme(tree, &name),
            Ask::Duplicate => {
                let name = color_scheme::free_name(&format!("{} copy", current.name), &taken);
                color_scheme::duplicate(&current, &name, &dir)?;
                themes::reload();
                self.use_theme(tree, &name);
            }
            Ask::Rename(name) => {
                if let Some(p) = &current.path
                    && name != current.name
                    && !taken.contains(&name)
                {
                    color_scheme::rename(p, &name)?;
                    themes::reload();
                    self.use_theme(tree, &name);
                }
            }
            Ask::Delete => {
                if let Some(p) = &current.path {
                    std::fs::remove_file(p)?;
                    themes::reload();
                    let back = if current.dark { "Dark" } else { "Light" };
                    self.use_theme(tree, back);
                }
            }
            Ask::RestoreDefaults => {
                if let Some(p) = &current.path {
                    color_scheme::restore_defaults(p)?;
                    themes::reload();
                    self.apply_theme(tree, true);
                }
            }
            Ask::Color(key, c) => {
                let p = own(self, tree)?;
                color_scheme::set_color(&p, &key, c)?;
                themes::reload();
                self.apply_theme(tree, true);
            }
            Ask::Syntax(name, s) => {
                let p = own(self, tree)?;
                color_scheme::set_syntax(&p, &name, s)?;
                themes::reload();
                self.apply_theme(tree, true);
            }
        }
        Ok(())
    }

    /// Start `run` on `editors` (D-593), after any run under way.
    fn start_format_run(
        &mut self,
        tree: &mut WidgetTree,
        editors: Vec<WidgetId>,
        mut run: FormatRun,
    ) {
        match &mut self.format_run {
            Some(r) if r.save == run.save && r.tell == run.tell => r.queue.extend(editors),
            _ => {
                run.queue.extend(editors);
                if let Some(old) = self.format_run.replace(run) {
                    // A run of another kind under way: its files saved now.
                    self.finish_run_files(tree, &old);
                }
            }
        }
        tree.invalidate_at(
            oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
            std::time::Instant::now(),
        );
    }

    /// A replaced run's files: saved if it was saving them.
    fn finish_run_files(&mut self, tree: &mut WidgetTree, run: &FormatRun) {
        if !run.save {
            return;
        }
        let editors = run
            .step
            .iter()
            .map(|s| s.0)
            .chain(run.queue.iter().copied());
        for e in editors.collect::<Vec<_>>() {
            self.save_editor(tree, e);
        }
    }

    /// Save one editor's file, showing any trailing spaces it stripped.
    fn save_editor(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && e.is_dirty()
        {
            e.save();
            let f = tree.frame(editor);
            tree.invalidate(f);
        }
    }

    /// The next step of `run` for `editor` (D-593): imports asked for, or
    /// formatting, or (nothing left to wait for) the file finished.
    fn run_step(
        &mut self,
        tree: &mut WidgetTree,
        run: &FormatRun,
        editor: WidgetId,
        step: RunStep,
    ) -> Option<(WidgetId, RunStep, std::time::Instant)> {
        let now = std::time::Instant::now();
        let path = self.path_of(editor);
        if step == RunStep::Imports && run.imports {
            let title = path
                .as_deref()
                .and_then(|p| language::imports_title(&self.imports, p));
            if self.analysis.optimize_imports(tree, editor, title) {
                return Some((editor, RunStep::Imports, now));
            }
            if run.tell {
                self.notice = Some("No language server to optimize this file's imports".into());
            }
        }
        if run.reformat {
            if step == RunStep::FormatNext {
                return Some((editor, RunStep::FormatNext, now));
            }
            if self.analysis.save_format(tree, editor, run.selection) {
                return Some((editor, RunStep::Format, now));
            }
            if run.tell {
                self.notice = Some("No formatter for this file".into());
            }
        }
        if run.save {
            self.save_editor(tree, editor);
        }
        None
    }

    /// Each frame, after the edits reached the servers: the format run's
    /// answers taken and its next steps asked (D-593).
    fn run_formats(&mut self, tree: &mut WidgetTree) {
        let Some(mut run) = self.format_run.take() else {
            return;
        };
        let now = std::time::Instant::now();
        for _ in 0..64 {
            let Some((editor, step, since)) = run.step else {
                let Some(e) = run.queue.pop_front() else {
                    break;
                };
                run.step = self.run_step(tree, &run, e, RunStep::Imports);
                continue;
            };
            let late = now >= since + RUN_WAIT;
            match step {
                RunStep::Imports => {
                    let got = self.analysis.imports_result.take_if(|(e, _)| *e == editor);
                    match got {
                        Some((_, Some(action))) => match &action.edit {
                            Some(edit) => {
                                self.apply_edit(tree, edit);
                                run.step = self.run_step(tree, &run, editor, RunStep::FormatNext);
                            }
                            None => {
                                self.analysis.resolve_code_action(tree, editor, &action);
                                run.step = Some((editor, RunStep::Resolve, now));
                            }
                        },
                        Some((_, None)) => {
                            if run.tell && !run.reformat {
                                self.notice = Some("Imports are already optimized".into());
                            }
                            run.step = self.run_step(tree, &run, editor, RunStep::Format);
                            continue;
                        }
                        None if late => {
                            run.step = self.run_step(tree, &run, editor, RunStep::Format);
                            continue;
                        }
                        None => {}
                    }
                    break;
                }
                RunStep::Resolve => {
                    // Its edit applied (with what it asked) before going on.
                    if (!self.analysis.resolving_busy() && self.analysis.action_resolved.is_none())
                        || late
                    {
                        run.step = self.run_step(tree, &run, editor, RunStep::FormatNext);
                    }
                    break;
                }
                RunStep::FormatNext => {
                    run.step = self.run_step(tree, &run, editor, RunStep::Format);
                    break;
                }
                RunStep::Format => {
                    let got = self
                        .analysis
                        .save_format_result
                        .take_if(|(e, _)| *e == editor);
                    match got {
                        Some((_, Some(edits))) => {
                            if edits.is_empty() && run.tell {
                                self.notice = Some("Already formatted".into());
                            }
                            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                                && !edits.is_empty()
                            {
                                let edits = workspace_edit::char_edits(&e.buffer, &edits);
                                for r in e.apply_edits_keeping_caret(edits) {
                                    tree.invalidate(r);
                                }
                            }
                        }
                        Some((_, None)) => {
                            if run.tell {
                                self.notice = Some(
                                    "Can't reformat: the server refused, or the file changed"
                                        .into(),
                                );
                            }
                        }
                        None if late => {}
                        None => break,
                    }
                    if run.save {
                        self.save_editor(tree, editor);
                    }
                    run.step = None;
                }
            }
        }
        if run.step.is_some() || !run.queue.is_empty() {
            // Woken to go on, if no answer comes.
            let deadline = run.step.map_or(now, |s| s.2 + RUN_WAIT);
            tree.invalidate_at(oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0), deadline);
            self.format_run = Some(run);
        }
    }

    /// Reformat File's answer (D-593): the run it asks for, its choices
    /// kept for next time.
    fn run_reformat_dialog(&mut self, tree: &mut WidgetTree) {
        let Some(d) = &mut self.reformat_dialog else {
            return;
        };
        let Some(answer) = d.sync(tree) else {
            return;
        };
        let editor = d.editor;
        self.reformat_dialog = None;
        if let Some(c) = answer {
            self.reformat_choice = c;
            self.start_format_run(
                tree,
                vec![editor],
                FormatRun::asked(true, c.optimize_imports, c.selection),
            );
        }
    }

    /// Use the theme called `name` (D-592): the setting, saved, and the
    /// Settings window's draft (so OK keeps it), applied.
    fn use_theme(&mut self, tree: &mut WidgetTree, name: &str) {
        let v = Some(serde_json::Value::from(name));
        self.settings
            .set("appearance.theme", v.clone(), settings::Scope::Global);
        if let Some(d) = self.settings_dialog.draft() {
            d.borrow_mut()
                .set("appearance.theme", v, settings::Scope::Global);
        }
        self.save_settings();
        self.apply_theme(tree, true);
    }

    fn build_keymap_page(&mut self, tree: &mut WidgetTree, parent: WidgetId) {
        let (Some(data), Some(draft)) = (self.keymap_data.clone(), self.settings_dialog.draft())
        else {
            return;
        };
        let Some(t) = self.settings_dialog.tree(tree) else {
            return;
        };
        self.keymap_page = Some(keymap_page::KeymapPage::build(t, parent, data, draft));
    }

    /// Apply the settings in effect to everything that reads them.
    /// Size the frame for the density (D-188): the header band, the
    /// stripes, the islands' gaps and corners. Widgets that read
    /// `theme::metrics()` themselves (stripe buttons, the run widget, the
    /// project tree) take it on the relayout and repaint.
    fn apply_density(&mut self, tree: &mut WidgetTree) {
        let m = theme::metrics();
        // The header: IntelliJ's height (40, compact 32), or the system
        // title bar's if that's taller. Headless, no band.
        let header = if self.title_height > 0.0 {
            self.title_height.max(m.header)
        } else {
            0.0
        };
        if let Some(p) = tree.get_mut::<Panel>(self.title_row) {
            p.style.size.height = Dimension::length(header);
        }
        // Its font follows the density: measured again.
        let _ = tree.get_mut::<project_widget::ProjectWidget>(self.project_widget);
        // The islands sit half their gap below the header (a whole gap
        // from the window's top without one); the stripes start at it.
        let top = if header > 0.0 {
            m.island_gap / 2.0
        } else {
            m.island_gap
        };
        if let Some(p) = tree.get_mut::<Panel>(self.main) {
            p.style.padding.top = LengthPercentage::length(top);
        }
        for (i, id) in self.stripes.into_iter().enumerate() {
            if let Some(p) = tree.get_mut::<Panel>(id) {
                p.style = stripe_style(i == 1, top);
            }
        }
        for &s in &self.group_splits {
            oxide_ui::kit::widgets::set_split_gap(tree, s, m.island_gap);
        }
        for area in &self.areas {
            oxide_ui::kit::widgets::set_split_gap(tree, area.split, m.island_gap);
            if let Some(p) = tree.get_mut::<Panel>(area.deck) {
                p.radius = m.island_radius;
            }
        }
        let groups: Vec<WidgetId> = std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .map(|g| g.container)
            .collect();
        for id in groups {
            if let Some(p) = tree.get_mut::<Panel>(id) {
                p.radius = m.island_radius;
            }
        }
        tree.set_needs_layout();
        tree.invalidate_all();
    }

    fn apply_settings(&mut self, tree: &mut WidgetTree) {
        self.settings_gen += 1;
        self.apply_agent_settings();
        // Zoom IDE and the UI font (D-591): everything laid out and
        // shaped again.
        let zoom = self
            .settings
            .text("appearance.zoom")
            .parse::<f32>()
            .unwrap_or(100.0)
            / 100.0;
        if oxide_ui::zoom::set_zoom(zoom) {
            tree.set_needs_layout();
            tree.invalidate_all();
        }
        if theme::set_ui_font(&self.settings.text("appearance.ui_font")) {
            self.apply_theme(tree, true);
            tree.set_needs_layout();
        }
        // The Terminal settings (D-444, D-453).
        self.terminal
            .set_settings(terminal::from_settings(&self.settings));
        // Exception breakpoints settings turn on and off (D-635: Break on
        // panic), sent again to a session under way.
        if self.debug.breakpoints.apply_settings(&self.settings) {
            self.debug.exceptions_changed();
        }
        self.apply_theme(tree, false);
        // Compact mode (D-188).
        let compact = self.settings.bool("appearance.compact");
        if compact != theme::compact() {
            theme::set_compact(compact);
            self.apply_density(tree);
        }
        // Indent guides in tool windows' trees (D-229).
        let guides = self.settings.bool("appearance.tree_indent_guides");
        // Every tree in a tool window, however deep (the Find window's is
        // inside its split, D-237).
        let mut bodies: Vec<WidgetId> = Vec::new();
        let mut stack: Vec<WidgetId> = self
            .areas
            .iter()
            .flat_map(|a| a.windows.iter().map(|w| w.1))
            .collect();
        while let Some(id) = stack.pop() {
            bodies.push(id);
            stack.extend(tree.children(id).iter().copied());
        }
        for body in bodies {
            if let Some(view) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(body)
                && view.set_indent_guides(guides)
            {
                let f = tree.frame(body);
                tree.invalidate(f);
            }
        }
        // Tool windows' edges: blurred, or a hairline (D-227).
        let blur = self.settings.bool("appearance.blur_panel_edges");
        if blur != self.panel_edges_blur {
            self.panel_edges_blur = blur;
            for &(header, body) in &self.panel_edges {
                set_panel_edges(tree, header, body, blur);
                let f = tree.frame(body);
                tree.invalidate(f);
            }
        }
        let s = &self.settings;
        self.minimap = s.bool("editor.minimap");
        self.show_crumbs = s.bool("appearance.breadcrumbs");
        // Every view's scrollbars (D-187).
        let bars = s.bool("appearance.scrollbars");
        if bars != oxide_ui::kit::widgets::scrollbars::shown() {
            oxide_ui::kit::widgets::scrollbars::set_shown(bars);
            tree.invalidate_all();
        }
        viewers::set_trackpad_pans(s.bool(viewers::TRACKPAD_PANS_KEY));
        self.look = EditorLook::from_settings(s);
        self.separators_seen = None;
        let hints = s.bool("editor.inlay_hints");
        if self.analysis.inlay_hints && !hints {
            for (editor, _) in self.all_docs() {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                    for r in e.set_inlays(Vec::new()) {
                        tree.invalidate(r);
                    }
                }
            }
        }
        self.analysis.inlay_hints = hints;
        self.analysis.auto_completion = s.bool("editor.completion.auto_popup");
        let user = s.live_templates();
        self.live_templates.sync_settings(&user);
        self.sync_space_expansion();
        for (editor, path) in self.all_docs() {
            let pairs = self.pairs_for(&path);
            let hook = language::typed_hook_for(&self.pairs, &path, &self.settings);
            let strip = self.strip_for(&path);
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                e.buffer.set_pairs(pairs);
                e.buffer.set_typed_hook(hook);
                e.set_strip_on_save(strip);
            }
        }
        let s = &self.settings;
        oxide_git::cli::set_git_path(&s.text("git.path"));
        let colors = s.bool("git.status_colors");
        let markers = s.bool("git.change_markers");
        let colors_changed = colors != self.git_colors;
        self.git_colors = colors;
        if markers != self.git_markers {
            self.git_markers = markers;
            for (editor, _) in self.all_docs() {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                    for r in e.set_change_markers(Vec::new()) {
                        tree.invalidate(r);
                    }
                }
            }
            // Ask again (or not) for every editor.
            self.git.refresh();
        }
        if colors_changed {
            self.apply_git_colors(tree);
        }
        let specs = language::configured(&self.base_servers, &self.server_configs, &self.settings);
        self.analysis.reconfigure(specs, self.waker.as_ref());
        for (t, _) in &mut self.tasks {
            t.settings_changed(&self.settings);
        }
        self.sync_minimap(tree);
    }

    /// Save the global settings (the dialog applied, a toggle), reporting
    /// a failure.
    pub fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.notice = Some(format!("Can't save settings: {e}"));
        }
    }

    /// A file just opened: its indent from settings, unless the file shows
    /// its own and detection is on (D-160).
    fn indent_from_settings(&self, tree: &mut WidgetTree, editor: WidgetId) {
        let s = &self.settings;
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let detected = s
            .bool("editor.indent.detect")
            .then(|| oxide_text::detected_indent(&e.buffer.text()))
            .flatten();
        let mut f = e.buffer.format();
        f.indent = detected.unwrap_or(oxide_text::Indent {
            tabs: s.text("editor.indent.kind") == "tabs",
            width: s.int("editor.indent.size").max(1) as usize,
        });
        e.buffer.set_format(f);
    }

    /// Match documents to language servers, send edits, apply results.
    fn run_analysis(&mut self, tree: &mut WidgetTree) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        self.follow_focus(tree);
        // One registered view per file; other views (splits) are aliases.
        let (docs, aliases) = self.primaries();
        self.sync_views(tree, &aliases);
        self.analysis.aliases = aliases;
        let active = self.editors.active().map(|d| d.editor);
        // Each document's change log is drained once per frame and shared
        // by the language server and the syntax layer.
        let mut changes = std::collections::HashMap::new();
        for (id, _) in &docs {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(*id) {
                let c = e.buffer.take_changes();
                if !c.is_empty() {
                    changes.insert(*id, c);
                }
            }
        }
        let mut step = Step::new();
        self.syntax.sync(tree, &docs, &changes, &waker);
        step.done("run_analysis: syntax.sync");
        self.analysis.sync(tree, &docs, &changes, active, &waker);
        step.done("run_analysis: analysis.sync");
        if let Some((kind, editor)) = self.pending_goto.take()
            && !self.analysis.goto(tree, kind, editor)
        {
            self.notice = Some("No language server for this file".into());
        }
        if let Some(editor) = self.pending_actions.take() {
            let asked = self.analysis.code_actions(tree, editor);
            self.ask_intentions(tree, editor, Ask::Context { asked });
        }
        if let Some((editor, r)) = self.pending_refactor.take() {
            if self.analysis.code_actions(tree, editor) {
                self.ask_intentions(tree, editor, Ask::Refactor(r));
            } else {
                self.notice = Some("No language server for this file".into());
            }
        }
        if let Some(editor) = self.pending_rename.take()
            && !self.analysis.prepare_rename(tree, editor)
        {
            self.notice = Some("No language server for this file".into());
        }
        if let Some(editor) = self.pending_format.take()
            && !self.analysis.format(tree, editor)
        {
            self.notice = Some("No formatter for this file".into());
        }
        // ⌘-hover: ask whether the word under the mouse resolves.
        if let Some(d) = self.editors.active() {
            let editor = d.editor;
            let probe = tree
                .get_mut_quiet::<EditorView>(editor)
                .and_then(|e| e.link_probe());
            if let Some(at) = probe
                && self.last_probe != Some((editor, at))
            {
                self.analysis.probe(tree, editor, at);
            }
            self.last_probe = probe.map(|at| (editor, at));
        }
        self.analysis.poll(tree);
        // A server that can't start says why (D-408), in the status bar
        // and the Notifications window.
        let notices = std::mem::take(&mut self.analysis.notices);
        self.notify_all(notices);
        self.poll_move(tree);
        // Formatting and imports for saving, Reformat File and Optimize
        // Imports (D-593): asked once this frame's edits reached servers.
        self.run_formats(tree);
        self.apply_semantic(tree);
        self.run_navigation(tree);
        self.run_intentions(tree);
        self.run_hover(tree, true);
    }

    /// Find and Replace in Files (D-191): search as the popup changes,
    /// preview the selected match, and open, show or replace what it asks.
    fn run_find_in_files(&mut self, tree: &mut WidgetTree) {
        if !self.find_in_files.busy() {
            return;
        }
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = {
            let waker = waker.clone();
            std::sync::Arc::new(move || waker.wake())
        };
        let docs = self.all_docs();
        let texts: std::collections::HashMap<PathBuf, ropey::Rope> = docs
            .iter()
            .filter_map(|(e, p)| {
                tree.get_mut_quiet::<EditorView>(*e)
                    .map(|v| (p.clone(), v.buffer.rope().clone()))
            })
            .collect();
        let search = &self.search;
        let files = || search.files();
        let syntax = &self.syntax;
        let highlighter_for = &self.highlighter_for;
        // The preview: a read-only editor, coloured as an open one once
        // it's parsed on a worker (D-208); the interim colours until then.
        let parsing = std::cell::RefCell::new(None);
        let preview = |path: &Path, text: &str| {
            let mut e =
                EditorView::new(text, Some(path.to_path_buf()), highlighter_for(path)).read_only();
            e.set_minimap(false);
            crate::language::note_first_line(path, text);
            let ext = crate::language::file_ext(path);
            let ext = ext.as_deref().unwrap_or("");
            let rope = e.buffer.rope().clone();
            if rope.len_lines() < 100_000 {
                let waker = waker.clone();
                *parsing.borrow_mut() = syntax
                    .parse_elsewhere(ext, rope, move || waker.wake())
                    .map(|rx| (path.to_path_buf(), rx));
            }
            e
        };
        let ctx = find_in_files::Ctx {
            root: &self.root_dir,
            files: &files,
            open: &texts,
            current: self.editors.active().map(|d| d.path.clone()),
            preview: &preview,
            index: self.index.as_ref().map(|i| i.handle()),
            classify: Some(self.syntax.classifier()),
            wake,
        };
        let outcome = self.find_in_files.sync(tree, &ctx);
        if let Some(p) = parsing.into_inner() {
            self.preview_parse = Some(p);
        }
        self.apply_preview_parse(tree);
        match outcome {
            find_in_files::Outcome::None => {}
            find_in_files::Outcome::Navigate(path, line, col) => {
                self.jump(tree, &path, Some((line, col)));
            }
            find_in_files::Outcome::FindWindow(name, results, new_tab, search) => {
                let text_of = |p: &Path| match texts.get(p) {
                    Some(t) => Some(t.to_string()),
                    None => oxide_text::read_text(p).ok().map(|(t, _)| t),
                };
                let root = self.root_dir.clone();
                self.set_usage_looks();
                self.usages.show_titled(
                    tree,
                    usages::Kind::Occurrences,
                    &name,
                    results,
                    &root,
                    &text_of,
                    new_tab,
                );
                self.usages
                    .set_rerun(tree, usages::Rerun::Occurrences(search));
                self.show_tool_window(tree, &usages::Usages::action(), true);
                if let Some(list) = self.usages.list() {
                    tree.set_focus(Some(list));
                }
            }
            find_in_files::Outcome::Edit(edit) => self.apply_edit(tree, &edit),
        }
    }

    /// A read-only editor of `path` for a tool window's preview (the Find
    /// window's, D-232; Problems', D-445): an open editor's text, else the
    /// file's; parsed on the syntax thread, coloured when that's done
    /// (`apply_preview_parse`).
    fn preview_editor(&mut self, tree: &mut WidgetTree, path: &Path) -> EditorView {
        let text = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| p == path)
            .and_then(|(e, _)| tree.get_mut_quiet::<EditorView>(e).map(|v| v.buffer.text()))
            .or_else(|| oxide_text::read_text(path).ok().map(|(t, _)| t))
            .unwrap_or_default();
        let mut e = EditorView::new(
            &text,
            Some(path.to_path_buf()),
            (self.highlighter_for)(path),
        )
        .read_only();
        e.set_minimap(false);
        let ext = crate::language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        let rope = e.buffer.rope().clone();
        if rope.len_lines() < 100_000
            && let Some(waker) = self.waker.clone()
        {
            let path = path.to_path_buf();
            self.preview_parse = self
                .syntax
                .parse_elsewhere(ext, rope, move || waker.wake())
                .map(|rx| (path, rx));
        }
        e
    }

    /// Find in Files' preview was parsed: its styles, and its rows
    /// repainted (on a wake, or the next frame).
    fn apply_preview_parse(&mut self, tree: &mut WidgetTree) {
        let Some((path, rx)) = &self.preview_parse else {
            return;
        };
        let Ok(doc) = rx.try_recv() else {
            return;
        };
        // Find in Files' preview, in its popup's own window (ADR 0013; looked
        // for in the IDE's tree it was never found, D-250), or the Find
        // window's (D-232).
        let fif = self
            .find_in_files
            .preview()
            .filter(|(_, p)| *p == path.as_path())
            .map(|(id, _)| id)
            .zip(self.find_in_files.window());
        let (tree, id) = match fif {
            Some((id, win)) => (tree.window_tree(win), Some(id)),
            None => (
                Some(tree),
                self.usages
                    .preview()
                    .filter(|(_, p)| p == path)
                    .or_else(|| self.problems.preview().filter(|(_, p)| p == path))
                    .map(|(id, _)| id),
            ),
        };
        if let (Some(tree), Some(id)) = (tree, id)
            && let Some(e) = tree.get_mut_quiet::<EditorView>(id)
        {
            e.set_line_styles(syntax::static_styles(doc));
            for r in e.restyle() {
                tree.invalidate(r);
            }
        }
        self.preview_parse = None;
    }

    /// Tool windows' header controls (D-241): shown while the window
    /// shows and is hovered, holds the focus, or has its Options menu open.
    fn sync_tool_controls(&mut self, tree: &mut WidgetTree) {
        let hovered = tree.hovered();
        let focused = tree.focused();
        let menu_for = self.tool_menu.as_ref().map(|m| m.2.clone());
        for i in 0..self.tool_controls.len() {
            let (action, wrap) = (self.tool_controls[i].0.clone(), self.tool_controls[i].1);
            let Some((a, w)) = self.find_tool_window(&action) else {
                continue;
            };
            let content = self.areas[a].windows[w].1;
            let shown = self.areas[a].shown == Some(w) && self.area_visible(tree, a);
            let inside = |tree: &WidgetTree, id: Option<WidgetId>| {
                id.is_some_and(|x| tree.is_descendant_or_self(x, content))
            };
            let active = shown
                && (inside(tree, hovered)
                    || inside(tree, focused)
                    || menu_for.as_ref() == Some(&action));
            // Faded in and out (D-426); hidden once faded out, so its room
            // goes back to the header (`will_draw`).
            let fading_in = tree
                .get_mut_quiet::<oxide_ui::kit::widgets::Fade>(wrap)
                .is_some_and(|f| f.is_shown());
            if active && (tree.is_hidden(wrap) || !fading_in) {
                tree.set_hidden(wrap, false);
                self.controls_fading.retain(|&w| w != wrap);
                if let Some(f) = tree.get_mut::<oxide_ui::kit::widgets::Fade>(wrap) {
                    f.set_shown(true);
                }
            } else if !active && !tree.is_hidden(wrap) && fading_in {
                if let Some(f) = tree.get_mut::<oxide_ui::kit::widgets::Fade>(wrap) {
                    f.set_shown(false);
                }
                self.controls_fading.push(wrap);
            }
        }
    }

    /// Header controls that have faded out: hidden (D-426).
    fn hide_faded_controls(&mut self, tree: &mut WidgetTree) {
        let mut i = 0;
        while i < self.controls_fading.len() {
            let wrap = self.controls_fading[i];
            let done = tree
                .get_mut_quiet::<oxide_ui::kit::widgets::Fade>(wrap)
                .is_none_or(|f| f.is_faded_out());
            if done {
                tree.set_hidden(wrap, true);
                self.controls_fading.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// Header controls clicked, and the Options menu's choice (D-241).
    fn run_tool_controls(&mut self, tree: &mut WidgetTree) {
        let clicks: Vec<(usize, usize)> = self.control_clicks.borrow_mut().drain(..).collect();
        for (i, b) in clicks {
            let Some((action, _, kinds, bars)) = self.tool_controls.get(i).cloned() else {
                continue;
            };
            let (Some(kind), Some((a, w))) =
                (kinds.get(b).cloned(), self.find_tool_window(&action))
            else {
                continue;
            };
            match kind {
                ControlKind::Hide => self.hide_area(tree, a),
                ControlKind::Options => {
                    // Under its button.
                    let f = tree.frame(bars[b]);
                    self.show_tool_options(tree, &action, (f.x, f.y + f.h + 2.0));
                }
                ControlKind::Custom(act) => {
                    if act == actions::EXPAND_ALL || act == actions::COLLAPSE_ALL {
                        // The window's tree.
                        let mut stack = vec![self.areas[a].windows[w].1];
                        while let Some(id) = stack.pop() {
                            if let Some(v) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(id) {
                                if act == actions::EXPAND_ALL {
                                    v.expand_all();
                                } else {
                                    v.collapse_all();
                                }
                                let f = tree.frame(id);
                                tree.invalidate(f);
                            }
                            stack.extend(tree.children(id).iter().copied());
                        }
                    } else {
                        // A menu it opens goes under its button (D-426);
                        // an action that opens none ignores this.
                        let f = tree.frame(bars[b]);
                        self.menu_anchor = Some((f.x, f.y + f.h + 2.0));
                        self.perform_action_without_cx(tree, &act);
                        self.menu_anchor = None;
                    }
                }
            }
        }
        if let Some((menu, chosen, action, acts)) = self.tool_menu.take() {
            match chosen.get() {
                Some(id) => {
                    tree.close_overlay(menu);
                    match acts.get(id) {
                        Some(ToolMenuAct::MoveTo(to)) => {
                            self.move_tool_window(tree, &action, *to, true);
                        }
                        Some(ToolMenuAct::Hide) => {
                            if let Some((a, _)) = self.find_tool_window(&action) {
                                self.hide_area(tree, a);
                            }
                        }
                        None => {}
                    }
                }
                None if tree.is_overlay(menu) => {
                    self.tool_menu = Some((menu, chosen, action, acts));
                }
                None => {}
            }
        }
        self.sync_tool_controls(tree);
    }

    /// A tool window's Options menu (D-241): Move To ▸ each side (not the
    /// one it's on), and Hide.
    fn show_tool_options(&mut self, tree: &mut WidgetTree, action: &Action, at: (f32, f32)) {
        use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
        let Some((a, _)) = self.find_tool_window(action) else {
            return;
        };
        if let Some((m, ..)) = self.tool_menu.take() {
            tree.close_overlay(m);
        }
        let mut acts: Vec<ToolMenuAct> = Vec::new();
        let mut row = |title: &str, act: ToolMenuAct| {
            acts.push(act);
            MenuRow::new(title, acts.len() - 1)
        };
        let moves: Vec<MenuEntry> = Anchor::ALL
            .iter()
            .map(|&to| {
                row(to.title(), ToolMenuAct::MoveTo(to))
                    .enabled(to.index() != a)
                    .into()
            })
            .collect();
        let mut entries: Vec<MenuEntry> = vec![MenuRow::submenu("Move To", moves).into()];
        let hide = self
            .tool_controls
            .iter()
            .find(|c| &c.0 == action)
            .is_none_or(|c| c.2.contains(&ControlKind::Hide));
        if hide {
            entries.push(MenuEntry::Separator);
            entries.push(row("Hide", ToolMenuAct::Hide).keys("⇧⎋").into());
        }
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, at, chosen.clone());
        self.tool_menu = Some((menu, chosen, action.clone(), acts));
    }

    /// Move a tool window to another side (D-241): its content to that
    /// area, its button to that stripe's group; shown again there if it
    /// was showing (and `show`). Remembered per project.
    fn move_tool_window(&mut self, tree: &mut WidgetTree, action: &Action, to: Anchor, show: bool) {
        let Some((a, w)) = self.find_tool_window(action) else {
            return;
        };
        let b = to.index();
        if a == b {
            return;
        }
        let was_shown = self.areas[a].shown == Some(w) && self.area_visible(tree, a);
        if self.areas[a].shown == Some(w) {
            self.hide_area(tree, a);
        } else if let Some(s) = self.areas[a].shown
            && s > w
        {
            self.areas[a].shown = Some(s - 1);
        }
        let (act, content, button) = self.areas[a].windows.remove(w);
        tree.detach(content);
        tree.append(self.areas[b].deck, content);
        tree.set_hidden(content, true);
        self.place_button(tree, button, to);
        self.areas[b].windows.push((act.clone(), content, button));
        if let Some(id) = act.as_str().strip_prefix("toolwindow.") {
            self.moved.insert(id.to_string(), to);
        }
        if was_shown && show {
            self.show_tool_window(tree, &act, true);
        }
        tree.set_needs_layout();
    }

    /// The buttons of `to`'s group, top to bottom (D-383, D-394): a
    /// stripe's first group, its second, or its foot.
    fn group_buttons(&self, tree: &WidgetTree, to: Anchor) -> Vec<WidgetId> {
        let keep = |v: &[WidgetId]| {
            v.iter()
                .copied()
                .filter(|c| !self.is_drag_mark(*c))
                .collect()
        };
        let side = to.side();
        let (sep, spacer) = self.stripe_marks[side];
        let kids = tree.children(self.stripes[side]);
        let sep = kids.iter().position(|c| *c == sep).unwrap_or(0);
        let spacer = kids.iter().position(|c| *c == spacer).unwrap_or(sep);
        match to.group() {
            0 => keep(&kids[..sep]),
            1 => keep(&kids[sep + 1..spacer]),
            _ => keep(&kids[spacer + 1..]),
        }
    }

    /// The drag's gap or a slot shrinking where it was (D-435): in a
    /// stripe, but not a button.
    fn is_drag_mark(&self, id: WidgetId) -> bool {
        self.drag_gap.is_some_and(|(g, _)| g == id) || self.drag_ghosts.contains(&id)
    }

    /// Every stripe button slides to its place (D-435), while a button's
    /// dragged; or stops.
    fn set_stripe_gliding(&self, tree: &mut WidgetTree, on: bool) {
        for area in &self.areas {
            for (_, _, b) in &area.windows {
                if let Some(sb) = tree.get_mut_quiet::<StripeButton>(*b) {
                    sb.set_gliding(on);
                }
            }
        }
    }

    /// The gap leaves its group (D-435): a slot left there shrinks and
    /// fades out, under the buttons closing up, while the gap grows in
    /// its new place. Slots done shrinking go.
    fn leave_group(&mut self, tree: &mut WidgetTree, gap: WidgetId) {
        self.drag_ghosts.retain(|g| {
            let done = tree
                .get_mut_quiet::<stripe::StripeSlot>(*g)
                .is_none_or(|s| s.settled());
            if done {
                tree.remove(*g);
            }
            !done
        });
        let Some(parent) = tree.parent(gap) else {
            return;
        };
        let (f, pf) = (tree.frame(gap), tree.frame(parent));
        let right = parent == self.stripes[1];
        let ghost = tree.add(stripe::StripeSlot::leaving(right, (f.x - pf.x, f.y - pf.y)));
        tree.insert_at(parent, 0, ghost);
        self.drag_ghosts.push(ghost);
    }

    /// Put the drag's gap at `to`'s `index` (none: out of the stripes).
    fn place_gap(&mut self, tree: &mut WidgetTree, slot: Option<(Anchor, usize)>) {
        let Some((gap, button)) = self.drag_gap else {
            return;
        };
        let Some((to, index)) = slot else {
            if tree.parent(gap).is_some() {
                tree.detach(gap);
                self.place_button_tidy(tree);
            }
            return;
        };
        let others: Vec<WidgetId> = self
            .group_buttons(tree, to)
            .into_iter()
            .filter(|b| *b != button)
            .collect();
        let parent = self.stripes[to.side()];
        let anchor_child = match others.get(index) {
            Some(next) => Some((*next, 0)),
            None => others.last().map(|l| (*l, 1)),
        };
        // Where it goes among the stripe's children, without it.
        let was = tree
            .parent(gap)
            .map(|p| (p, tree.children(p).iter().position(|c| *c == gap)));
        tree.detach(gap);
        let kids = tree.children(parent).to_vec();
        let (sep, _) = self.stripe_marks[to.side()];
        let after = |m: WidgetId| kids.iter().position(|k| *k == m).map_or(0, |p| p + 1);
        let at = match anchor_child {
            Some((c, after)) => kids.iter().position(|k| *k == c).map_or(0, |p| p + after),
            None => match to.group() {
                0 => 0,
                1 => after(sep),
                _ => kids.len(),
            },
        };
        tree.insert_at(parent, at, gap);
        let now = Some((parent, Some(at)));
        if was != now {
            self.place_button_tidy(tree);
        }
    }

    /// Where a stripe button dragged to `pos` would go (D-383, D-394):
    /// its group, its place in it (not counting `dragged`), and the line
    /// marking it. Near a stripe, by height: before its divider is its
    /// first group, from there to the middle of its free space its
    /// second, below that its foot (the bottom windows').
    fn drop_slot(
        &self,
        tree: &WidgetTree,
        dragged: WidgetId,
        pos: (f32, f32),
    ) -> Option<(Anchor, usize, oxide_render::Rect)> {
        let [left, right] = self.stripes;
        let lf = tree.frame(left);
        let main = tree.frame(tree.parent(left)?);
        let (bw, bh) = theme::metrics().stripe_button;
        let near = bw * 1.5;
        let side = if pos.0 <= lf.x + lf.w + near {
            0
        } else if pos.0 >= main.x + main.w - near {
            1
        } else {
            return None;
        };
        let stripe = if side == 1 {
            let rf = tree.frame(right);
            // A hidden right stripe: where it would be.
            if rf.w > 0.0 {
                rf
            } else {
                oxide_render::Rect::new(main.x + main.w - bw, main.y, bw, main.h)
            }
        } else {
            lf
        };
        let (sep_id, spacer_id) = self.stripe_marks[side];
        let sep = tree.frame(sep_id);
        let spacer = tree.frame(spacer_id);
        let first_end = self
            .group_buttons(tree, Anchor::at(side, 0))
            .iter()
            .filter(|b| **b != dragged && !tree.is_hidden(**b))
            .map(|b| tree.frame(*b))
            .map(|f| f.y + f.h)
            .fold(stripe.y, f32::max);
        let split_top = if sep.h > 0.0 {
            sep.y
        } else {
            first_end + bh * 0.5
        };
        // A hidden stripe has no space laid out: halves of its height.
        let foot_top = if spacer.h > 0.0 || side == 0 || tree.frame(right).w > 0.0 {
            spacer.y + spacer.h / 2.0
        } else {
            stripe.y + stripe.h / 2.0
        };
        let group = if pos.1 < split_top {
            0
        } else if pos.1 < foot_top {
            1
        } else {
            2
        };
        let anchor = Anchor::at(side, group);
        // Its place among the group's buttons, hidden ones too (as
        // `place_gap` counts), but placed by the visible ones: a hidden
        // button's frame says nothing of where it is (D-435).
        let all: Vec<WidgetId> = self
            .group_buttons(tree, anchor)
            .into_iter()
            .filter(|b| *b != dragged)
            .collect();
        let shown = |b: &WidgetId| !tree.is_hidden(*b);
        let index = all
            .iter()
            .position(|b| {
                let f = tree.frame(*b);
                shown(b) && f.y + f.h / 2.0 >= pos.1
            })
            .unwrap_or(all.len());
        let next = all[index..]
            .iter()
            .find(|b| shown(b))
            .map(|b| tree.frame(*b));
        let prev = all[..index]
            .iter()
            .rev()
            .find(|b| shown(b))
            .map(|b| tree.frame(*b));
        let y = match (next.as_ref(), prev.as_ref()) {
            (Some(next), _) => next.y - 1.0,
            (None, Some(prev)) => prev.y + prev.h + 1.0,
            (None, None) => match group {
                0 => stripe.y + 4.0,
                1 if sep.h > 0.0 => sep.y + sep.h + 4.0,
                1 => pos.1,
                _ => stripe.y + stripe.h - 4.0,
            },
        };
        let line = oxide_render::Rect::new(stripe.x + 6.0, y - 1.0, stripe.w - 12.0, 2.0);
        Some((anchor, index, line))
    }

    /// Where a header dragged over the window at `pos` would go (D-395):
    /// the nearest place, at the end of its group. A side's quarter takes
    /// it (its top or bottom half: the first area or the second), the
    /// bottom quarter takes it (its left or right half); the middle, the
    /// editors', doesn't.
    fn region_slot(
        &self,
        tree: &WidgetTree,
        dragged: WidgetId,
        pos: (f32, f32),
    ) -> Option<(Anchor, usize, oxide_render::Rect)> {
        let [left, right] = self.stripes;
        let main = tree.frame(tree.parent(left)?);
        let lf = tree.frame(left);
        let rf = tree.frame(right);
        let x0 = lf.x + lf.w;
        let x1 = if rf.w > 0.0 { rf.x } else { main.x + main.w };
        let (w, h) = (x1 - x0, main.h);
        if w <= 0.0 || h <= 0.0 || !(x0..x1).contains(&pos.0) {
            return None;
        }
        let fx = (pos.0 - x0) / w;
        let fy = (pos.1 - main.y) / h;
        if !(0.0..=1.0).contains(&fy) {
            return None;
        }
        let to = if fy > 0.75 {
            if fx < 0.5 {
                Anchor::Bottom
            } else {
                Anchor::BottomRight
            }
        } else if fx < 0.25 {
            Anchor::at(0, usize::from(fy >= 0.5))
        } else if fx > 0.75 {
            Anchor::at(1, usize::from(fy >= 0.5))
        } else {
            return None;
        };
        // At the end of its group; in its own place, where it is.
        let group = self.group_buttons(tree, to);
        let index = group
            .iter()
            .position(|b| *b == dragged)
            .unwrap_or_else(|| group.iter().filter(|b| **b != dragged).count());
        Some((to, index, oxide_render::Rect::default()))
    }

    /// Where a window docked at `to` would be (D-383): its area's frame if
    /// it shows, else that part of the window at about its usual size.
    fn dock_area(&self, tree: &mut WidgetTree, to: Anchor) -> Option<oxide_render::Rect> {
        let a = to.index();
        if self.areas[a].shown.is_some() && self.area_visible(tree, a) {
            let f = tree.frame(self.areas[a].deck);
            if f.w > 0.0 && f.h > 0.0 {
                return Some(f);
            }
        }
        let [left, right] = self.stripes;
        let main = tree.frame(tree.parent(left)?);
        let lf = tree.frame(left);
        let rf = tree.frame(right);
        let gap = theme::metrics().island_gap;
        let x0 = lf.x + lf.w;
        let x1 = if rf.w > 0.0 { rf.x } else { main.x + main.w } - gap;
        let w = 300.0_f32.min((x1 - x0) / 3.0);
        let h = 260.0_f32.min(main.h / 3.0);
        let half = (x1 - x0) / 2.0;
        Some(match to {
            Anchor::Left => oxide_render::Rect::new(x0, main.y, w, main.h - gap),
            Anchor::LeftSplit => {
                oxide_render::Rect::new(x0, main.y + main.h / 2.0, w, main.h / 2.0 - gap)
            }
            Anchor::Right => oxide_render::Rect::new(x1 - w, main.y, w, main.h - gap),
            Anchor::RightSplit => {
                oxide_render::Rect::new(x1 - w, main.y + main.h / 2.0, w, main.h / 2.0 - gap)
            }
            Anchor::Bottom => oxide_render::Rect::new(x0, main.y + main.h - h - gap, half, h),
            Anchor::BottomRight => {
                oxide_render::Rect::new(x0 + half, main.y + main.h - h - gap, half, h)
            }
        })
    }

    /// Stripe buttons dragged (D-383): the preview follows; a drop moves
    /// the window to its group and place there, and saves.
    fn run_stripe_drags(&mut self, tree: &mut WidgetTree) {
        let drags: Vec<stripe::StripeDrag> = self.stripe_drags.borrow_mut().drain(..).collect();
        for d in drags {
            let (action, pos, drop, header) = match d {
                stripe::StripeDrag::Move(a, p) => (a, p, false, false),
                stripe::StripeDrag::Drop(a, p) => (a, p, true, false),
                stripe::StripeDrag::Header(a, p, drop) => (a, p, drop, true),
            };
            let Some((a, w)) = self.find_tool_window(&action) else {
                continue;
            };
            let button = self.areas[a].windows[w].2;
            // The button leaves its place; a gap opens where it would go.
            // The slot marking it is drawn (D-435), the others slide aside.
            if self.drag_gap.is_none() {
                let gap = tree.add(stripe::StripeSlot::new(false));
                tree.set_hidden(button, true);
                self.drag_gap = Some((gap, button));
                self.drag_group = None;
                self.set_stripe_gliding(tree, true);
            }
            let slot = self.drop_slot(tree, button, pos).or_else(|| {
                header
                    .then(|| self.region_slot(tree, button, pos))
                    .flatten()
            });
            if drop {
                if let Some(p) = self.dock_preview.take() {
                    tree.close_overlay(p);
                }
                if let Some((gap, b)) = self.drag_gap.take() {
                    tree.remove(gap);
                    tree.set_hidden(b, false);
                }
                for g in std::mem::take(&mut self.drag_ghosts) {
                    tree.remove(g);
                }
                self.drag_group = None;
                self.set_stripe_gliding(tree, false);
                if let Some((to, index, _)) = slot {
                    self.move_to_slot(tree, &action, to, index);
                    self.save_state(tree);
                } else {
                    self.place_button_tidy(tree);
                }
                continue;
            }
            // Another group: the slot shrinks out there and grows in here
            // rather than crossing the window (D-435).
            let group = slot.map(|(to, ..)| (to.side(), to.group()));
            let moved = group != self.drag_group;
            if moved && let Some((gap, _)) = self.drag_gap {
                self.leave_group(tree, gap);
            }
            self.place_gap(tree, slot.map(|(to, i, _)| (to, i)));
            if moved
                && let (Some((side, _)), Some((gap, _))) = (group, self.drag_gap)
                && let Some(s) = tree.get_mut_quiet::<stripe::StripeSlot>(gap)
            {
                s.appear(side == 1);
            }
            self.drag_group = group;
            let area = slot.and_then(|(to, ..)| self.dock_area(tree, to));
            let (icon, label) = tree
                .get_mut_quiet::<StripeButton>(button)
                .map(|b| (b.icon_ref().cloned(), b.label().to_string()))
                .unwrap_or_default();
            let preview = stripe::DockPreview {
                icon,
                label,
                at: pos,
                // The stripe's gap shows where it goes.
                slot: None,
                area,
            };
            match self.dock_preview {
                Some(p) if tree.is_overlay(p) => {
                    if let Some(v) = tree.get_mut::<stripe::DockPreview>(p) {
                        *v = preview;
                    }
                    tree.invalidate_all();
                }
                _ => {
                    self.dock_preview = Some(tree.show_overlay(
                        preview,
                        oxide_render::Rect::default(),
                        oxide_ui::kit::OverlayOptions {
                            placement: oxide_ui::kit::Placement::Fill,
                            gap: 0.0,
                            takes_keys_first: false,
                            dismiss_on_outside_click: false,
                        },
                    ));
                }
            }
        }
    }

    /// Move a tool window to `to`'s group at `index` (D-383): to that
    /// area if it's elsewhere (showing there if it showed), then its
    /// button to that place, the area's windows in the buttons' order.
    fn move_to_slot(&mut self, tree: &mut WidgetTree, action: &Action, to: Anchor, index: usize) {
        self.move_tool_window(tree, action, to, true);
        let Some((a, w)) = self.find_tool_window(action) else {
            return;
        };
        let button = self.areas[a].windows[w].2;
        let others: Vec<WidgetId> = self
            .group_buttons(tree, to)
            .into_iter()
            .filter(|b| *b != button)
            .collect();
        let parent = self.stripes[to.side()];
        let kids = tree.children(parent).to_vec();
        let at = match others.get(index) {
            Some(next) => kids.iter().position(|c| c == next).unwrap_or(0),
            None => match others.last() {
                Some(last) => kids.iter().position(|c| c == last).map_or(0, |p| p + 1),
                None => kids.iter().position(|c| *c == button).unwrap_or(0),
            },
        };
        let cur = kids.iter().position(|c| *c == button).unwrap_or(0);
        if cur != at && cur + 1 != at {
            tree.detach(button);
            let at = if at > cur { at - 1 } else { at };
            tree.insert_at(parent, at, button);
        }
        self.sort_area_by_stripe(tree, a);
        self.place_button_tidy(tree);
    }

    /// An area's windows in their buttons' order, its shown one kept.
    fn sort_area_by_stripe(&mut self, tree: &WidgetTree, a: usize) {
        let order = self.group_buttons(tree, Anchor::of_index(a));
        let shown = self.areas[a]
            .shown
            .map(|s| self.areas[a].windows[s].0.clone());
        self.areas[a]
            .windows
            .sort_by_key(|(_, _, b)| order.iter().position(|o| o == b).unwrap_or(usize::MAX));
        self.areas[a].shown =
            shown.and_then(|s| self.areas[a].windows.iter().position(|(act, ..)| *act == s));
    }

    /// After buttons moved: each stripe's divider shows with a second
    /// group, the right stripe with a button, and both repaint.
    fn place_button_tidy(&mut self, tree: &mut WidgetTree) {
        self.sync_separators(tree);
        self.sync_right_stripe(tree);
        tree.set_needs_layout();
        for id in self.stripes {
            let f = tree.frame(id);
            tree.invalidate(f);
        }
    }

    /// Each stripe's divider shows only with buttons after it, in its
    /// second group (D-394).
    fn sync_separators(&self, tree: &mut WidgetTree) {
        for (side, stripe) in self.stripes.into_iter().enumerate() {
            let (sep, spacer) = self.stripe_marks[side];
            let kids = tree.children(stripe).to_vec();
            let pos = |id: WidgetId| kids.iter().position(|c| *c == id).unwrap_or(0);
            let empty = pos(spacer) == pos(sep) + 1;
            if tree.is_hidden(sep) != empty {
                tree.set_hidden(sep, empty);
            }
        }
    }

    /// The tool windows' ids in stripe order (D-383): left stripe top to
    /// bottom, then the right.
    fn stripe_order(&self, tree: &WidgetTree) -> Vec<String> {
        let ids: std::collections::HashMap<WidgetId, String> = self
            .areas
            .iter()
            .flat_map(|a| a.windows.iter())
            .filter_map(|(act, _, b)| {
                Some((*b, act.as_str().strip_prefix("toolwindow.")?.to_string()))
            })
            .collect();
        self.stripes
            .iter()
            .flat_map(|s| tree.children(*s).iter())
            .filter_map(|b| ids.get(b).cloned())
            .collect()
    }

    /// Buttons in a saved order (D-383): each group sorted by it, windows
    /// not in it keeping their place after those that are.
    fn apply_stripe_order(&mut self, tree: &mut WidgetTree, order: &[String]) {
        if order.is_empty() {
            return;
        }
        let rank: std::collections::HashMap<String, usize> = order
            .iter()
            .enumerate()
            .map(|(i, id)| (format!("toolwindow.{id}"), i))
            .collect();
        for to in Anchor::ALL {
            let a = to.index();
            let mut wins = self.areas[a].windows.clone();
            wins.sort_by_key(|(act, ..)| rank.get(act.as_str()).copied().unwrap_or(usize::MAX));
            for (i, (act, ..)) in wins.iter().enumerate() {
                self.move_to_slot(tree, &act.clone(), to, i);
            }
        }
    }

    /// A stripe button to `to`'s place (D-241, D-394): a stripe's first or
    /// second group (at its end) or its foot. The divider shows with a
    /// second group; a stripe with no buttons hides.
    fn place_button(&mut self, tree: &mut WidgetTree, button: WidgetId, to: Anchor) {
        let side = to.side();
        let stripe = self.stripes[side];
        tree.detach(button);
        if let Some(b) = tree.get_mut_quiet::<StripeButton>(button) {
            b.set_right(side == 1);
        }
        let (sep, spacer) = self.stripe_marks[side];
        match to.group() {
            2 => tree.append(stripe, button),
            g => {
                let before = if g == 0 { sep } else { spacer };
                let at = tree
                    .children(stripe)
                    .iter()
                    .position(|c| *c == before)
                    .unwrap_or(0);
                tree.insert_at(stripe, at, button);
            }
        }
        self.place_button_tidy(tree);
    }

    /// Context menus (D-244): the project tree's right-clicks (through
    /// the handle) and the editors' open theirs; a row chosen is done; a
    /// name asked for or a deletion confirmed is acted on.
    fn run_context_menus(&mut self, tree: &mut WidgetTree) {
        let requests: Vec<(PathBuf, (f32, f32))> =
            self.handle.menu_queue.borrow_mut().drain(..).collect();
        if let Some((path, at)) = requests.into_iter().last() {
            self.show_project_menu(tree, &path, at);
        }
        let drops: Vec<(Vec<PathBuf>, PathBuf)> =
            self.handle.drop_queue.borrow_mut().drain(..).collect();
        for (paths, dir) in drops {
            self.move_into(tree, paths, dir);
        }
        let tables: Vec<_> = self.editors.table_menus.borrow_mut().drain(..).collect();
        if let Some((view, at, spot)) = tables.into_iter().last() {
            self.show_table_menu(tree, view, at, spot);
        }
        for (editor, path) in self.all_docs() {
            let at = tree
                .get_mut_quiet::<EditorView>(editor)
                .and_then(|e| e.take_context_menu());
            if let Some(at) = at {
                self.show_editor_menu(tree, &path, at);
            }
        }
        if let Some((menu, chosen, acts)) = self.ctx_menu.take() {
            match chosen.get() {
                Some(id) => {
                    tree.close_overlay(menu);
                    if let Some(act) = acts.get(id).cloned() {
                        self.run_ctx_act(tree, act);
                    }
                }
                None if tree.is_overlay(menu) => self.ctx_menu = Some((menu, chosen, acts)),
                None => {}
            }
        }
        if let Some(name) = self.file_prompt.take_text(tree)
            && let Some(what) = self.file_prompt_for.take()
        {
            self.run_file_prompt(tree, what, name.trim());
        }
        if let Some((dialog, choice, files, skipped)) = self.accept_confirm.take() {
            match choice.get() {
                Some(c) => {
                    tree.close_overlay(dialog);
                    if c == 0 {
                        self.accept_files(tree, &files, &skipped);
                    }
                }
                None if tree.is_overlay(dialog) => {
                    self.accept_confirm = Some((dialog, choice, files, skipped))
                }
                None => {}
            }
        }
        if let Some((dialog, choice, chat, path)) = self.rollback_confirm.take() {
            match choice.get() {
                Some(c) => {
                    tree.close_overlay(dialog);
                    if c == 0 {
                        match path {
                            Some(p) => self.agents.undo_file(chat, p),
                            None => self.agents.changes_action(chat, true),
                        }
                    }
                }
                None if tree.is_overlay(dialog) => {
                    self.rollback_confirm = Some((dialog, choice, chat, path))
                }
                None => {}
            }
        }
        if let Some((dialog, choice, id)) = self.session_delete.take() {
            match choice.get() {
                Some(c) => {
                    tree.close_overlay(dialog);
                    if c == 0 {
                        for e in self.agents.delete(&id) {
                            self.agent_effect(tree, e);
                        }
                    }
                }
                None if tree.is_overlay(dialog) => self.session_delete = Some((dialog, choice, id)),
                None => {}
            }
        }
        if let Some((dialog, choice, paths)) = self.delete_confirm.take() {
            match choice.get() {
                Some(c) => {
                    tree.close_overlay(dialog);
                    if c == 0 {
                        for path in &paths {
                            self.delete_path(tree, path);
                        }
                    }
                }
                None if tree.is_overlay(dialog) => {
                    self.delete_confirm = Some((dialog, choice, paths));
                }
                None => {}
            }
        }
    }

    /// Show a context menu at `at`, rows doing `acts` (by their ids).
    fn show_ctx_menu(
        &mut self,
        tree: &mut WidgetTree,
        entries: Vec<oxide_ui::kit::widgets::MenuEntry>,
        acts: Vec<CtxAct>,
        at: (f32, f32),
    ) {
        if let Some((m, ..)) = self.ctx_menu.take() {
            tree.close_overlay(m);
        }
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = oxide_ui::kit::widgets::ContextMenu::show(tree, entries, at, chosen.clone());
        self.ctx_menu = Some((menu, chosen, acts));
    }

    /// Copy Path/Reference ▸ for a file (as the tab menu's, D-231).
    fn copy_path_rows(path: &Path, acts: &mut Vec<CtxAct>) -> oxide_ui::kit::widgets::MenuEntry {
        use oxide_ui::kit::widgets::MenuRow;
        let mut row = |title: &str, act: CtxAct| {
            acts.push(act);
            MenuRow::new(title, acts.len() - 1)
        };
        let rows = vec![
            row("Absolute Path", CtxAct::CopyAbsolute(path.to_path_buf())).into(),
            row(
                "Path From Project Root",
                CtxAct::CopyRelative(path.to_path_buf()),
            )
            .into(),
            row("File Name", CtxAct::CopyName(path.to_path_buf())).into(),
        ];
        MenuRow::submenu("Copy Path/Reference…", rows).into()
    }

    /// Mark Directory as ▸ (D-382): each kind it isn't, and unmarking the
    /// one it is ("Cancel Exclusion" for excluded, IntelliJ's).
    fn mark_rows(
        path: &Path,
        now: Option<oxide_ui::tree::FolderKind>,
        acts: &mut Vec<CtxAct>,
    ) -> oxide_ui::kit::widgets::MenuEntry {
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        use oxide_ui::tree::FolderKind;
        let mut rows: Vec<MenuEntry> = Vec::new();
        for k in FolderKind::ALL {
            if Some(k) == now {
                continue;
            }
            if k == FolderKind::Excluded {
                rows.push(MenuEntry::Separator);
            }
            acts.push(CtxAct::MarkFolder(path.to_path_buf(), Some(k)));
            rows.push(
                MenuRow::new(k.title(), acts.len() - 1)
                    .icon(k.icon())
                    .into(),
            );
        }
        if let Some(k) = now {
            rows.push(MenuEntry::Separator);
            let title = if k == FolderKind::Excluded {
                "Cancel Exclusion".to_string()
            } else {
                format!("Unmark as {}", k.title())
            };
            acts.push(CtxAct::MarkFolder(path.to_path_buf(), None));
            rows.push(MenuRow::new(title, acts.len() - 1).into());
        }
        MenuRow::submenu("Mark Directory as", rows).into()
    }

    /// Open In ▸ Finder and Terminal, for a file or folder.
    fn open_in_rows(path: &Path, acts: &mut Vec<CtxAct>) -> oxide_ui::kit::widgets::MenuEntry {
        use oxide_ui::kit::widgets::MenuRow;
        let dir = if path.is_dir() {
            path.to_path_buf()
        } else {
            path.parent()
                .map_or_else(|| path.to_path_buf(), Path::to_path_buf)
        };
        let mut row = |title: &str, act: CtxAct| {
            acts.push(act);
            MenuRow::new(title, acts.len() - 1)
        };
        let rows = vec![
            row(editors::FILE_MANAGER, CtxAct::Reveal(path.to_path_buf())).into(),
            row("Terminal", CtxAct::Terminal(dir)).into(),
        ];
        MenuRow::submenu("Open In", rows).into()
    }

    /// The project tree's menu for a file or folder (D-244), IntelliJ's
    /// with what OxIDE does: New ▸, Copy Path/Reference…, Rename…,
    /// Delete…, Open In ▸.
    fn show_project_menu(&mut self, tree: &mut WidgetTree, path: &Path, at: (f32, f32)) {
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        let dir = if path.is_dir() {
            path.to_path_buf()
        } else {
            path.parent()
                .map_or_else(|| self.root_dir.clone(), Path::to_path_buf)
        };
        let is_root = path == self.root_dir;
        // The tree's selection, if this row is in it (D-251).
        let selected = self.project_tree_view(tree).map_or_else(Vec::new, |id| {
            tree.get_mut_quiet::<oxide_ui::tree::TreeView>(id)
                .map(|v| v.selected_paths())
                .unwrap_or_default()
        });
        let files = if selected.iter().any(|p| p == path) {
            selected
        } else {
            vec![path.to_path_buf()]
        };
        let one = files.len() == 1;
        let mut acts: Vec<CtxAct> = Vec::new();
        let mut entries: Vec<MenuEntry> = Vec::new();
        {
            let mut row = |title: &str, act: CtxAct| {
                acts.push(act);
                MenuRow::new(title, acts.len() - 1)
            };
            let new = vec![
                row("File", CtxAct::NewFile(dir.clone())).into(),
                row("Directory", CtxAct::NewDir(dir.clone())).into(),
            ];
            entries.push(MenuRow::submenu("New", new).into());
        }
        entries.push(MenuEntry::Separator);
        // Cut, Copy, Copy Path/Reference…, Paste (D-248), as IntelliJ's.
        acts.push(CtxAct::CutFile(files.clone()));
        entries.push(
            MenuRow::new("Cut", acts.len() - 1)
                .keys("⌘X")
                .enabled(!is_root)
                .into(),
        );
        acts.push(CtxAct::CopyFile(files.clone()));
        entries.push(
            MenuRow::new("Copy", acts.len() - 1)
                .keys("⌘C")
                .enabled(!is_root)
                .into(),
        );
        entries.push(Self::copy_path_rows(path, &mut acts));
        acts.push(CtxAct::PasteInto(dir.clone()));
        entries.push(
            MenuRow::new("Paste", acts.len() - 1)
                .keys("⌘V")
                .enabled(self.file_clipboard.is_some())
                .into(),
        );
        if !is_root {
            entries.push(MenuEntry::Separator);
            acts.push(CtxAct::Rename(path.to_path_buf()));
            entries.push(
                MenuRow::new("Rename…", acts.len() - 1)
                    .keys("⇧F6")
                    .enabled(one)
                    .into(),
            );
            acts.push(CtxAct::MoveFiles(files.clone()));
            entries.push(MenuRow::new("Move…", acts.len() - 1).keys("F6").into());
            acts.push(CtxAct::Delete(files.clone()));
            entries.push(MenuRow::new("Delete…", acts.len() - 1).keys("⌫").into());
        }
        // Run and Debug a file's program (D-620), as IntelliJ's.
        let program = if one {
            self.file_main_marker(path)
        } else {
            None
        };
        // And its tests, or a folder's (D-621), or several files' (D-633).
        let tests = self.tests_in_paths(&files);
        if program.is_some() || tests.is_some() {
            entries.push(MenuEntry::Separator);
        }
        if let Some(r) = tests {
            let m = profile::RunMarker {
                line: 0,
                kind: r.kind,
                name: r.name,
                values: r.values,
                test: None,
            };
            // The context keys go to the tests when there's no program.
            let keys = program.is_none();
            acts.push(CtxAct::RunMarker(m.clone(), false));
            let row = MenuRow::new(format!("Run '{}'", m.name), acts.len() - 1);
            entries.push(if keys { row.keys("⌃⇧R") } else { row }.into());
            if self
                .run_configs
                .kind(&m.kind)
                .is_some_and(|t| t.debug.is_some())
            {
                acts.push(CtxAct::RunMarker(m.clone(), true));
                let row = MenuRow::new(format!("Debug '{}'", m.name), acts.len() - 1);
                entries.push(if keys { row.keys("⌃⇧D") } else { row }.into());
            }
        }
        if let Some(m) = program {
            acts.push(CtxAct::RunMarker(m.clone(), false));
            entries.push(
                MenuRow::new(format!("Run '{}'", m.name), acts.len() - 1)
                    .keys("⌃⇧R")
                    .into(),
            );
            if self
                .run_configs
                .kind(&m.kind)
                .is_some_and(|t| t.debug.is_some())
            {
                acts.push(CtxAct::RunMarker(m.clone(), true));
                entries.push(
                    MenuRow::new(format!("Debug '{}'", m.name), acts.len() - 1)
                        .keys("⌃⇧D")
                        .into(),
                );
            }
        }
        entries.push(MenuEntry::Separator);
        entries.push(Self::open_in_rows(path, &mut acts));
        // Mark Directory as ▸ (D-382), for a folder other than the root.
        if path.is_dir() && !is_root {
            let now = self.folder_kind(path);
            entries.push(Self::mark_rows(path, now, &mut acts));
        }
        self.show_ctx_menu(tree, entries, acts, at);
    }

    /// The Project header's New (+, D-244): a file or folder in the
    /// selected folder (or the selected file's), under the header.
    fn show_project_new(&mut self, tree: &mut WidgetTree) -> bool {
        use oxide_ui::kit::widgets::MenuRow;
        let mut dir = self.root_dir.clone();
        let mut stack: Vec<WidgetId> = self
            .areas
            .iter()
            .flat_map(|a| a.windows.iter().map(|w| w.1))
            .collect();
        let mut at = (0.0, 0.0);
        while let Some(id) = stack.pop() {
            if let Some(v) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(id)
                && v.tree.root == self.root_dir
            {
                let p = v.tree.root.join(v.tree.path(v.selected_node()));
                dir = if p.is_dir() {
                    p
                } else {
                    p.parent().map_or(dir, Path::to_path_buf)
                };
                let f = tree.frame(id);
                at = (f.x + 8.0, f.y);
                break;
            }
            stack.extend(tree.children(id).iter().copied());
        }
        // As IntelliJ's New (D-426): searchable, File and Directory, then
        // the languages' kinds of file with their icons; under the header's
        // + when it opened it.
        let at = self.menu_anchor.unwrap_or(at);
        let mut acts = vec![CtxAct::NewFile(dir.clone()), CtxAct::NewDir(dir.clone())];
        let mut entries: Vec<oxide_ui::kit::widgets::MenuEntry> = vec![
            MenuRow::new("File", 0).icon(oxide_ui::icons::text()).into(),
            MenuRow::new("Directory", 1)
                .icon(oxide_ui::icons::folder())
                .into(),
        ];
        let mut types = self.new_file_types.clone();
        types.sort_by_key(|t| t.title);
        if !types.is_empty() {
            entries.push(oxide_ui::kit::widgets::MenuEntry::Separator);
        }
        let icons = self.file_icons.borrow().clone();
        for t in types {
            let icon = language::icon_for_name(&icons, &format!("new.{}", t.extension));
            acts.push(CtxAct::NewTyped(dir.clone(), t.title, t.extension));
            entries.push(MenuRow::new(t.title, acts.len() - 1).icon(&icon).into());
        }
        if let Some((m, ..)) = self.ctx_menu.take() {
            tree.close_overlay(m);
        }
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = oxide_ui::kit::widgets::ContextMenu::new(entries, chosen.clone())
            .searchable("Search file type");
        let menu = oxide_ui::kit::widgets::ContextMenu::show_menu(tree, menu, at);
        self.ctx_menu = Some((menu, chosen, acts));
        true
    }

    /// The editor's menu (D-244), IntelliJ's with what OxIDE does; rows
    /// greyed when their action doesn't apply here.
    fn show_editor_menu(&mut self, tree: &mut WidgetTree, path: &Path, at: (f32, f32)) {
        use oxide_ui::kit::actions as a;
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        let mut acts: Vec<CtxAct> = Vec::new();
        let enabled = |tree: &WidgetTree, wb: &Self, act: &Action| {
            tree.validate_action(act).is_some()
                || oxide_ui::kit::WindowDelegate::validate_action(wb, act)
        };
        let mut row = |tree: &WidgetTree, wb: &Self, title: &str, keys: &str, act: Action| {
            let on = enabled(tree, wb, &act);
            acts.push(CtxAct::Action(act));
            MenuRow::new(title, acts.len() - 1).keys(keys).enabled(on)
        };
        let (tr, wb) = (&*tree, &*self);
        let mut entries: Vec<MenuEntry> = vec![
            row(
                tr,
                wb,
                "Show Context Actions",
                "⌥⏎",
                a::SHOW_INTENTION_ACTIONS,
            )
            .into(),
            MenuEntry::Separator,
            row(tr, wb, "Cut", "⌘X", a::CUT).into(),
            row(tr, wb, "Copy", "⌘C", a::COPY).into(),
            row(tr, wb, "Paste", "⌘V", a::PASTE).into(),
            MenuEntry::Separator,
            row(tr, wb, "Find Usages", "⌥F7", a::FIND_USAGES).into(),
            row(tr, wb, "Refactor This…", "⌃T", a::REFACTOR_THIS).into(),
            row(tr, wb, "Generate…", "⌘N", a::GENERATE).into(),
        ];
        if wb.agents.has_agents() {
            entries.push(row(tr, wb, "Add to Agent Chat", "", agents::ADD_TO_CHAT).into());
        }
        let refactor = vec![row(tr, wb, "Rename…", "⇧F6", a::RENAME).into()];
        entries.push(MenuRow::submenu("Refactor", refactor).into());
        let folding = vec![
            row(tr, wb, "Expand", "⌘+", a::EXPAND_REGION).into(),
            row(tr, wb, "Collapse", "⌘-", a::COLLAPSE_REGION).into(),
            row(tr, wb, "Expand All", "⇧⌘+", a::EXPAND_ALL_REGIONS).into(),
            row(tr, wb, "Collapse All", "⇧⌘-", a::COLLAPSE_ALL_REGIONS).into(),
        ];
        entries.push(MenuRow::submenu("Folding", folding).into());
        let goto = vec![
            row(tr, wb, "Declaration or Usages", "⌘B", a::GOTO_DECLARATION).into(),
            row(tr, wb, "Implementation(s)", "⌥⌘B", a::GOTO_IMPLEMENTATION).into(),
            row(tr, wb, "Type Declaration", "⇧⌘B", a::GOTO_TYPE_DECLARATION).into(),
            row(tr, wb, "Super Method", "⌘U", a::GOTO_SUPER_METHOD).into(),
        ];
        entries.push(MenuRow::submenu("Go To", goto).into());
        let marker = self.context_marker(tree);
        let tr = &*tree;
        if let Some(m) = marker {
            let name = &m.name;
            entries.push(MenuEntry::Separator);
            entries.push(row(tr, wb, &format!("Run '{name}'"), "⌃⇧R", run::RUN_CONTEXT).into());
            // Only kinds a debugger runs, as in the gutter's menu.
            if self
                .run_configs
                .kind(&m.kind)
                .is_some_and(|t| t.debug.is_some())
            {
                entries.push(
                    row(
                        tr,
                        wb,
                        &format!("Debug '{name}'"),
                        "⌃⇧D",
                        debug::DEBUG_CONTEXT,
                    )
                    .into(),
                );
            }
        }
        entries.push(MenuEntry::Separator);
        entries.push(row(tr, wb, "Reformat Code", "⌥⌘L", a::REFORMAT_CODE).into());
        entries.push(MenuEntry::Separator);
        let history = vec![
            row(tr, wb, "Show History", "", LOCAL_HISTORY).into(),
            row(tr, wb, "Revert to Revision…", "", LOCAL_HISTORY_REVERT).into(),
        ];
        let git = vec![row(tr, wb, "Annotate with Git Blame", "", GIT_ANNOTATE).into()];
        entries.push(Self::copy_path_rows(path, &mut acts));
        entries.push(Self::open_in_rows(path, &mut acts));
        entries.push(MenuEntry::Separator);
        entries.push(MenuRow::submenu("Local History", history).into());
        entries.push(MenuRow::submenu("Git", git).into());
        self.show_ctx_menu(tree, entries, acts, at);
    }

    /// A table's context menu (D-387): rows, columns and the header.
    fn show_table_menu(
        &mut self,
        tree: &mut WidgetTree,
        view: WidgetId,
        at: (f32, f32),
        spot: oxide_ui::kit::widgets::TableSpot,
    ) {
        use editors::TableAct as T;
        use oxide_ui::kit::actions as a;
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow, TableSpot};
        let areas: Vec<&editors::EditorArea> = std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .collect();
        let Some((model, _)) = editors::table_of(&areas, view) else {
            return;
        };
        let header = model.borrow().has_header();
        let column = match spot {
            TableSpot::Header(c) => Some(c),
            TableSpot::Cell(c) => Some(c.column),
            TableSpot::Empty => None,
        };
        let on_cell = matches!(spot, TableSpot::Cell(_));
        let mut acts: Vec<CtxAct> = Vec::new();
        let mut row = |title: &str, keys: &str, act: CtxAct, on: bool| {
            acts.push(act);
            MenuEntry::Item(MenuRow::new(title, acts.len() - 1).keys(keys).enabled(on))
        };
        let t = |act| CtxAct::Table(view, act);
        let entries = vec![
            row("Copy", "⌘C", CtxAct::Action(a::COPY), on_cell),
            row("Paste", "⌘V", CtxAct::Action(a::PASTE), on_cell),
            MenuEntry::Separator,
            row(
                "Insert Row Above",
                "",
                t(T::InsertRow { below: false }),
                true,
            ),
            row(
                "Insert Row Below",
                "",
                t(T::InsertRow { below: true }),
                true,
            ),
            row("Delete Rows", "", t(T::DeleteRows), on_cell),
            MenuEntry::Separator,
            row(
                "Insert Column Left",
                "",
                t(T::InsertColumn { right: false }),
                column.is_some(),
            ),
            row(
                "Insert Column Right",
                "",
                t(T::InsertColumn { right: true }),
                true,
            ),
            row(
                "Rename Column…",
                "",
                t(T::RenameColumn(column.unwrap_or(0))),
                header && column.is_some(),
            ),
            row("Delete Column", "", t(T::DeleteColumn), column.is_some()),
            MenuEntry::Separator,
            row(
                if header {
                    "First Row Isn't a Header"
                } else {
                    "Use First Row as Header"
                },
                "",
                t(T::Header(!header)),
                true,
            ),
        ];
        // The column clicked becomes the active one, so Insert and Delete
        // Column act on it.
        if let (TableSpot::Header(c), Some(tv)) = (
            spot,
            tree.get_mut::<oxide_ui::kit::widgets::TableView>(view),
        ) {
            tv.select_column(c);
        }
        self.show_ctx_menu(tree, entries, acts, at);
    }

    fn run_table_act(&mut self, tree: &mut WidgetTree, view: WidgetId, act: editors::TableAct) {
        use editors::TableAct as T;
        use oxide_ui::kit::widgets::TableView;
        if let T::Header(on) = act {
            let areas: Vec<&editors::EditorArea> = std::iter::once(&self.editors)
                .chain(&self.other_groups)
                .collect();
            if let Some((model, _)) = editors::table_of(&areas, view) {
                model.borrow_mut().set_has_header(on);
            }
            if let Some(t) = tree.get_mut::<TableView>(view) {
                let m = t.model().clone();
                t.set_model(m);
            }
            return;
        }
        let Some(t) = tree.get_mut::<TableView>(view) else {
            return;
        };
        match act {
            T::InsertRow { below } => t.insert_row(below),
            T::DeleteRows => t.delete_rows(),
            T::InsertColumn { right } => t.insert_column(right, "New Column"),
            T::DeleteColumn => t.delete_column(),
            T::RenameColumn(_) | T::Header(_) => {}
        }
    }

    /// Do a context menu row (D-244).
    fn run_ctx_act(&mut self, tree: &mut WidgetTree, act: CtxAct) {
        let anchor = || {
            let f = tree.frame(self.editors.container);
            oxide_render::Rect::new(f.x + f.w / 2.0 - 130.0, f.y + 8.0, 1.0, 1.0)
        };
        match act {
            CtxAct::Action(a) => {
                if tree.perform_action(&a).is_none() {
                    self.perform_action_without_cx(tree, &a);
                }
            }
            CtxAct::NewFile(dir) => {
                let at = anchor();
                self.file_prompt
                    .show_titled(tree, at, "New File", "Name (a/b.rs for folders too)");
                self.file_prompt_for = Some(FilePrompt::NewFile(dir));
            }
            CtxAct::NewTyped(dir, title, ext) => {
                let at = anchor();
                self.file_prompt
                    .show_titled(tree, at, &format!("New {title}"), "Name");
                self.file_prompt_for = Some(FilePrompt::NewTyped(dir, ext));
            }
            CtxAct::NewDir(dir) => {
                let at = anchor();
                self.file_prompt
                    .show_titled(tree, at, "New Directory", "Name (a/b for nested)");
                self.file_prompt_for = Some(FilePrompt::NewDir(dir));
            }
            CtxAct::MoveFiles(paths) => self.start_move_files(tree, paths),
            CtxAct::Rename(path) => {
                let at = anchor();
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let title = if path.is_dir() {
                    "Rename Directory"
                } else {
                    "Rename File"
                };
                // The name without its extension selected, as IntelliJ's.
                let stem = if path.is_dir() {
                    name.len()
                } else {
                    stem_len(&name)
                };
                self.file_prompt
                    .show_titled_with(tree, at, title, "New name", &name, 0..stem);
                self.file_prompt_for = Some(FilePrompt::Rename(path));
            }
            CtxAct::Delete(paths) => {
                let Some(path) = paths.first() else {
                    return;
                };
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let what = if paths.len() > 1 {
                    format!("Move these {} items to the Trash?", paths.len())
                } else if path.is_dir() {
                    format!("Move the folder \"{name}\" and everything in it to the Trash?")
                } else {
                    format!("Move \"{name}\" to the Trash?")
                };
                let (dialog, choice) = oxide_ui::kit::widgets::Dialog::show(
                    tree,
                    "Delete",
                    &[what.as_str()],
                    &["Delete", "Cancel"],
                    0,
                    1,
                );
                self.delete_confirm = Some((dialog, choice, paths));
            }
            // The path goes on the clipboard too, as IntelliJ's.
            CtxAct::CutFile(p) => {
                path_to_clipboard(&p);
                self.file_clipboard = Some((p, true));
            }
            CtxAct::CopyFile(p) => {
                path_to_clipboard(&p);
                self.file_clipboard = Some((p, false));
            }
            CtxAct::PasteInto(dir) => self.paste_file(tree, &dir),
            CtxAct::MarkFolder(dir, kind) => self.mark_folder(tree, &dir, kind),
            CtxAct::CopyAbsolute(p) => oxide_ui::clipboard::set(&p.display().to_string()),
            CtxAct::CopyRelative(p) => {
                let rel = p.strip_prefix(&self.root_dir).unwrap_or(&p);
                oxide_ui::clipboard::set(&rel.display().to_string());
            }
            CtxAct::CopyName(p) => {
                if let Some(n) = p.file_name() {
                    oxide_ui::clipboard::set(&n.to_string_lossy());
                }
            }
            CtxAct::Reveal(p) => {
                oxide_ui::reveal_in_file_manager(&p);
            }
            CtxAct::RunMarker(m, debug) => {
                let name = self.marker_configuration(&m);
                if debug {
                    self.debug_configuration(tree, &name);
                } else {
                    self.run_configuration(&name);
                }
            }
            CtxAct::Terminal(dir) => {
                self.terminal.request_new_in(dir);
                let tw = Action(format!("toolwindow.{}", "terminal").into());
                self.show_tool_window(tree, &tw, true);
            }
            CtxAct::StartMention(chat) => self.agents.start_mention(chat),
            // The file picker opens on the next frame, where the window
            // is at hand (D-285).
            CtxAct::ChooseFiles(chat) => {
                self.choose_files = Some(chat);
                tree.set_needs_layout();
            }
            CtxAct::AgentNew(i) => {
                for e in self.agents.new_session(tree, Some(i)) {
                    self.agent_effect(tree, e);
                }
            }
            CtxAct::AgentSettings => self.agent_effect(tree, agents::Effect::OpenSettings),
            CtxAct::AgentChanges(chat, undo) => self.agents.changes_action(chat, undo),
            CtxAct::OpenUrl(url) => {
                if !oxide_ui::open_url(&url) {
                    self.notice = Some(format!("Can't open {url}"));
                }
            }
            CtxAct::CopyText(t) => oxide_ui::clipboard::set(&t),
            CtxAct::OpenFile(p) => {
                if let Err(e) = self.open(tree, &p) {
                    self.notice = Some(format!("Can't open {}: {e}", p.display()));
                }
            }
            CtxAct::AgentInsert(chat, t) => self.agents.insert_text(tree, chat, &t),
            CtxAct::AgentMessage(chat, entry, act) => self.agents.message_action(chat, entry, act),
            CtxAct::AgentSend(chat, t) => self.agents.send_text(chat, &t),
            CtxAct::AgentFileDiff(chat, p) => self.agents.review_file(chat, p),
            CtxAct::AgentRollback(chat, path, files) => {
                let what = match &path {
                    Some(p) => format!("Undo the agent's changes to {}?", file_name(p)),
                    None if files == 1 => "Undo the agent's changes to 1 file?".to_string(),
                    None => format!("Undo the agent's changes to {files} files?"),
                };
                let (dialog, choice) = oxide_ui::kit::widgets::Dialog::show(
                    tree,
                    "Rollback",
                    &[what.as_str(), "Local History keeps what they are now."],
                    &["Rollback", "Cancel"],
                    0,
                    1,
                );
                self.rollback_confirm = Some((dialog, choice, chat, path));
            }
            CtxAct::Table(view, editors::TableAct::RenameColumn(col)) => {
                let at = anchor();
                let title = tree
                    .get_mut_quiet::<oxide_ui::kit::widgets::TableView>(view)
                    .map(|t| t.model().borrow().header(col))
                    .unwrap_or_default();
                let n = title.chars().count();
                self.file_prompt
                    .show_titled_with(tree, at, "Rename Column", "Title", &title, 0..n);
                self.file_prompt_for = Some(FilePrompt::RenameColumn(view, col));
            }
            CtxAct::Table(view, act) => self.run_table_act(tree, view, act),
            CtxAct::RenameSession(id, title) => {
                let at = anchor();
                let n = title.chars().count();
                self.file_prompt.show_titled_with(
                    tree,
                    at,
                    "Rename Session",
                    "Title",
                    &title,
                    0..n,
                );
                self.file_prompt_for = Some(FilePrompt::RenameSession(id));
            }
            CtxAct::DeleteSession(id, title) => {
                let what = format!("Delete the session \"{title}\"?");
                let (dialog, choice) = oxide_ui::kit::widgets::Dialog::show(
                    tree,
                    "Delete Session",
                    &[what.as_str(), "Its conversation can't be opened again."],
                    &["Delete", "Cancel"],
                    0,
                    1,
                );
                self.session_delete = Some((dialog, choice, id));
            }
        }
    }

    /// The name asked for, done (D-244): a file created (and opened), a
    /// folder made, or a file renamed (its open tabs following it).
    fn run_file_prompt(&mut self, tree: &mut WidgetTree, what: FilePrompt, name: &str) {
        if name.is_empty() {
            return;
        }
        // A kind of file's extension, if the name lacks it (D-426).
        let typed;
        let (what, name) = match what {
            FilePrompt::NewTyped(dir, ext) => {
                let suffix = format!(".{ext}");
                typed = if name.ends_with(&suffix) {
                    name.to_string()
                } else {
                    format!("{name}{suffix}")
                };
                (FilePrompt::NewFile(dir), typed.as_str())
            }
            other => (other, name),
        };
        match what {
            FilePrompt::NewFile(dir) => {
                let path = dir.join(name);
                if path.exists() {
                    self.notice = Some(format!("{name} already exists"));
                    return;
                }
                let made = path
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|_| std::fs::write(&path, ""));
                match made {
                    Ok(()) => {
                        if let Err(e) = self.open(tree, &path) {
                            self.notice = Some(format!("Can't open {name}: {e}"));
                        } else if let Some(d) = self.editors.active() {
                            tree.set_focus(Some(d.editor));
                        }
                    }
                    Err(e) => self.notice = Some(format!("Can't create {name}: {e}")),
                }
            }
            // Made a `NewFile` above.
            FilePrompt::NewTyped(..) => {}
            // Beside the repository, `<repo>-<branch>` (slashes as dashes).
            FilePrompt::NewWorktree => {
                let branch = name.trim().to_string();
                let repo = self.root_dir.clone();
                let folder = format!(
                    "{}-{}",
                    repo.file_name()
                        .map_or("repo".into(), |n| n.to_string_lossy()),
                    branch.replace('/', "-")
                );
                let path = repo.parent().unwrap_or(&repo).join(folder);
                self.git.run("Create Worktree", move |root| {
                    let p = path.to_string_lossy().into_owned();
                    oxide_git::cli::git(root, &["worktree", "add", "-b", &branch, &p])
                });
            }
            FilePrompt::SshSession => self.terminal.request_ssh(name),
            FilePrompt::NewDir(dir) => {
                if let Err(e) = std::fs::create_dir_all(dir.join(name)) {
                    self.notice = Some(format!("Can't create {name}: {e}"));
                }
            }
            FilePrompt::Rename(path) => {
                let Some(parent) = path.parent() else {
                    return;
                };
                let to = parent.join(name);
                self.start_move(tree, vec![(path, to)]);
            }
            FilePrompt::CopyAs(from, dir) => {
                let to = dir.join(name);
                if to.exists() {
                    self.notice = Some(format!("{name} already exists"));
                    return;
                }
                if let Err(e) = copy_recursively(&from, &to) {
                    self.notice = Some(format!("Can't copy: {e}"));
                }
            }
            FilePrompt::RenameSession(id) => self.agents.rename(&id, name),
            FilePrompt::RenameColumn(view, col) => {
                if let Some(t) = tree.get_mut::<oxide_ui::kit::widgets::TableView>(view) {
                    t.rename_column(col, name);
                }
            }
        }
    }

    /// Paste the project tree's cut or copied files into `dir` (D-248,
    /// D-251): cut ones move there (as Rename does), copied ones are
    /// copied; one whose name is taken is asked a name for (several: each
    /// gets a free one).
    fn paste_file(&mut self, tree: &mut WidgetTree, dir: &Path) {
        let Some((from, cut)) = self.file_clipboard.clone() else {
            return;
        };
        let from: Vec<PathBuf> = from.into_iter().filter(|p| p.exists()).collect();
        if from.is_empty() {
            self.file_clipboard = None;
            self.notice = Some("What was cut or copied isn't there any more".into());
            return;
        }
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
        if let Some(p) = from.iter().find(|p| dir.starts_with(p)) {
            let n = name(p).unwrap_or_default();
            self.notice = Some(format!("Can't put {n} inside itself"));
            return;
        }
        if cut {
            self.file_clipboard = None;
            self.move_into(tree, from, dir.to_path_buf());
            return;
        }
        if let [one] = from.as_slice()
            && let Some(n) = name(one)
            && dir.join(&n).exists()
        {
            let free = free_name(dir, &n);
            let f = tree.frame(self.editors.container);
            let at = oxide_render::Rect::new(f.x + f.w / 2.0 - 130.0, f.y + 8.0, 1.0, 1.0);
            let stem = if one.is_dir() {
                free.len()
            } else {
                stem_len(&free)
            };
            self.file_prompt
                .show_titled_with(tree, at, "Copy", "New name", &free, 0..stem);
            self.file_prompt_for = Some(FilePrompt::CopyAs(one.clone(), dir.to_path_buf()));
            return;
        }
        for p in from {
            let Some(n) = name(&p) else { continue };
            let to = if dir.join(&n).exists() {
                dir.join(free_name(dir, &n))
            } else {
                dir.join(&n)
            };
            if let Err(e) = copy_recursively(&p, &to) {
                self.notice = Some(format!("Can't copy {n}: {e}"));
            }
        }
    }

    /// Move files or folders, (from, to) (D-248): Rename, Paste after Cut,
    /// a drop in the project tree. Their open files are saved, then the
    /// language servers are asked for the edits a move needs (a module's
    /// `mod` line); the move happens when they've answered, or after
    /// [`MOVE_WAIT`] without.
    fn start_move(&mut self, tree: &mut WidgetTree, moves: Vec<(PathBuf, PathBuf)>) {
        if self.file_move.is_some() {
            self.notice = Some("Another move is under way".into());
            return;
        }
        let moves: Vec<(PathBuf, PathBuf)> = moves.into_iter().filter(|(a, b)| a != b).collect();
        for (from, to) in &moves {
            let name = to
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            if to.starts_with(from) {
                self.notice = Some(format!("Can't put {name} inside itself"));
                return;
            }
            if to.exists() {
                self.notice = Some(format!("{name} already exists"));
                return;
            }
        }
        if moves.is_empty() {
            return;
        }
        // Saved first: the move takes what's on screen with it.
        for (from, _) in &moves {
            self.editors.save_under(tree, from);
            for g in &mut self.other_groups {
                g.save_under(tree, from);
            }
        }
        // Languages' references to files follow (D-649).
        let refs = self.file_ref_edits(tree, &moves);
        let waiting = self.analysis.will_rename(&moves);
        if waiting.is_empty() {
            self.finish_move(tree, moves, refs);
            return;
        }
        let deadline = std::time::Instant::now() + MOVE_WAIT;
        // Woken then, if no answer comes.
        tree.invalidate_at(oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0), deadline);
        self.file_move = Some(FileMove {
            moves,
            waiting,
            edits: refs,
            deadline,
        });
    }

    /// What `moves` do to the languages' references to files (D-649:
    /// `#[path]`, `include_str!`), as an edit of the files that name them.
    fn file_ref_edits(
        &mut self,
        tree: &mut WidgetTree,
        moves: &[(PathBuf, PathBuf)],
    ) -> Vec<oxide_lsp::WorkspaceEdit> {
        let open = self.open_texts(tree);
        let read = |p: &Path| {
            open.get(p)
                .cloned()
                .or_else(|| oxide_text::read_text(p).ok().map(|(t, _)| t))
        };
        let mut edit = oxide_lsp::WorkspaceEdit::default();
        for m in &self.moves {
            let Some(f) = m.file_refs else { continue };
            for (path, new) in f(moves, &read) {
                let Some(old) = read(&path) else { continue };
                let (r, t) = change_signature::minimal_edit(&old, &new);
                edit.changes.push(oxide_lsp::FileChange::Edit {
                    uri: oxide_lsp::path_to_uri(&path),
                    version: None,
                    edits: vec![(
                        oxide_lsp::Range {
                            start: lsp_position(&old, r.start),
                            end: lsp_position(&old, r.end),
                        },
                        t,
                    )],
                });
            }
        }
        if edit.changes.is_empty() {
            Vec::new()
        } else {
            vec![edit]
        }
    }

    /// The servers' answers for the move under way; done when all have
    /// answered or the wait is over.
    fn poll_move(&mut self, tree: &mut WidgetTree) {
        let Some(m) = &mut self.file_move else {
            return;
        };
        for (s, id, edit) in std::mem::take(&mut self.analysis.will_rename_results) {
            if let Some(i) = m.waiting.iter().position(|&w| w == (s, id)) {
                m.waiting.remove(i);
                m.edits.extend(edit);
            }
        }
        if m.waiting.is_empty() || std::time::Instant::now() >= m.deadline {
            let m = self.file_move.take().unwrap();
            self.finish_move(tree, m.moves, m.edits);
        }
    }

    /// Make the servers' edits, then the moves (D-248). An open file
    /// stays open, following its file (its text, caret and undo kept),
    /// unless its extension changes (its language may): then it's opened
    /// again from there.
    fn finish_move(
        &mut self,
        tree: &mut WidgetTree,
        moves: Vec<(PathBuf, PathBuf)>,
        edits: Vec<oxide_lsp::WorkspaceEdit>,
    ) {
        let mut edited = Vec::new();
        for edit in &edits {
            let open: Vec<(PathBuf, WidgetId)> =
                self.all_docs().into_iter().map(|(e, p)| (p, e)).collect();
            let open_editor = |p: &Path| open.iter().find(|(q, _)| q == p).map(|(_, e)| *e);
            match workspace_edit::apply(tree, &self.analysis, &self.root_dir, &open_editor, edit) {
                Ok((_, editors)) => {
                    for e in editors {
                        self.analysis.completion.edited_for_user(tree, e);
                        self.params.edited_for_user(tree, e);
                        edited.push(e);
                    }
                }
                Err(e) => self.notice = Some(format!("References not updated: {e}")),
            }
        }
        // The edits to the moving files saved with them (else the file
        // watcher would see the moved file differ from its editor).
        if !edits.is_empty() {
            for (from, _) in &moves {
                self.editors.save_under(tree, from);
                for g in &mut self.other_groups {
                    g.save_under(tree, from);
                }
            }
        }
        let mut done = Vec::new();
        for (from, to) in moves {
            let in_place = from.is_dir() || from.extension() == to.extension();
            let closed = if in_place {
                Vec::new()
            } else {
                self.close_docs_under(tree, &from)
            };
            match std::fs::rename(&from, &to) {
                Ok(()) => {
                    let moved = |p: &Path| -> Option<PathBuf> {
                        let rest = p.strip_prefix(&from).ok()?;
                        Some(if rest.as_os_str().is_empty() {
                            to.clone()
                        } else {
                            to.join(rest)
                        })
                    };
                    if in_place {
                        self.retarget(tree, &moved);
                    }
                    for p in closed {
                        let p = moved(&p).unwrap_or(p);
                        if let Err(e) = self.open(tree, &p) {
                            self.notice = Some(format!("Can't open {}: {e}", p.display()));
                        }
                    }
                    done.push((from, to));
                }
                Err(e) => {
                    self.notice = Some(format!("Can't move: {e}"));
                    for p in closed {
                        let _ = self.open(tree, &p);
                    }
                }
            }
        }
        if !done.is_empty() {
            self.analysis.did_rename(&done);
            // Their Local History follows them (D-251).
            for (from, to) in &done {
                self.history.moved(from, to);
            }
        }
        // The edits saved too: the files on disk agree again (a build run
        // now, as rust-analyzer's check on save, sees `mod` lines that
        // name the moved files).
        for e in edited {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(e)
                && e.is_dirty()
            {
                e.save();
            }
        }
    }

    /// Everything that follows files by path, after a move (D-248): tabs
    /// in every group, which view is a document's primary, remembered
    /// folds, breakpoints; Git blame is asked again.
    fn retarget(&mut self, tree: &mut WidgetTree, moved: &dyn Fn(&Path) -> Option<PathBuf>) {
        self.editors.retarget(tree, moved);
        for g in &mut self.other_groups {
            g.retarget(tree, moved);
        }
        let rekey = |p: PathBuf| moved(&p).unwrap_or(p);
        self.primaries = std::mem::take(&mut self.primaries)
            .into_iter()
            .map(|(p, e)| (rekey(p), e))
            .collect();
        self.fold_memory = std::mem::take(&mut self.fold_memory)
            .into_iter()
            .map(|(p, f)| (rekey(p), f))
            .collect();
        self.blames.retain(|p, _| moved(p).is_none());
        // Recent Files and bookmarks follow (D-251).
        for p in &mut self.recent_files {
            if let Some(to) = moved(p) {
                *p = to;
            }
        }
        for (p, _) in &mut self.bookmarks {
            if let Some(to) = moved(p) {
                *p = to;
            }
        }
        let mut changed = Vec::new();
        for b in &mut self.debug.breakpoints.list {
            if let Some(to) = moved(&b.path) {
                b.path = to.clone();
                if !changed.contains(&to) {
                    changed.push(to);
                }
            }
        }
        for p in changed {
            self.debug.breakpoints_changed(&p);
        }
    }

    /// Delete (D-244): its open files closed (saved), then it goes to the
    /// Trash; never deleted outright.
    fn delete_path(&mut self, tree: &mut WidgetTree, path: &Path) {
        self.close_docs_under(tree, path);
        if !oxide_ui::move_to_trash(path) {
            self.notice = Some(format!(
                "Couldn't move {} to the Trash",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ));
        }
    }

    /// Close (saving) every tab, in every group, of a file at or under
    /// `path`; a group left empty goes. Their paths.
    fn close_docs_under(&mut self, tree: &mut WidgetTree, path: &Path) -> Vec<PathBuf> {
        let mut closed = Vec::new();
        for g in std::iter::once(&mut self.editors).chain(self.other_groups.iter_mut()) {
            for i in (0..g.docs.len()).rev() {
                if g.docs[i].path.starts_with(path) {
                    if !closed.contains(&g.docs[i].path) {
                        closed.push(g.docs[i].path.clone());
                    }
                    g.close(tree, i);
                }
            }
        }
        // Empty groups go (the current one last: another becomes current).
        let mut i = 0;
        while i < self.other_groups.len() {
            if self.other_groups[i].docs.is_empty() {
                let g = self.other_groups.remove(i);
                self.drop_group(tree, g);
            } else {
                i += 1;
            }
        }
        if self.editors.docs.is_empty() {
            self.remove_current_group(tree);
        }
        closed
    }

    /// The project tree's selected file and all its selected ones (D-251),
    /// while the tree has the focus (D-244).
    fn project_tree_selection(&self, tree: &mut WidgetTree) -> Option<(PathBuf, Vec<PathBuf>)> {
        let f = tree.focused()?;
        let v = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(f)?;
        (v.tree.root == self.root_dir).then(|| {
            (
                v.tree.root.join(v.tree.path(v.selected_node())),
                v.selected_paths(),
            )
        })
    }

    /// The project tree's view, wherever its tool window is: the Project
    /// tool window's (another window's tree may show the project's folder
    /// too, D-633), else any window's.
    fn project_tree_view(&self, tree: &mut WidgetTree) -> Option<WidgetId> {
        let windows = self.areas.iter().flat_map(|a| a.windows.iter());
        let project: Vec<WidgetId> = windows
            .clone()
            .filter(|w| w.0.0 == "toolwindow.project")
            .map(|w| w.1)
            .collect();
        let mut stack: Vec<WidgetId> = if project.is_empty() {
            windows.map(|w| w.1).collect()
        } else {
            project
        };
        while let Some(id) = stack.pop() {
            if tree
                .get_mut_quiet::<oxide_ui::tree::TreeView>(id)
                .is_some_and(|v| v.tree.root == self.root_dir)
            {
                return Some(id);
            }
            stack.extend(tree.children(id).iter().copied());
        }
        None
    }

    /// The editor with the keyboard focus, if one of the documents' has it.
    fn focused_editor(&self, tree: &WidgetTree) -> Option<WidgetId> {
        let f = tree.focused()?;
        self.all_docs()
            .into_iter()
            .any(|(e, _)| e == f)
            .then_some(f)
    }

    /// Extend or Shrink Selection (⌥↑/⌥↓, D-251): the next selection, from
    /// the word to each node around it (and the contents of brackets and
    /// quotes) from the syntax tree, else the line and the whole text;
    /// Shrink goes back the way Extend came. Handed to the editor for the
    /// action; false if there's nothing to do.
    fn prepare_extend(&mut self, tree: &mut WidgetTree, editor: WidgetId, grow: bool) -> bool {
        let primary = self
            .all_docs()
            .into_iter()
            .find(|(e, _)| *e == editor)
            .and_then(|(_, p)| self.primaries.get(&p).copied())
            .unwrap_or(editor);
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let sel = e.buffer.selected_range();
        // Still the selection Extend made: its way back holds.
        let ours = self
            .extended
            .as_ref()
            .is_some_and(|(id, _, made)| *id == editor && *made == sel);
        if !grow {
            let Some((_, back, _)) = self.extended.as_mut().filter(|_| ours) else {
                return false;
            };
            let Some(prev) = back.pop() else {
                return false;
            };
            if back.is_empty() {
                self.extended = None;
            } else if let Some(x) = self.extended.as_mut() {
                x.2 = prev.clone();
            }
            e.prepare_selection(prev);
            return true;
        }
        let rope = e.buffer.rope().clone();
        let bytes = rope.char_to_byte(sel.start)..rope.char_to_byte(sel.end);
        let mut steps: Vec<std::ops::Range<usize>> = self
            .syntax
            .selection_ranges(primary, bytes)
            .into_iter()
            .map(|r| rope.byte_to_char(r.start)..rope.byte_to_char(r.end))
            .collect();
        if sel.is_empty() {
            steps.insert(0, e.buffer.word_range(sel.start));
        }
        // Without a tree: the line's text, then everything.
        let line = rope.char_to_line(sel.start);
        let start = rope.line_to_char(line);
        steps.push(start..start + e.buffer.line_len(line));
        steps.push(0..rope.len_chars());
        let Some(next) = steps
            .into_iter()
            .filter(|r| r.start <= sel.start && r.end >= sel.end && *r != sel && !r.is_empty())
            .min_by_key(|r| r.len())
        else {
            return false;
        };
        match self.extended.as_mut().filter(|_| ours) {
            Some((_, back, made)) => {
                back.push(sel);
                *made = next.clone();
            }
            None => self.extended = Some((editor, vec![sel], next.clone())),
        }
        e.prepare_selection(next);
        true
    }

    /// Move Statement (⇧⌘↑/↓, D-251): the statement at the caret swaps
    /// with its sibling, from the syntax tree (`Some(true)`: handed to the
    /// editor; `Some(false)`: nothing to swap with). `None` without a tree.
    fn prepare_statement_move(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        down: bool,
    ) -> Option<bool> {
        let primary = self
            .all_docs()
            .into_iter()
            .find(|(e, _)| *e == editor)
            .and_then(|(_, p)| self.primaries.get(&p).copied())
            .unwrap_or(editor);
        self.syntax.grammar_name(primary)?;
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let rope = e.buffer.rope().clone();
        let line = rope.char_to_line(e.buffer.caret().min(rope.len_chars()));
        match self.syntax.statement_swap(primary, &rope, line, down) {
            Some((upper, lower)) => {
                e.prepare_swap(upper, lower);
                Some(true)
            }
            None => Some(false),
        }
    }

    /// Note the active file as the most recent (D-251).
    fn track_recent(&mut self) {
        let Some(path) = self.editors.active().map(|d| d.path.clone()) else {
            return;
        };
        if self.recent_files.first() != Some(&path) {
            self.recent_files.retain(|p| *p != path);
            self.recent_files.insert(0, path);
            self.recent_files.truncate(50);
        }
    }

    /// Toggle a bookmark on the caret's line (F3, D-251).
    fn toggle_bookmark(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        let Some(path) = self
            .all_docs()
            .into_iter()
            .find(|(e, _)| *e == editor)
            .map(|(_, p)| p)
        else {
            return;
        };
        // The editor's own (moved by edits) first.
        self.sync_bookmarks(tree);
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
        let mark = (path.clone(), line);
        match self.bookmarks.iter().position(|b| *b == mark) {
            Some(i) => {
                self.bookmarks.remove(i);
            }
            None => self.bookmarks.push(mark),
        }
        // Into the editors showing it now, so they don't hand back their
        // old ones.
        for (editor, p) in self.all_docs() {
            if p != path {
                continue;
            }
            let lines = self.bookmark_lines(&path);
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                let rects = e.set_bookmarks(lines);
                self.bookmarks_shown.insert(editor, e.buffer.version());
                for r in rects {
                    tree.invalidate(r);
                }
            }
        }
    }

    fn bookmark_lines(&self, path: &Path) -> Vec<usize> {
        let mut lines: Vec<usize> = self
            .bookmarks
            .iter()
            .filter(|(p, _)| p == path)
            .map(|(_, l)| *l)
            .collect();
        lines.sort_unstable();
        lines
    }

    /// Bookmarks into every editor showing their file, and back: an
    /// editor's follow its edits (D-251).
    fn sync_bookmarks(&mut self, tree: &mut WidgetTree) {
        let docs = self.all_docs();
        self.bookmarks_shown
            .retain(|e, _| docs.iter().any(|(d, _)| d == e));
        // A file's bookmarks are taken from one edited editor a frame (the
        // one whose edit moved them; other views of it follow).
        let mut taken: Vec<PathBuf> = Vec::new();
        for (editor, path) in docs {
            let mine = self.bookmark_lines(&path);
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            let version = e.buffer.version();
            let edited = self
                .bookmarks_shown
                .get(&editor)
                .is_some_and(|&v| v != version);
            let theirs = e.bookmarks().to_vec();
            if edited && theirs != mine && !taken.contains(&path) {
                self.bookmarks.retain(|(p, _)| *p != path);
                self.bookmarks
                    .extend(theirs.iter().map(|&l| (path.clone(), l)));
                taken.push(path);
            } else {
                let rects = e.set_bookmarks(mine);
                for r in rects {
                    tree.invalidate(r);
                }
            }
            self.bookmarks_shown.insert(editor, version);
        }
    }

    /// Recent Files (⌘E, D-251): the files shown lately, the previous one
    /// selected (Enter goes back to it).
    fn show_recent_files(&mut self, tree: &mut WidgetTree) {
        // Open tabs not yet shown count too, after those that were.
        for (_, p) in self.all_docs() {
            if !self.recent_files.contains(&p) {
                self.recent_files.push(p);
            }
        }
        self.recent_files.retain(|p| p.is_file());
        if self.recent_files.is_empty() {
            return;
        }
        let rows: Vec<list_popup::Row> = self
            .recent_files
            .iter()
            .map(|p| list_popup::Row {
                name: p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                detail: p
                    .parent()
                    .map(|d| d.strip_prefix(&self.root_dir).unwrap_or(d))
                    .map_or_else(String::new, |d| d.display().to_string()),
                icon: Some(self.file_icon(p)),
            })
            .collect();
        let targets = self
            .recent_files
            .iter()
            .map(|p| (p.clone(), None))
            .collect();
        self.show_list(tree, "Recent Files", rows, 1, targets);
    }

    /// Show All Bookmarks (⌘F3, D-251): each bookmark's file, line and
    /// code.
    fn show_bookmarks(&mut self, tree: &mut WidgetTree) {
        self.sync_bookmarks(tree);
        let mut marks = self.bookmarks.clone();
        marks.sort();
        if marks.is_empty() {
            return;
        }
        let open: Vec<(WidgetId, PathBuf)> = self.all_docs();
        let rows: Vec<list_popup::Row> = marks
            .iter()
            .map(|(p, line)| {
                let code = open
                    .iter()
                    .find(|(_, q)| q == p)
                    .and_then(|(e, _)| tree.get_mut_quiet::<EditorView>(*e))
                    .map(|e| e.buffer.line(*line))
                    .or_else(|| {
                        oxide_text::read_text(p)
                            .ok()
                            .and_then(|(t, _)| t.lines().nth(*line).map(str::to_string))
                    })
                    .unwrap_or_default();
                let name = p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                list_popup::Row {
                    name: format!("{name}:{}", line + 1),
                    detail: code.trim().to_string(),
                    icon: Some(self.file_icon(p)),
                }
            })
            .collect();
        let targets = marks.into_iter().map(|(p, l)| (p, Some(l))).collect();
        self.show_list(tree, "Bookmarks", rows, 0, targets);
    }

    fn show_list(
        &mut self,
        tree: &mut WidgetTree,
        title: &str,
        rows: Vec<list_popup::Row>,
        selected: usize,
        targets: Vec<(PathBuf, Option<usize>)>,
    ) {
        if let Some((p, _)) = self.list_popup.take() {
            p.close(tree);
        }
        let width = tree.root().map_or(1200.0, |r| tree.frame(r).w);
        let popup = list_popup::ListPopup::show(tree, title, rows, selected, width);
        self.list_popup = Some((popup, targets));
    }

    /// Recent Locations (⇧⌘E, D-587): the places you went and edited,
    /// each with its line of code; pressed again while it's open, only
    /// the ones you changed (IntelliJ's "Show changed only").
    fn show_recent_locations(&mut self, tree: &mut WidgetTree) {
        let again = self.list_popup.is_some() && self.recent_locations_open;
        let changed_only = again && !self.recent_changed_only;
        let places = self.nav.recent_places(changed_only);
        if places.is_empty() {
            return;
        }
        let open: Vec<(PathBuf, oxide_syntax::Rope)> = self
            .all_docs()
            .into_iter()
            .filter_map(|(editor, path)| {
                let e = tree.get_mut_quiet::<EditorView>(editor)?;
                Some((path, e.buffer.rope().clone()))
            })
            .collect();
        let line_of = |p: &navigation::Place| -> String {
            let text = match open.iter().find(|(q, _)| *q == p.path) {
                Some((_, rope)) => (p.line as usize)
                    .lt(&rope.len_lines())
                    .then(|| rope.line(p.line as usize).to_string()),
                None => std::fs::read_to_string(&p.path)
                    .ok()
                    .and_then(|t| t.lines().nth(p.line as usize).map(str::to_string)),
            };
            text.unwrap_or_default().trim().to_string()
        };
        let rows: Vec<list_popup::Row> = places
            .iter()
            .map(|p| list_popup::Row {
                name: line_of(p),
                detail: format!(
                    "{}:{}",
                    p.path
                        .strip_prefix(&self.root_dir)
                        .unwrap_or(&p.path)
                        .display(),
                    p.line + 1
                ),
                icon: Some(self.file_icon(&p.path)),
            })
            .collect();
        let targets = places
            .iter()
            .map(|p| (p.path.clone(), Some(p.line as usize)))
            .collect();
        let title = if changed_only {
            "Recently Changed Locations"
        } else {
            "Recent Locations"
        };
        self.show_list(tree, title, rows, 0, targets);
        self.recent_locations_open = true;
        self.recent_changed_only = changed_only;
    }

    /// Files the Project view asked to open or preview (D-587), and the
    /// editor tabs' clicks, in any group (that group becomes current).
    fn run_open_queues(&mut self, tree: &mut WidgetTree) {
        let previews: Vec<(PathBuf, bool)> =
            self.handle.preview_queue.borrow_mut().drain(..).collect();
        for (path, space) in previews {
            if space || self.settings.bool("editor.preview_tab") {
                self.preview(tree, &path);
            }
        }
        let queued: Vec<PathBuf> = self.handle.open_queue.borrow_mut().drain(..).collect();
        for path in queued {
            if let Err(e) = self.open(tree, &path) {
                set_label(
                    tree,
                    self.status_left,
                    format!("Can't open {}: {e}", path.display()),
                );
            }
        }
        // Tab clicks, in any group: that group becomes current.
        for g in 0..=self.other_groups.len() {
            let group = if g == 0 {
                &self.editors
            } else {
                &self.other_groups[g - 1]
            };
            let requests: Vec<TabRequest> = group.requests.borrow_mut().drain(..).collect();
            if requests.is_empty() {
                continue;
            }
            if g > 0 {
                self.switch_group(g - 1);
            }
            for r in requests {
                match r {
                    TabRequest::Select(i) => self.editors.select(tree, i),
                    // A pinned tab's button is its pin: it unpins (D-587).
                    TabRequest::Close(i) if self.editors.docs.get(i).is_some_and(|d| d.pinned) => {
                        self.editors.set_pinned(tree, i, false);
                    }
                    TabRequest::Close(i) => self.editors.close(tree, i),
                    TabRequest::Menu(i, pos) => self.show_tab_menu(tree, i, pos),
                    TabRequest::CloseAll => {
                        while let Some(last) = self.editors.docs.len().checked_sub(1) {
                            self.editors.close(tree, last);
                        }
                    }
                    TabRequest::Drag(d) => self.drag_tab(tree, d),
                    TabRequest::Reorder(..) => {}
                }
            }
            if self.editors.docs.is_empty() {
                self.remove_current_group(tree);
            }
            break;
        }
    }

    /// Next / Previous Method (⌃↓ / ⌃↑, D-587): the caret to the start
    /// of the next (or previous) function or container in the file, from
    /// its syntax tree. False with nothing that way.
    fn go_to_method(&mut self, tree: &mut WidgetTree, editor: WidgetId, down: bool) -> bool {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let rope = e.buffer.rope().clone();
        let at = rope.char_to_byte(e.buffer.caret());
        let starts = self.syntax.method_starts(editor, &rope);
        let Some(to) = next_stop(&starts, at, down) else {
            return false;
        };
        let to = rope.byte_to_char(to);
        if let Some(e) = tree.get_mut::<EditorView>(editor) {
            e.select_range(to..to);
        }
        true
    }

    /// Paste from History (⇧⌘V, D-587): what was copied in editors, newest
    /// first, each by its first line; the one chosen is pasted.
    fn show_paste_history(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        let history = oxide_editor::clipboard_history();
        if history.is_empty() {
            return false;
        }
        let rows = history
            .iter()
            .map(|t| {
                let lines = t.trim_end_matches('\n').lines().count();
                list_popup::Row {
                    name: t
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                    detail: if lines > 1 {
                        format!("{lines} lines")
                    } else {
                        String::new()
                    },
                    icon: None,
                }
            })
            .collect();
        let width = tree.root().map_or(1200.0, |r| tree.frame(r).w);
        let popup = list_popup::ListPopup::show(tree, "Paste from History", rows, 0, width);
        self.paste_popup = Some((popup, history, editor));
        true
    }

    /// Paste from History's choice: pasted in the editor it was asked in.
    fn run_paste_popup(&mut self, tree: &mut WidgetTree) {
        let Some((popup, texts, editor)) = &mut self.paste_popup else {
            return;
        };
        match popup.take(tree) {
            Ok(None) => {}
            Err(()) => self.paste_popup = None,
            Ok(Some(i)) => {
                let (text, editor) = (texts.get(i).cloned(), *editor);
                self.paste_popup = None;
                tree.set_focus(Some(editor));
                if let Some(text) = text
                    && let Some(e) = tree.get_mut::<EditorView>(editor)
                {
                    e.paste_text(&text);
                    let f = tree.frame(editor);
                    tree.invalidate(f);
                }
            }
        }
    }

    /// Recent Files' or Bookmarks' choice: open it (at the line).
    fn run_list_popup(&mut self, tree: &mut WidgetTree) {
        let Some((popup, targets)) = &mut self.list_popup else {
            return;
        };
        match popup.take(tree) {
            Ok(None) => {}
            Err(()) => {
                self.list_popup = None;
                self.recent_locations_open = false;
            }
            Ok(Some(i)) => {
                let target = targets.get(i).cloned();
                self.list_popup = None;
                self.recent_locations_open = false;
                if let Some((path, line)) = target {
                    self.jump(tree, &path, line.map(|l| (l as u32, 0)));
                }
            }
        }
    }

    /// A file's icon: its language's, else the generic one for its kind.
    fn file_icon(&self, path: &Path) -> oxide_render::Icon {
        language::icon_for_path(&self.file_icons.borrow(), path)
    }

    /// Several notices at once (servers that can't start, D-408): each
    /// into the Notifications window, the last in the status bar too.
    fn notify_all(&mut self, mut notices: Vec<String>) {
        let Some(last) = notices.pop() else {
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        for n in &notices {
            self.notifications.observe(Some(n), now);
        }
        self.notice = Some(last);
    }

    /// Select Opened File (D-241): the active editor's file in the project
    /// tree, its folders opened.
    fn select_opened_file(&mut self, tree: &mut WidgetTree) -> bool {
        let Some(path) = self.editors.active().map(|d| d.path.clone()) else {
            return false;
        };
        let mut stack: Vec<WidgetId> = self
            .areas
            .iter()
            .flat_map(|a| a.windows.iter().map(|w| w.1))
            .collect();
        while let Some(id) = stack.pop() {
            if let Some(v) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(id)
                && v.tree.root == self.root_dir
                && let Some(n) = v.tree.find(&path)
            {
                v.select_node(n);
                let f = tree.frame(id);
                tree.invalidate(f);
                return true;
            }
            stack.extend(tree.children(id).iter().copied());
        }
        false
    }

    /// Hide Active Tool Window (⇧⎋, D-241): the one holding the focus.
    fn hide_active_tool_window(&mut self, tree: &mut WidgetTree) -> bool {
        let Some(f) = tree.focused() else {
            return false;
        };
        for a in 0..self.areas.len() {
            if let Some(w) = self.areas[a].shown
                && self.area_visible(tree, a)
                && tree.is_descendant_or_self(f, self.areas[a].windows[w].1)
            {
                self.hide_area(tree, a);
                return true;
            }
        }
        false
    }

    /// How the Find window colours its results' code and shows files'
    /// icons (D-232): the languages' grammars and icons.
    fn set_usage_looks(&self) {
        let icons = self.editors.icons.clone();
        self.usages.set_looks(
            self.syntax.code_styler(),
            Rc::new(move |name: &str| language::icon_for_name(&icons, name)),
        );
    }

    /// The Find window (D-232): its preview follows the selection (a
    /// read-only editor, coloured once parsed on a worker, as Find in
    /// Files'), and without results it's unavailable: its stripe button
    /// hidden, and hidden if it was showing.
    fn run_find_window(&mut self, tree: &mut WidgetTree) {
        // Rerun (D-236): usages from where they were asked, or the search
        // again on a worker; either replaces the current tab.
        match self.usages.take_rerun() {
            Some(usages::Rerun::Usages {
                name,
                path,
                line,
                col,
            }) => {
                self.jump(tree, &path, Some((line, col)));
                if let Some(d) = self.editors.active() {
                    self.usages_for = Some(name);
                    self.pending_goto = Some((oxide_lsp::Goto::References, d.editor));
                }
            }
            Some(usages::Rerun::Occurrences(search)) => {
                let docs = self.all_docs();
                let open: std::collections::HashMap<PathBuf, ropey::Rope> = docs
                    .iter()
                    .filter_map(|(e, p)| {
                        tree.get_mut_quiet::<EditorView>(*e)
                            .map(|v| (p.clone(), v.buffer.rope().clone()))
                    })
                    .collect();
                let paths: Vec<PathBuf> = open.keys().cloned().collect();
                let current = self.editors.active().map(|d| d.path.clone());
                let index = &self.search;
                match find_in_files::files_for(
                    &search,
                    &self.root_dir,
                    &|| index.files(),
                    &paths,
                    current,
                ) {
                    Err(e) => self.notice = Some(e),
                    Ok(files) => {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let classify = self.syntax.classifier();
                        let waker = self.waker.clone();
                        let s = search.clone();
                        let _ = std::thread::Builder::new().name("find-rerun".into()).spawn(
                            move || {
                                let found =
                                    find_in_files::rerun_search(&s, &files, &open, Some(&classify));
                                let _ = tx.send(found);
                                if let Some(w) = waker {
                                    w.wake();
                                }
                            },
                        );
                        self.find_rerun = Some((search.query.text.clone(), search, rx));
                    }
                }
            }
            None => {}
        }
        if let Some((_, _, rx)) = &self.find_rerun
            && let Ok(found) = rx.try_recv()
            && let Some((name, search, _)) = self.find_rerun.take()
        {
            let docs = self.all_docs();
            let texts: Vec<(PathBuf, String)> = docs
                .iter()
                .filter_map(|(e, p)| {
                    tree.get_mut_quiet::<EditorView>(*e)
                        .map(|v| (p.clone(), v.buffer.text()))
                })
                .collect();
            let text_of = |p: &Path| match texts.iter().find(|(q, _)| q == p) {
                Some((_, t)) => Some(t.clone()),
                None => oxide_text::read_text(p).ok().map(|(t, _)| t),
            };
            let root = self.root_dir.clone();
            self.set_usage_looks();
            self.usages.show_titled(
                tree,
                usages::Kind::Occurrences,
                &name,
                found,
                &root,
                &text_of,
                false,
            );
            self.usages
                .set_rerun(tree, usages::Rerun::Occurrences(search));
        }
        if let Some(u) = self.usages.sync_preview(tree) {
            let e = self.preview_editor(tree, &u.path);
            self.usages.set_preview_editor(tree, e, &u);
        }
        self.apply_preview_parse(tree);
        self.sync_available(tree, &usages::Usages::action());
    }

    fn preview_action() -> Action {
        Action::new("toolwindow.preview")
    }

    /// Whether a tool window has anything to show (D-232): Find without
    /// results is unavailable. (Run was too, D-238, until D-239.)
    fn tool_window_available(&self, action: &Action) -> bool {
        // An inactive profile's windows are hidden (D-345).
        if !self.profile_window_shown(action) {
            return false;
        }
        // Run stays (D-239: its stripe button will be one the user can
        // choose to show), with "Nothing to show" without runs.
        if *action == usages::Usages::action() {
            self.usages.has_tabs()
        } else if *action == call_hierarchy::CallHierarchy::action() {
            // Call Hierarchy (D-596): once it has a function.
            self.call_hierarchy.has_root()
        } else if *action == agents::action() {
            // Agents (ADR 0014): only with an agent installed.
            self.agents.has_agents()
        } else if *action == Self::preview_action() {
            // Previews (D-352): while a profile has live previews.
            !self.editors.live.is_empty()
        } else {
            true
        }
    }

    fn sync_right_stripe(&self, tree: &mut WidgetTree) {
        let right = self.stripes[1];
        let (sep, spacer) = self.stripe_marks[1];
        let empty = tree
            .children(right)
            .iter()
            .all(|&b| b == sep || b == spacer || tree.is_hidden(b) || self.is_drag_mark(b));
        if tree.is_hidden(right) != empty {
            tree.set_hidden(right, empty);
            tree.set_needs_layout();
        }
    }

    /// An unavailable tool window's stripe button is hidden, and the
    /// window hides if it was showing.
    fn sync_available(&mut self, tree: &mut WidgetTree, action: &Action) {
        let has = self.tool_window_available(action);
        if let Some((a, w)) = self.find_tool_window(action) {
            let button = self.areas[a].windows[w].2;
            // A dragged button stays out of its stripe (D-435).
            let dragged = self.drag_gap.is_some_and(|(_, b)| b == button);
            if !dragged && tree.is_hidden(button) == has {
                tree.set_hidden(button, !has);
                self.sync_right_stripe(tree);
            }
            if !has && self.areas[a].shown == Some(w) && self.area_visible(tree, a) {
                self.hide_area(tree, a);
            }
        }
    }

    /// An editor tab's context menu (D-230, D-231), at the right-click:
    /// IntelliJ's, with the rows OxIDE does.
    fn show_tab_menu(&mut self, tree: &mut WidgetTree, i: usize, pos: (f32, f32)) {
        use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
        let Some(path) = self.editors.docs.get(i).map(|d| d.path.clone()) else {
            return;
        };
        if let Some((menu, ..)) = self.tab_menu.take() {
            tree.close_overlay(menu);
        }
        let n = self.editors.docs.len();
        let unmodified = self.editors.docs.iter().any(|d| {
            tree.get_mut_quiet::<EditorView>(d.editor)
                .is_some_and(|e| !e.buffer.is_modified())
        });
        let mut actions: Vec<TabMenu> = Vec::new();
        let mut row = |title: &str, m: TabMenu| {
            actions.push(m);
            MenuRow::new(title, actions.len() - 1)
        };
        let pinned = self.editors.docs[i].pinned;
        let any_pinned = self.editors.docs.iter().any(|d| d.pinned);
        let mut entries: Vec<MenuEntry> = vec![
            row(if pinned { "Unpin Tab" } else { "Pin Tab" }, TabMenu::Pin).into(),
            MenuEntry::Separator,
            row("Close", TabMenu::Close).keys("⌘W").into(),
            row("Close Other Tabs", TabMenu::CloseOthers)
                .enabled(n > 1)
                .into(),
            row("Close All Tabs", TabMenu::CloseAll).into(),
            row("Close All but Pinned", TabMenu::CloseAllButPinned)
                .enabled(any_pinned)
                .into(),
            row("Close Unmodified Tabs", TabMenu::CloseUnmodified)
                .enabled(unmodified)
                .into(),
        ];
        if i > 0 {
            entries.push(row("Close Tabs to the Left", TabMenu::CloseLeft).into());
        }
        if i + 1 < n {
            entries.push(row("Close Tabs to the Right", TabMenu::CloseRight).into());
        }
        let copy = vec![
            row("Absolute Path", TabMenu::CopyAbsolutePath).into(),
            row("Path From Project Root", TabMenu::CopyProjectPath).into(),
            row("File Name", TabMenu::CopyFileName).into(),
        ];
        let split = [
            row("Split Right", TabMenu::SplitRight).icon(oxide_ui::icons::split_right()),
            row("Split and Move Right", TabMenu::SplitMoveRight),
            row("Split Down", TabMenu::SplitDown).icon(oxide_ui::icons::split_down()),
            row("Split and Move Down", TabMenu::SplitMoveDown),
        ];
        let open_in = vec![row(editors::FILE_MANAGER, TabMenu::Reveal).into()];
        let history = vec![
            row("Show History", TabMenu::LocalHistory).into(),
            row("Revert to Revision…", TabMenu::LocalHistoryRevert).into(),
        ];
        entries.push(MenuEntry::Separator);
        entries.push(MenuRow::submenu("Copy Path/Reference…", copy).into());
        entries.push(MenuEntry::Separator);
        entries.extend(split.into_iter().map(MenuEntry::from));
        entries.push(MenuEntry::Separator);
        entries.push(MenuRow::submenu("Open In", open_in).into());
        entries.push(MenuEntry::Separator);
        entries.push(MenuRow::submenu("Local History", history).into());
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, pos, chosen.clone());
        self.tab_menu = Some((menu, chosen, path, actions));
    }

    /// Do what was chosen in a tab's menu, to that tab's file in the
    /// current group.
    fn run_tab_menu(&mut self, tree: &mut WidgetTree, choice: TabMenu, path: &Path) {
        let Some(i) = self.editors.position(path) else {
            return;
        };
        let n = self.editors.docs.len();
        if choice == TabMenu::Pin {
            let pinned = self.editors.docs[i].pinned;
            self.editors.set_pinned(tree, i, !pinned);
            return;
        }
        // Which tabs to close (from the end, so indices hold). Closing
        // others or a side keeps pinned tabs (D-587); Close All doesn't.
        let unpinned = |j: &usize| !self.editors.docs[*j].pinned;
        let closing: Vec<usize> = match choice {
            TabMenu::Close => vec![i],
            TabMenu::CloseOthers => (0..n).filter(|&j| j != i).filter(unpinned).collect(),
            TabMenu::CloseAll => (0..n).collect(),
            TabMenu::CloseAllButPinned => (0..n).filter(unpinned).collect(),
            TabMenu::CloseUnmodified => (0..n)
                .filter(unpinned)
                .filter(|&j| {
                    tree.get_mut_quiet::<EditorView>(self.editors.docs[j].editor)
                        .is_some_and(|e| !e.buffer.is_modified())
                })
                .collect(),
            TabMenu::CloseLeft => (0..i).filter(unpinned).collect(),
            TabMenu::CloseRight => (i + 1..n).filter(unpinned).collect(),
            _ => Vec::new(),
        };
        for &j in closing.iter().rev() {
            self.editors.close(tree, j);
        }
        if !closing.is_empty() {
            if self.editors.docs.is_empty() {
                self.remove_current_group(tree);
            }
            return;
        }
        match choice {
            TabMenu::SplitRight
            | TabMenu::SplitDown
            | TabMenu::SplitMoveRight
            | TabMenu::SplitMoveDown => {
                self.editors.select(tree, i);
                let editor = self.editors.docs[i].editor;
                let right = matches!(choice, TabMenu::SplitRight | TabMenu::SplitMoveRight);
                let direction = if right {
                    FlexDirection::Row
                } else {
                    FlexDirection::Column
                };
                if !self.split_editor(tree, direction) {
                    return;
                }
                // And Move: out of the group it was in (now the last of the
                // others; a tab that can't show twice moved already). That
                // group stays, empty, if it was its last tab (D-340).
                if matches!(choice, TabMenu::SplitMoveRight | TabMenu::SplitMoveDown)
                    && let Some(old) = self.other_groups.last_mut()
                    && let Some(j) = old.docs.iter().position(|d| d.editor == editor)
                {
                    old.close(tree, j);
                }
            }
            TabMenu::CopyAbsolutePath => oxide_ui::clipboard::set(&path.display().to_string()),
            TabMenu::CopyProjectPath => {
                let rel = path.strip_prefix(&self.root_dir).unwrap_or(path);
                oxide_ui::clipboard::set(&rel.display().to_string());
            }
            TabMenu::CopyFileName => {
                if let Some(name) = path.file_name() {
                    oxide_ui::clipboard::set(&name.to_string_lossy());
                }
            }
            TabMenu::Reveal => {
                oxide_ui::reveal_in_file_manager(path);
            }
            TabMenu::LocalHistory | TabMenu::LocalHistoryRevert => {
                self.editors.select(tree, i);
                let action = if choice == TabMenu::LocalHistory {
                    LOCAL_HISTORY
                } else {
                    LOCAL_HISTORY_REVERT
                };
                self.perform_action_without_cx(tree, &action);
            }
            _ => {}
        }
    }

    /// Local History (D-219): keep each file's text when it's first seen
    /// and whenever it's saved (any way: ⌘S, autosave, switching apps);
    /// act on a revision chosen: compare it with the text, or go back to
    /// it (one undo step).
    fn run_history(&mut self, tree: &mut WidgetTree) {
        let docs = self.all_docs();
        self.history_seen
            .retain(|e, _| docs.iter().any(|(d, _)| d == e));
        for (editor, path) in docs {
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            let Some(hash) = e.buffer.saved_hash() else {
                continue;
            };
            let label = match self.history_seen.get(&editor) {
                Some(&h) if h == hash => continue,
                Some(_) => "Saved",
                None => "Opened",
            };
            self.history_seen.insert(editor, hash);
            if e.buffer.is_modified() {
                continue;
            }
            let text = e.buffer.text();
            self.history.record(&path, &text, label);
        }
        let Some((rev, revert)) = self.history_choices.chosen(tree) else {
            return;
        };
        let Some(old) = self.history.text(&rev) else {
            self.notice = Some("That revision's text is gone".into());
            return;
        };
        if revert {
            let Some(editor) = self
                .all_docs()
                .into_iter()
                .find(|(_, p)| *p == rev.path)
                .map(|(e, _)| e)
            else {
                return;
            };
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                let len = e.buffer.len_chars();
                let caret = e.buffer.caret().min(old.chars().count());
                e.buffer.apply_edits(vec![(0..len, old)], caret);
                let f = tree.frame(editor);
                tree.invalidate(f);
            }
            self.notice = Some("Reverted to the revision (⌘Z undoes it)".into());
        } else {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_secs() as i64);
            let when = oxide_git::when(rev.time as i64, oxide_ui::local_utc_offset(), now);
            let path = rev.path.clone();
            self.open_diff(tree, &path, old, &format!("Local History: {when}"));
        }
    }

    /// Folds per file (D-214): a newly opened editor gets its file's
    /// remembered folds; any editor's fold change is remembered.
    fn remember_folds(&mut self, tree: &mut WidgetTree) {
        let docs = self.all_docs();
        self.fold_seen
            .retain(|e, _| docs.iter().any(|(d, _)| d == e));
        for (editor, path) in docs {
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            match self.fold_seen.get(&editor) {
                None => {
                    if let Some(f) = self.fold_memory.get(&path) {
                        e.restore_folds(f.clone());
                    }
                    // Soft wrap for the files the setting names (D-217).
                    let patterns = self.settings.text("editor.soft_wrap_files");
                    if name_matches(&path, &patterns) {
                        e.set_soft_wrap(true);
                    }
                    self.fold_seen.insert(editor, e.fold_generation());
                }
                Some(&g) if g != e.fold_generation() => {
                    self.fold_memory.insert(path, e.collapsed_lines());
                    self.fold_seen.insert(editor, e.fold_generation());
                }
                Some(_) => {}
            }
        }
    }

    /// Keep the Problems view on the active file's diagnostics.
    fn sync_problems(&mut self, tree: &mut WidgetTree) {
        let active = self.editors.active().map(|d| (d.editor, d.path.clone()));
        let diags = active
            .as_ref()
            .map_or(&[][..], |(e, _)| self.analysis.diagnostics_of(*e));
        // The Project scope (D-309): every file the server's checks
        // reported, with open files' own (current) diagnostics over them.
        let open: Vec<(WidgetId, PathBuf)> = self.all_docs();
        let analysis = &self.analysis;
        let project = || {
            let mut all = analysis.checked.clone();
            for (e, p) in &open {
                let d = analysis.diagnostics_of(*e);
                if d.is_empty() {
                    all.remove(p);
                } else {
                    all.insert(p.clone(), d.to_vec());
                }
            }
            all.into_iter().collect()
        };
        self.problems.sync(
            tree,
            active.as_ref().map(|(_, p)| p.as_path()),
            diags,
            self.analysis.diagnostics_generation,
            &self.root_dir,
            project,
        );
        // Its preview (D-445), as the Find window's.
        if let Some(place) = self.problems.sync_preview(tree) {
            let e = self.preview_editor(tree, &place.0);
            self.problems.set_preview_editor(tree, e, &place);
        }
        // Show Quick Fixes: go to the problem, then ⌥Enter's list there.
        if let Some((path, line, col)) = self.problems.take_quick_fix() {
            self.jump(tree, &path, Some((line, col)));
            if let Some(d) = self.editors.active()
                && d.path == path
            {
                self.pending_actions = Some(d.editor);
            }
        }
    }

    /// Apply a server's code action: its edit, then its command if it has
    /// one too (LSP's order); resolved first if its edit isn't known.
    fn apply_server_action(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        action: &oxide_lsp::CodeAction,
    ) {
        match &action.edit {
            Some(edit) => {
                self.apply_edit(tree, edit);
                self.after_action_edit(tree, action);
                self.analysis.run_command(action);
            }
            // A command that makes the edit itself (a refactoring's,
            // D-519): nothing to resolve.
            None if action.command().is_some() && action.raw.get("data").is_none() => {
                self.analysis.run_command(action);
            }
            None => self.analysis.resolve_code_action(tree, editor, action),
        }
    }

    /// ⌥Enter: list the actions that came back, and apply the chosen one
    /// (once its edit is known).
    fn run_intentions(&mut self, tree: &mut WidgetTree) {
        // The server's answer and the language's own, for the request.
        if let Some((editor, actions)) = self.analysis.actions_result.take()
            && let Some(c) = self.ctx_actions.as_mut()
            && c.editor == editor
        {
            c.server = Some(actions);
        }
        while let Ok((editor, version, found)) = self.native_found.1.try_recv() {
            if let Some(c) = self.ctx_actions.as_mut()
                && (c.editor, c.version) == (editor, version)
            {
                c.native = Some(found);
            }
        }
        if self
            .ctx_actions
            .as_ref()
            .is_some_and(|c| c.server.is_some() && c.native.is_some())
            && let Some(c) = self.ctx_actions.take()
        {
            let hide = c.hide.clone();
            let mut native = c.hints;
            native.extend(c.native.unwrap_or_default());
            let mut server = c.server.unwrap_or_default();
            // A refactoring's own (D-597).
            if let Some(r) = c.only {
                server.retain(|a| r.keeps(a));
            }
            let mut entries: Vec<intentions::Entry> = c
                .commands
                .into_iter()
                .map(intentions::Entry::Command)
                .collect();
            entries.extend(intentions::merge_hiding(
                server,
                native,
                &hide,
                &c.hide_titles,
            ));
            entries.extend(c.after.into_iter().map(intentions::Entry::Command));
            let current = tree
                .get_mut_quiet::<EditorView>(c.editor)
                .filter(|e| e.buffer.version() == c.version)
                .map(|e| e.caret_rect);
            match current {
                // Typed meanwhile: what was found is out of date.
                None => {}
                Some(_) if entries.is_empty() => {
                    self.notice = Some(c.empty.into());
                }
                // A dedicated refactoring with one way to do it: done
                // (IntelliJ's).
                Some(_)
                    if entries.len() == 1
                        && c.only.is_some_and(intentions::Refactoring::direct)
                        && matches!(entries[0], intentions::Entry::Server(_)) =>
                {
                    if let Some(intentions::Entry::Server(a)) = entries.into_iter().next() {
                        self.apply_server_action(tree, c.editor, &a);
                    }
                }
                Some(anchor) => {
                    // It replaces whatever popup was up (IntelliJ's).
                    self.analysis.completion.close(tree);
                    self.params.close(tree);
                    let uri = self.analysis.uri_of(c.editor);
                    let lang = language::file_ext(&c.path).unwrap_or_default();
                    self.intentions.show(
                        tree, c.editor, c.version, c.text, uri, lang, entries, anchor,
                    );
                }
            }
        }
        if self.intentions.is_open() {
            let styler = self.syntax.code_styler();
            self.intentions
                .sync_preview(tree, &mut self.analysis, &styler, self.waker.as_ref());
        }
        match self.intentions.chosen(tree) {
            Some(intentions::Chosen::Command(tag)) => self.run_ctx_command(tree, tag),
            Some(intentions::Chosen::Server(editor, action)) => {
                self.apply_server_action(tree, editor, &action);
            }
            Some(intentions::Chosen::Native(editor, version, i)) => {
                let rects = match tree.get_mut_quiet::<EditorView>(editor) {
                    Some(e) if e.buffer.version() == version => {
                        let edits = intentions::char_edits(&e.buffer.rope(), &i);
                        let rects = e.apply_edits_keeping_caret(edits);
                        // Where the intention puts it (Surround With's
                        // condition).
                        if let Some(at) = i.caret {
                            let rope = e.buffer.rope().clone();
                            let at = rope.byte_to_char(at.min(rope.len_bytes()));
                            e.buffer.set_caret(at, false);
                        }
                        rects
                    }
                    _ => {
                        self.notice = Some(format!("The file changed: “{}” not applied", i.title));
                        Vec::new()
                    }
                };
                for r in rects {
                    tree.invalidate(r);
                }
                // The caret moved too.
                if i.caret.is_some() {
                    let f = tree.frame(editor);
                    tree.invalidate(f);
                }
            }
            None => {}
        }
        // Rename: edit the name in place, then rename it everywhere.
        if let Some(target) = self.analysis.rename_target.take() {
            self.analysis.completion.close(tree);
            self.params.close(tree);
            self.intentions.close(tree);
            self.rename.start(tree, target);
        }
        if let Some((target, name)) = self.rename.finished(tree) {
            self.analysis.rename(tree, target.editor, target.at, &name);
        }
        if let Some(edit) = self.analysis.rename_edit.take() {
            self.apply_edit(tree, &edit);
        }
        if let Some(msg) = self.analysis.rename_error.take() {
            self.notice = Some(msg);
        }
        // Reformat Code: one undo step, the caret kept by a marker.
        if let Some((editor, edits)) = self.analysis.format_result.take() {
            if edits.is_empty() {
                self.notice = Some("Already formatted".into());
            }
            let rects = match tree.get_mut_quiet::<EditorView>(editor) {
                Some(e) if !edits.is_empty() => {
                    let edits = workspace_edit::char_edits(&e.buffer, &edits);
                    e.apply_edits_keeping_caret(edits)
                }
                _ => Vec::new(),
            };
            for r in rects {
                tree.invalidate(r);
            }
        }
        if let Some(msg) = self.analysis.format_error.take() {
            self.notice = Some(msg);
        }
        if let Some(action) = self.analysis.action_resolved.take() {
            match &action.edit {
                Some(edit) => {
                    self.apply_edit(tree, edit);
                    self.after_action_edit(tree, &action);
                    self.analysis.run_command(&action);
                }
                None if self.analysis.run_command(&action) => {}
                None => self.notice = Some(format!("“{}” made no change", action.title)),
            }
        }
        // What commands did (D-519): the servers' edits.
        for edit in std::mem::take(&mut self.analysis.applied_edits) {
            self.apply_edit(tree, &edit);
        }
        // Then the rename a server asks for in what it made (D-520: the
        // name of what was extracted), once the edit has reached it.
        if let Some((uri, (line, character))) = self.analysis.rename_at.take()
            && let Some((editor, _)) = self.analysis.open_doc(tree, &uri, None)
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            let rope = e.buffer.rope().clone();
            let at = analysis::char_at_utf16(&rope, oxide_lsp::Position { line, character });
            e.buffer.set_caret(at, false);
            let f = tree.frame(editor);
            tree.invalidate(f);
            self.pending_rename = Some(editor);
        }
        if let Some(msg) = self.analysis.command_error.take() {
            self.notice = Some(msg);
        }
    }

    /// After a code action's edit (D-600): an extraction's new name is
    /// renamed in place at once (IntelliJ's), as the server's snippet marks
    /// it; another action's caret goes where its snippet ends.
    fn after_action_edit(&mut self, tree: &mut WidgetTree, action: &oxide_lsp::CodeAction) {
        let Some((uri, at)) = action.edit.as_ref().and_then(|e| e.cursor.clone()) else {
            return;
        };
        let extraction = action
            .kind
            .as_deref()
            .is_some_and(|k| k.starts_with("refactor.extract"));
        if extraction {
            self.analysis.rename_at = Some((uri, (at.start.line, at.start.character)));
            return;
        }
        if let Some((editor, _)) = self.analysis.open_doc(tree, &uri, None)
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            let rope = e.buffer.rope().clone();
            let a = analysis::char_at_utf16(&rope, at.start);
            let b = analysis::char_at_utf16(&rope, at.end);
            e.buffer.set_caret(a, false);
            if b > a {
                e.buffer.set_caret(b, true);
            }
            let f = tree.frame(editor);
            tree.invalidate(f);
        }
    }

    /// Apply a language server's edit across files (D-095).
    fn apply_edit(&mut self, tree: &mut WidgetTree, edit: &oxide_lsp::WorkspaceEdit) {
        // All in one other file: open it, change it there, show the change.
        let active = self.editors.active().map(|d| d.path.clone());
        let go_to = workspace_edit::elsewhere(edit, active.as_deref())
            .filter(|(path, _)| path.starts_with(&self.root_dir));
        if let Some((path, _)) = &go_to {
            self.jump(tree, path, None);
        }
        let open: Vec<(PathBuf, WidgetId)> =
            self.all_docs().into_iter().map(|(e, p)| (p, e)).collect();
        let open_editor = |p: &Path| open.iter().find(|(q, _)| q == p).map(|(_, e)| *e);
        match workspace_edit::apply(tree, &self.analysis, &self.root_dir, &open_editor, edit) {
            Ok((files, editors)) => {
                // Made for the user, not typed: no completion or
                // Parameter Info from it.
                for e in editors {
                    self.analysis.completion.edited_for_user(tree, e);
                    self.params.edited_for_user(tree, e);
                }
                if files > 1 {
                    self.notice = Some(format!("Changed {files} files"));
                }
                // The caret at what was added (past leading blank lines).
                if let Some((_, at)) = go_to
                    && let Some(d) = self.editors.active()
                    && let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor)
                {
                    let (line, col) = {
                        let b = &e.buffer;
                        let mut c = b.char_at_utf16(at.line, at.character);
                        let rope = b.rope();
                        while c < rope.len_chars() && rope.char(c).is_whitespace() {
                            c += 1;
                        }
                        drop(rope);
                        b.utf16_position(c)
                    };
                    e.go_to(line, col);
                    let f = tree.frame(d.editor);
                    tree.invalidate(f);
                }
            }
            Err(msg) => self.notice = Some(msg),
        }
    }

    /// Hand semantic tokens from language servers to the syntax layer.
    fn apply_semantic(&mut self, tree: &mut WidgetTree) {
        for u in std::mem::take(&mut self.analysis.semantic) {
            self.syntax.last_semantic_ms = Some(u.ms);
            self.syntax.set_semantic(tree, u.editor, u.rows);
        }
        // Unused, inactive and deprecated code (D-598).
        for (editor, rows) in std::mem::take(&mut self.analysis.marks) {
            self.syntax.set_marks(tree, editor, rows);
        }
        self.run_auto_import(tree);
        self.run_change_signature(tree);
        self.run_move(tree);
        self.run_move_files(tree);
    }

    /// Auto-import (D-601): ask about the names the server couldn't
    /// resolve, and apply the single imports it offers.
    fn run_auto_import(&mut self, tree: &mut WidgetTree) {
        let on_the_fly = self.settings.bool("editor.auto_import.on_the_fly");
        let paste_mode = self.settings.text("editor.auto_import.paste");
        let on_paste = paste_mode != "never";
        for (editor, version, ranges) in std::mem::take(&mut self.analysis.unresolved) {
            let Some(path) = self.path_of(editor) else {
                continue;
            };
            let prefixes = language::import_titles(&self.imports, &path);
            // Pasted code in this document's views, taken either way.
            let views: Vec<WidgetId> = self
                .all_docs()
                .into_iter()
                .filter(|(_, p)| *p == path)
                .map(|(e, _)| e)
                .collect();
            let mut pasted: Vec<std::ops::Range<usize>> = Vec::new();
            for v in &views {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(*v)
                    && e.has_pasted()
                {
                    pasted.extend(e.take_pasted());
                }
            }
            if prefixes.is_empty() || ranges.is_empty() {
                continue;
            }
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            if e.buffer.version() != version {
                continue;
            }
            let rope = e.buffer.rope().clone();
            let caret = e.buffer.caret();
            let ai = &self.auto_import;
            let found: Vec<auto_import::Unresolved> = ranges
                .into_iter()
                .map(|r| {
                    let a = analysis::char_at_utf16(&rope, r.start);
                    let b = analysis::char_at_utf16(&rope, r.end);
                    let name = rope.slice(a..b.max(a)).to_string();
                    auto_import::Unresolved {
                        // Pasted now, or pasted before and still to do.
                        pasted: pasted.iter().any(|p| p.start <= a && b <= p.end)
                            || ai.was_pasted(editor, &name),
                        name,
                        range: r,
                        at_caret: a <= caret && caret <= b,
                    }
                })
                .collect();
            let names = auto_import::to_ask(&found, on_the_fly, on_paste, &|n| ai.tried(editor, n));
            if names.is_empty() {
                continue;
            }
            let Some(uri) = self.analysis.uri_of(editor) else {
                continue;
            };
            // Pasted code's, when asked about (D-606): offered first.
            let ai = &self.auto_import;
            let ask_user: std::collections::HashSet<String> = names
                .iter()
                .filter(|u| u.pasted && paste_mode == "ask" && !ai.approved(editor, &u.name))
                .map(|u| u.name.clone())
                .collect();
            self.auto_import
                .ask(&mut self.analysis, editor, version, &uri, names, &|u| {
                    ask_user.contains(&u.name)
                });
        }
        // Answers: the single imports, applied.
        let docs = self.all_docs();
        let versions: std::collections::HashMap<WidgetId, u64> = docs
            .iter()
            .filter_map(|(e, _)| Some((*e, tree.get_mut_quiet::<EditorView>(*e)?.buffer.version())))
            .collect();
        let prefixes: std::collections::HashMap<WidgetId, &'static [&'static str]> = docs
            .iter()
            .map(|(e, p)| (*e, language::import_titles(&self.imports, p)))
            .collect();
        let edits =
            self.auto_import
                .answered(&mut self.analysis, &|e| versions.get(&e).copied(), &|e| {
                    prefixes.get(&e).copied().unwrap_or(&[])
                });
        for (_, edit) in edits {
            self.apply_edit(tree, &edit);
        }
        self.run_import_dialog(tree);
    }

    /// Select Imports to Add (D-606): the offers for pasted code in a
    /// dialog; those ticked are approved and asked about again, to apply.
    fn run_import_dialog(&mut self, tree: &mut WidgetTree) {
        if self.import_dialog.is_none()
            && let Some((editor, offers)) = self.auto_import.take_offers()
        {
            let titles = offers.iter().map(|o| o.title.clone()).collect();
            let d = import_dialog::ImportDialog::show(tree, titles);
            self.import_dialog = Some((editor, d, offers));
        }
        let Some((editor, d, offers)) = &mut self.import_dialog else {
            return;
        };
        let Some(ticked) = d.sync(tree) else {
            return;
        };
        let (editor, offers) = (*editor, std::mem::take(offers));
        self.import_dialog = None;
        let chosen: Vec<auto_import::Offer> = ticked
            .into_iter()
            .filter_map(|i| offers.get(i).cloned())
            .collect();
        if chosen.is_empty() {
            return;
        }
        let names: Vec<String> = chosen.iter().map(|o| o.name.clone()).collect();
        self.auto_import.approve(editor, &names);
        // Asked again now, where they were, if the text is the same.
        let version = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| e.buffer.version());
        let Some(uri) = self.analysis.uri_of(editor) else {
            return;
        };
        let again: Vec<auto_import::Unresolved> = chosen
            .into_iter()
            .filter(|o| Some(o.version) == version)
            .map(|o| auto_import::Unresolved {
                name: o.name,
                range: o.range,
                pasted: true,
                at_caret: false,
            })
            .collect();
        if let Some(v) = version {
            self.auto_import
                .ask(&mut self.analysis, editor, v, &uri, again, &|_| false);
        }
    }

    /// Add profile actions and background tasks (D-070).
    pub fn add_profile_work(
        &mut self,
        actions: Vec<(Action, String, Option<String>)>,
        tasks: Vec<Box<dyn BackgroundTask>>,
    ) {
        self.profile_actions.extend(actions);
        self.tasks.extend(tasks.into_iter().map(|t| (t, None)));
    }

    /// Run markers (D-142): languages' runnables with their configuration
    /// types (ADR 0011)
    /// (`language::run_markers`).
    pub fn set_run_markers(&mut self, markers: Vec<(Vec<&'static str>, profile::RunMarkers)>) {
        self.run_markers = markers;
    }

    /// Languages' hierarchy finders, for the gutter's implements /
    /// implemented markers (D-482).
    /// Languages' own ⌥Enter intentions (D-505).
    pub fn set_intentions(&mut self, finders: Vec<language::IntentionContribution>) {
        self.intention_finders = finders;
    }

    /// ⌥Enter asked of the server (`asked`) and of the file's language's
    /// own intentions, found on a worker (D-506); or Surround With's and
    /// Unwrap/Remove's choices (D-507), in the same list. It shows once
    /// everything asked has answered.
    fn ask_intentions(&mut self, tree: &mut WidgetTree, editor: WidgetId, what: Ask) {
        let asked = matches!(what, Ask::Context { asked: true } | Ask::Refactor(_));
        let Some(path) = self.path_of(editor) else {
            return;
        };
        let ext = language::file_ext(&path).unwrap_or_default();
        let finder = self
            .intention_finders
            .iter()
            .find(|f| f.extensions.contains(&ext.as_str()))
            .cloned();
        let (find, empty): (Option<language::FindIntentions>, &'static str) = match what {
            Ask::Context { .. } => (
                finder.as_ref().map(|f| {
                    let (find, at) = (f.find.clone(), f.find_at.clone());
                    let path = path.clone();
                    let both: language::FindIntentions =
                        std::sync::Arc::new(move |text: &str, sel: std::ops::Range<usize>| {
                            let mut out = find(text, sel.clone());
                            if let Some(at) = &at {
                                out.extend(at(&path, text, sel));
                            }
                            out
                        });
                    both
                }),
                "No context actions here",
            ),
            Ask::Unwrap => (
                finder.as_ref().and_then(|f| f.unwrap.clone()),
                "Nothing to unwrap here",
            ),
            Ask::Refactor(r) => (None, r.empty()),
            Ask::Surround => {
                let templates = finder
                    .as_ref()
                    .map(|f| f.surround.clone())
                    .unwrap_or_default();
                let f: language::FindIntentions = std::sync::Arc::new(move |text, sel| {
                    crate::intentions_query::surround(text, sel, &templates)
                });
                (Some(f), "No Surround With templates for this file")
            }
        };
        // A failed test's quick fixes at the caret (D-631).
        self.ctx_commands.clear();
        let commands = if matches!(what, Ask::Context { .. }) {
            self.test_fix_commands(tree, editor)
        } else {
            Vec::new()
        };
        // Surround With's live templates after the language's own, as
        // IntelliJ's `SurroundWithHandler` lists them (D-646): "abbr.
        // description", then Configure Live Templates….
        let mut after = Vec::new();
        if matches!(what, Ask::Surround) {
            for i in self.live_templates.surrounding(tree, editor, &path) {
                let t = &self.live_templates.templates[i];
                let title = if t.description.trim().is_empty() {
                    t.name.clone()
                } else {
                    format!("{}. {}", t.name, t.description)
                };
                after.push(intentions::Command {
                    title,
                    icon: None,
                    preview: t.text.clone(),
                    tag: self.ctx_commands.len(),
                });
                self.ctx_commands.push(CtxCommand::LiveTemplate(editor, i));
            }
            if !after.is_empty() {
                after.push(intentions::Command {
                    title: "Configure Live Templates…".into(),
                    icon: None,
                    preview: String::new(),
                    tag: self.ctx_commands.len(),
                });
                self.ctx_commands.push(CtxCommand::ConfigureLiveTemplates);
            }
        }
        if find.is_none() && !asked && commands.is_empty() && after.is_empty() {
            self.notice = Some(match what {
                Ask::Context { .. } => "No language server for this file".into(),
                _ => empty.into(),
            });
            return;
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let rope = e.buffer.rope().clone();
        let sel = e.buffer.sel.range();
        let bytes = rope.char_to_byte(sel.start)..rope.char_to_byte(sel.end);
        let version = e.buffer.version();
        let text = rope.to_string();
        // The caret line's type hints the server can write in (D-533).
        let caret_line = rope.char_to_line(sel.start) as u32;
        let hints: Vec<language::Intention> = if matches!(what, Ask::Context { .. }) {
            let byte = |p: oxide_lsp::Position| {
                let at = e.buffer.char_at_utf16(p.line, p.character);
                rope.char_to_byte(at.min(rope.len_chars()))
            };
            self.analysis
                .hint_edits(editor, caret_line)
                .into_iter()
                .map(|(label, edits)| language::Intention {
                    id: "insert-hint",
                    title: format!(
                        "Specify type explicitly: {}",
                        label.trim_start_matches(':').trim()
                    ),
                    edits: edits
                        .into_iter()
                        .map(|(r, t)| (byte(r.start)..byte(r.end), t))
                        .collect(),
                    caret: None,
                })
                .collect()
        } else {
            Vec::new()
        };
        self.ctx_actions = Some(CtxActions {
            editor,
            version,
            text: text.clone(),
            path,
            server: (!asked).then(Vec::new),
            native: find.is_none().then(Vec::new),
            hints,
            commands,
            after,
            hide: finder
                .as_ref()
                .map(|f| f.hide_kinds.clone())
                .unwrap_or_default(),
            hide_titles: finder
                .as_ref()
                .map(|f| f.hide_titles.clone())
                .unwrap_or_default(),
            empty,
            only: match what {
                Ask::Refactor(r) => Some(r),
                _ => None,
            },
        });
        if let Some(f) = find {
            let tx = self.native_found.0.clone();
            let work = move || {
                let _ = tx.send((editor, version, f(&text, bytes)));
            };
            match self.waker.clone() {
                Some(w) => {
                    std::thread::spawn(move || {
                        work();
                        w.wake();
                    });
                }
                None => work(),
            }
        }
    }

    pub fn set_hierarchy(&mut self, finders: Vec<language::HierarchyContribution>) {
        self.hierarchy.set_finders(finders);
    }

    /// Languages' debug adapters (D-167).
    pub fn set_debugging(&mut self, adapters: Vec<language::DebugAdapter>) {
        self.debug.breakpoints.set_exception_filters(&adapters);
        self.debug.breakpoints.apply_settings(&self.settings);
        self.debug_adapters = adapters;
    }

    /// Run configuration types (ADR 0010): profiles' and the platform's.
    /// Loads the project's shared configurations.
    pub fn set_run_config_types(&mut self, types: Rc<Vec<run_configs::ConfigType>>) {
        self.run_configs.types = types;
        self.run_configs.root = self.root_dir.clone();
        self.load_run_configs(&serde_json::Value::Null);
    }

    /// The shared configurations (`.oxide/run.toml`), then `local` (the
    /// workspace state's).
    fn load_run_configs(&mut self, local: &serde_json::Value) {
        let shared = match std::fs::read_to_string(run_configs::shared_file(&self.root_dir)) {
            Ok(text) => run_configs::RunConfigs::parse_shared(&text, &self.root_dir)
                .unwrap_or_else(|e| {
                    self.notice = Some(format!("Can't read .oxide/run.toml: {e}"));
                    Vec::new()
                }),
            Err(_) => Vec::new(),
        };
        self.run_configs.load(shared, local);
    }

    /// Run a configuration (it becomes the selected one), after the steps
    /// before it launches (D-615); its settings page first if it says so
    /// (D-637).
    fn run_configuration(&mut self, name: &str) {
        if self.rerun_needs_asking(name) {
            self.rerun_ask_name = Some((name.to_string(), false));
            if let Some(w) = &self.waker {
                w.wake();
            }
            return;
        }
        self.launch_top(name, false, true);
    }

    /// Run it again in its own tab, as a Rerun does (the title bar's, the
    /// Run window's, the run widget list's): no question (D-642).
    fn rerun_configuration(&mut self, name: &str) {
        self.launch_top(name, false, true);
    }

    /// Would running it ask first (D-642)? IntelliJ's
    /// `restartRunProfile`: it doesn't allow multiple instances, a run of
    /// it is going, and Advanced Settings ▸ Run/Debug ▸ "Confirm rerun
    /// with process termination" is on.
    fn rerun_needs_asking(&mut self, name: &str) -> bool {
        self.settings.bool("run.confirm_rerun")
            && self
                .run_configs
                .get(name)
                .is_some_and(|c| !c.options.parallel && c.kind != run_configs::COMPOUND)
            && self.run.busy(name)
    }

    /// The question (D-642), IntelliJ's words: Stop and Rerun runs it
    /// (the running one stops as its tab is reused), Cancel leaves it.
    fn poll_rerun_ask(&mut self, tree: &mut WidgetTree) {
        if let Some((name, debug)) = self.rerun_ask_name.take() {
            if let Some(a) = self.rerun_ask.take() {
                tree.close_overlay(a.overlay);
            }
            let dont_ask: Rc<std::cell::Cell<bool>> = Rc::default();
            let d = dont_ask.clone();
            let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
                // A gap under the message, as IntelliJ's option row.
                let row = tree.add_child(
                    body,
                    oxide_ui::kit::widgets::Panel::new(oxide_ui::kit::taffy::Style {
                        padding: oxide_ui::kit::taffy::Rect {
                            left: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                            right: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                            top: oxide_ui::kit::taffy::LengthPercentage::length(10.0),
                            bottom: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                tree.add_child(
                    row,
                    oxide_ui::kit::widgets::Toggle::new(
                        "Do not show this dialog in the future",
                        false,
                    )
                    .on_change(move |_, on| d.set(on)),
                );
            });
            let message = format!("\u{2018}{name}\u{2019} is not allowed to run in parallel.");
            let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show_with(
                tree,
                &format!("Process \u{2018}{name}\u{2019} Is Running"),
                &[&message, "Would you like to stop the running one?"],
                Some(content),
                &["Stop and Rerun", "Cancel"],
                0,
                1,
            );
            self.rerun_ask = Some(RerunAsk {
                overlay,
                choice,
                name,
                debug,
                dont_ask,
            });
            return;
        }
        let Some(a) = &self.rerun_ask else {
            return;
        };
        let Some(c) = a.choice.get() else {
            return;
        };
        let a = self.rerun_ask.take().expect("asked");
        tree.close_overlay(a.overlay);
        if c == 0 {
            // Only on Stop and Rerun, as IntelliJ's
            // `shouldSaveOptionsOnCancel() = false`.
            if a.dont_ask.get() {
                self.settings.set(
                    "run.confirm_rerun",
                    Some(serde_json::Value::Bool(false)),
                    settings::Scope::Global,
                );
                self.save_settings();
            }
            if a.debug {
                // The run gives way to the debug session.
                self.run.stop_named(tree, &a.name);
                self.debug_now_after_steps(tree, &a.name);
            } else {
                self.rerun_configuration(&a.name);
            }
        }
    }

    /// Debug a configuration, after the steps before it launches (D-615).
    fn debug_configuration(&mut self, tree: &mut WidgetTree, name: &str) {
        // Running already: asked first, as a run is (D-642).
        if self.rerun_needs_asking(name) {
            self.rerun_ask_name = Some((name.to_string(), true));
            if let Some(w) = &self.waker {
                w.wake();
            }
            return;
        }
        self.debug_now_after_steps(tree, name);
    }

    /// Debug it, after its steps before launch, without asking.
    fn debug_now_after_steps(&mut self, tree: &mut WidgetTree, name: &str) {
        if self.launch_top(name, true, true) {
            self.debug_now(tree, name);
        }
    }

    /// A launch asked for (not a step of another): when the configuration
    /// says "Show the run/debug configuration settings before start" (and
    /// `ask`), Edit Configurations opens at it first and it launches on
    /// OK, Run or Debug there (D-637), as IntelliJ's. True when it's to be
    /// debugged now (no steps).
    fn launch_top(&mut self, name: &str, debug: bool, ask: bool) -> bool {
        if ask
            && self
                .run_configs
                .get(name)
                .is_some_and(|c| c.options.show_page)
        {
            self.run_configs.selected = Some(name.to_string());
            self.launch_editing = Some((name.to_string(), debug));
            self.launch_edit_open = true;
            if let Some(w) = &self.waker {
                w.wake();
            }
            return false;
        }
        self.launch(name, debug, &mut Vec::new(), None)
    }

    /// Launch `name` once its steps before launch are done (D-615): with
    /// none, says so (true) for the caller to launch it now (`run` is
    /// started here); else they go as builds, runs and commands from
    /// `advance_launch`, each waited for. A compound launches each of its
    /// configurations so (D-617). `seen`: the configurations whose launch
    /// led here (a compound's, or those it's a step of, D-637), so one
    /// that holds itself stops; `parent`: the launch it's a step of.
    fn launch(
        &mut self,
        name: &str,
        debug: bool,
        seen: &mut Vec<String>,
        parent: Option<u64>,
    ) -> bool {
        let Some(c) = self.run_configs.get(name).cloned() else {
            return false;
        };
        if seen.contains(&c.name) {
            return false;
        }
        seen.push(c.name.clone());
        if c.kind == run_configs::COMPOUND {
            // One debug session at a time: a compound runs (D-617).
            if debug {
                self.notice = Some("Compound configurations can't be debugged yet".into());
                return false;
            }
            let members = run_configs::members(&c.values);
            if members.is_empty() {
                self.notice = Some(format!("\u{201c}{}\u{201d} has nothing to run", c.name));
            }
            for m in members {
                self.launch(&m, false, &mut seen.clone(), parent);
            }
            // The compound stays the title bar's.
            self.run_configs.selected = seen.first().cloned();
            return false;
        }
        // What the title bar keeps: this, or the compound (or the
        // configuration) whose launch this is part of.
        let select = seen.first().cloned().unwrap_or_else(|| c.name.clone());
        self.run_configs.selected = Some(select.clone());
        let steps = self.run_configs.before_launch(&c);
        if steps.is_empty() {
            if !debug {
                self.run_now(name);
                self.run_configs.selected = Some(select);
            }
            return true;
        }
        // Launching it again: the last launch of it gives way.
        self.launching.retain(|l| l.name != c.name);
        self.launch_seq += 1;
        self.launching.push(Launching {
            id: self.launch_seq,
            name: name.to_string(),
            debug,
            steps: steps.into(),
            waiting: None,
            select,
            chain: seen.clone(),
            parent,
        });
        if let Some(w) = &self.waker {
            w.wake();
        }
        false
    }

    /// Each launch's next step, unless it waits for one (D-615); at the
    /// end, the configuration itself.
    fn advance_launch(&mut self, tree: &mut WidgetTree) {
        // By id: a step's launch may add launches (advanced at once too),
        // or end others.
        let mut done: Vec<u64> = Vec::new();
        while let Some(id) = self
            .launching
            .iter()
            .map(|l| l.id)
            .find(|id| !done.contains(id))
        {
            done.push(id);
            if self.advance_one(tree, id) {
                self.launching.retain(|l| l.id != id);
            }
        }
    }

    /// Launch `id`'s steps on; true once it's done with (launched or
    /// given up).
    fn advance_one(&mut self, tree: &mut WidgetTree, id: u64) -> bool {
        loop {
            let Some(k) = self.launching.iter().position(|l| l.id == id) else {
                return true;
            };
            match &self.launching[k].waiting {
                Some(LaunchWait::Build) => return false,
                Some(LaunchWait::Runs(names)) => {
                    let names = names.clone();
                    // Still on its own steps, or running.
                    if names.iter().any(|n| {
                        self.run.busy(n)
                            || self
                                .launching
                                .iter()
                                .any(|l| l.parent == Some(id) && l.name == *n)
                    }) {
                        return false;
                    }
                    // Each must have ended with exit code 0 (IntelliJ's
                    // `processTerminated`: `exitCode == 0`).
                    if let Some(bad) = names
                        .iter()
                        .find(|n| self.run.exit_code(n) != Some(Some(0)))
                    {
                        let why = format!("\u{201c}{bad}\u{201d} didn't end with exit code 0");
                        self.fail_launch(id, &why);
                        return true;
                    }
                    self.launching[k].waiting = None;
                }
                None => {}
            }
            let l = &mut self.launching[k];
            let (name, debug) = (l.name.clone(), l.debug);
            let Some(step) = l.steps.pop_front() else {
                let select = l.select.clone();
                if debug {
                    self.debug_now(tree, &name);
                } else {
                    self.run_now(&name);
                }
                self.run_configs.selected = Some(select);
                return true;
            };
            let purpose = builds::Purpose::BeforeLaunch(id);
            match step {
                run_configs::BeforeLaunch::Build => {
                    let Some(c) = self.run_configs.get(&name).cloned() else {
                        return true;
                    };
                    // A type that doesn't build: nothing to do.
                    if let Ok(b) = self.run_configs.build_command(&self.root_dir, &c) {
                        self.start_build(b, purpose);
                        self.launching[k].waiting = Some(LaunchWait::Build);
                    }
                }
                run_configs::BeforeLaunch::BuildProject => {
                    if let Some(b) = self.project_builds.iter().find_map(|b| b(&self.settings)) {
                        self.start_build(b, purpose);
                        self.launching[k].waiting = Some(LaunchWait::Build);
                    }
                }
                run_configs::BeforeLaunch::Run(other) => {
                    // Another configuration, launched after its own steps
                    // (IntelliJ's `RunConfigurationBeforeRunProvider` runs
                    // it as any launch); one already in this chain would
                    // be a cycle, and a missing one is skipped (IDEA-155476).
                    let chain = self.launching[k].chain.clone();
                    let Some(o) = self.run_configs.get(&other).cloned() else {
                        continue;
                    };
                    if chain.contains(&o.name) {
                        continue;
                    }
                    let names = if o.kind == run_configs::COMPOUND {
                        run_configs::members(&o.values)
                            .into_iter()
                            .filter(|m| !chain.contains(m))
                            .collect()
                    } else {
                        vec![o.name.clone()]
                    };
                    for n in &names {
                        let mut seen = chain.clone();
                        self.launch(n, false, &mut seen, Some(id));
                    }
                    let select = self
                        .launching
                        .iter()
                        .find(|l| l.id == id)
                        .map(|l| l.select.clone());
                    self.run_configs.selected = select;
                    if let Some(l) = self.launching.iter_mut().find(|l| l.id == id) {
                        l.waiting = Some(LaunchWait::Runs(names));
                    }
                }
                run_configs::BeforeLaunch::Command(line) => {
                    // IntelliJ's external tool: a Run tab of its own,
                    // waited for.
                    let mut args = run_configs::split_args(&line);
                    if args.is_empty() {
                        continue;
                    }
                    let program = args.remove(0);
                    self.run.start(
                        profile::RunConfig {
                            name: line.clone(),
                            program,
                            args,
                            cwd: self.root_dir.clone(),
                            ..Default::default()
                        },
                        None,
                    );
                    self.launching[k].waiting = Some(LaunchWait::Runs(vec![line]));
                }
                run_configs::BeforeLaunch::Browser(url) => {
                    // IntelliJ's Launch Web Browser: opened, not waited for.
                    if !url.trim().is_empty() {
                        oxide_ui::open_url(url.trim());
                    }
                }
            }
        }
    }

    /// A launch gives up (D-615): a step failed. The launch it's a step
    /// of gives up too (D-637), and the outermost says why.
    fn fail_launch(&mut self, id: u64, why: &str) {
        let Some(k) = self.launching.iter().position(|l| l.id == id) else {
            return;
        };
        let l = self.launching.remove(k);
        // Launches that were its steps go too.
        let children: Vec<u64> = self
            .launching
            .iter()
            .filter(|c| c.parent == Some(id))
            .map(|c| c.id)
            .collect();
        self.launching.retain(|c| !children.contains(&c.id));
        match l.parent {
            Some(p) if self.launching.iter().any(|x| x.id == p) => self.fail_launch(p, why),
            _ => {
                self.notice = Some(format!(
                    "\u{201c}{}\u{201d} didn't launch: a step before it failed ({why})",
                    l.name
                ));
            }
        }
    }

    /// A build ended: a launch waiting on it goes on, or stops if it
    /// failed (D-615), as IntelliJ's.
    fn launch_build_done(&mut self, tree: &mut WidgetTree, f: &builds::Finished) {
        let builds::Purpose::BeforeLaunch(id) = f.purpose else {
            return;
        };
        let Some(k) = self.launching.iter().position(|l| l.id == id) else {
            return;
        };
        if f.ok {
            self.launching[k].waiting = None;
            self.advance_launch(tree);
        } else {
            self.fail_launch(id, "the build failed");
        }
    }

    /// Run a configuration now (it becomes the selected one), as its
    /// options say (D-637: the Run window opened or focused, another tab
    /// for another instance).
    fn run_now(&mut self, name: &str) {
        let Some(c) = self.run_configs.get(name).cloned() else {
            return;
        };
        self.run_configs.selected = Some(c.name.clone());
        // A test run reads its output into the test tree (D-185).
        let format = self
            .run_configs
            .kind(&c.kind)
            .and_then(|t| t.tests)
            .and_then(|f| f(&c.values));
        let options = run::StartOptions {
            activate: c.options.activate,
            focus: c.options.focus,
            parallel: c.options.parallel,
        };
        match self.run_configs.command(&self.root_dir, &c) {
            Ok(cmd) => self.run.start_with(cmd, format, options),
            Err(e) => self.notice = Some(e),
        }
    }

    /// Run Anything (⌃⌃, D-618), IntelliJ's: type a command line, or pick
    /// one: the command lines run before, the tools' commands (a word
    /// typed shows what it suggests), then the configurations. Enter on
    /// what's typed (when nothing matches, or on the last row) runs it.
    fn show_run_anything(&mut self, tree: &mut WidgetTree, typed: &str) {
        // Other projects opened lately (D-639), newest first.
        self.anything_projects = state::recent()
            .into_iter()
            .filter(|p| *p != self.root_dir)
            .collect();
        let mut rows = self.anything_rows(typed);
        rows.push((
            oxide_ui::kit::widgets::PopupItem {
                label: "Run the command typed".into(),
                icon: Some(oxide_ui::icons::run_run().clone()),
                detail: "⇧⏎ to debug".into(),
                ..Default::default()
            },
            Anything::Typed,
        ));
        let w = tree.frame(tree.root().expect("a root"));
        let anchor = oxide_render::Rect::new(w.x + w.w / 2.0 - 160.0, w.y + w.h * 0.22, 1.0, 1.0);
        self.anything.show_searchable(
            tree,
            anchor,
            rows,
            None,
            oxide_ui::kit::Placement::Below,
            "Run a command or configuration",
            1,
        );
        self.anything_typed = typed.to_string();
        if !typed.is_empty() {
            self.anything.set_typed(tree, typed);
        }
    }

    /// Run Anything's rows for what's typed (D-618, D-639), as IntelliJ's
    /// groups: a tool's completions of the line typed (its commands, then
    /// a command's options, then an option's values: `cargo run --bin `
    /// lists the binaries), the command lines run before, the tools'
    /// suggestions, the configurations, then the recent projects.
    fn anything_rows(&self, typed: &str) -> Vec<(oxide_ui::kit::widgets::PopupItem, Anything)> {
        let mut rows: Vec<(oxide_ui::kit::widgets::PopupItem, Anything)> = Vec::new();
        let icon_of = |wb: &Self, line: &str| {
            wb.anything_request(line)
                .and_then(|r| wb.run_configs.kind(&r.kind))
                .and_then(|t| t.icon.clone())
        };
        let mut seen: Vec<String> = Vec::new();
        let line_row = |rows: &mut Vec<_>, seen: &mut Vec<String>, line: String, detail: &str| {
            if seen.contains(&line) {
                return;
            }
            seen.push(line.clone());
            rows.push((
                oxide_ui::kit::widgets::PopupItem {
                    label: line.clone(),
                    icon: icon_of(self, &line),
                    detail: detail.into(),
                    ..Default::default()
                },
                Anything::Command(line),
            ));
        };
        let t = typed.trim_start();
        for p in &self.run_anything {
            let Some(complete) = &p.complete else {
                continue;
            };
            if t.starts_with(p.word) || (!t.trim().is_empty() && p.word.starts_with(t.trim())) {
                for line in complete(t) {
                    line_row(&mut rows, &mut seen, line, "");
                }
            }
        }
        for line in &self.anything_recent {
            line_row(&mut rows, &mut seen, line.clone(), "recent");
        }
        for p in &self.run_anything {
            for line in (p.suggestions)() {
                line_row(&mut rows, &mut seen, line, "");
            }
        }
        for c in &self.run_configs.list {
            let mut item = self.config_item(c, c.name.clone());
            if item.detail.is_empty() {
                item.detail = "configuration".into();
            }
            rows.push((item, Anything::Configuration(c.name.clone())));
        }
        for path in &self.anything_projects {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            rows.push((
                oxide_ui::kit::widgets::PopupItem {
                    label: name,
                    icon: Some(oxide_ui::icons::folder().clone()),
                    detail: welcome::recent::tilde(path),
                    ..Default::default()
                },
                Anything::Project(path.clone()),
            ));
        }
        rows
    }

    /// Run Anything's rows follow what's typed (D-639): a tool's
    /// completions change with each word.
    fn run_anything_typing(&mut self, tree: &mut WidgetTree) {
        if !self.anything.is_open() {
            return;
        }
        let typed = self.anything.typed();
        if typed == self.anything_typed {
            return;
        }
        self.anything_typed = typed.clone();
        let rows = self.anything_rows(&typed);
        self.anything.set_choices(tree, rows);
    }

    /// A tool's configuration for a command line starting with its word
    /// (D-618).
    fn anything_request(&self, line: &str) -> Option<profile::RunRequest> {
        let word = line.split_whitespace().next()?;
        self.run_anything
            .iter()
            .filter(|p| p.word == word)
            .find_map(|p| (p.configuration)(line))
    }

    /// Run Anything's choice (D-618): a configuration runs; a command line
    /// runs as its tool's temporary configuration, else as a program.
    fn run_anything_choice(&mut self, tree: &mut WidgetTree) {
        let Some(choice) = self.anything.chosen(tree) else {
            return;
        };
        // Shift+Enter debugs (D-639), as IntelliJ's Run Anything.
        let debug = self.anything.chosen_with_shift();
        let line = match choice {
            Anything::Configuration(n) if debug => return self.debug_configuration(tree, &n),
            Anything::Configuration(n) => return self.run_configuration(&n),
            Anything::Project(path) => return self.open_project(&path),
            Anything::Command(line) => line,
            Anything::Typed => self.anything.typed(),
        };
        let line = line.trim().to_string();
        if line.is_empty() {
            return;
        }
        self.anything_recent.retain(|l| *l != line);
        self.anything_recent.insert(0, line.clone());
        self.anything_recent.truncate(10);
        let name = match self.anything_request(&line) {
            Some(r) => self.run_configs.temporary(&r.kind, &r.name, r.values),
            None => {
                let mut args = run_configs::split_args(&line);
                let program = args.remove(0);
                let values = run_configs::Values::from([
                    ("program".to_string(), program),
                    ("args".to_string(), run_configs::join_args(&args)),
                    (run_configs::CWD.to_string(), String::new()),
                ]);
                self.run_configs.temporary("program", &line, values)
            }
        };
        if debug {
            self.debug_configuration(tree, &name);
        } else {
            self.run_configuration(&name);
        }
    }

    /// Build ▸ Build Project (⌘F9, D-614): the first active profile's
    /// build of the project.
    fn build_project(&mut self) {
        match self.project_builds.iter().find_map(|b| b(&self.settings)) {
            Some(b) => self.start_build(b, builds::Purpose::Asked),
            None => self.notice = Some("Nothing builds this project".into()),
        }
    }

    /// Build ▸ Build Selected Configuration (D-614): the title bar's
    /// configuration, built without running.
    fn build_selected_configuration(&mut self) {
        let Some(c) = self.run_configs.current().cloned() else {
            self.notice = Some("No configuration selected".into());
            return;
        };
        match self.run_configs.build_command(&self.root_dir, &c) {
            Ok(b) => self.start_build(b, builds::Purpose::Asked),
            Err(e) => self.notice = Some(e),
        }
    }

    /// Start a build (D-614): its output in the Build window's Build
    /// Output tab.
    fn start_build(&mut self, b: builds::BuildCommand, purpose: builds::Purpose) {
        let Some(w) = self.waker.clone() else {
            return;
        };
        self.build_shown = false;
        self.builder
            .start(b, purpose, std::sync::Arc::new(move || w.wake()));
    }

    /// A build's progress into the Build window (shown when it starts, as
    /// IntelliJ shows it); when it fails, the first error in the editor
    /// (the setting, IntelliJ's "Automatically show first error in
    /// editor"). Messages opened and fixes chosen in the window.
    fn run_builds(&mut self, tree: &mut WidgetTree) {
        let (events, done) = self.builder.poll();
        if !events.is_empty() {
            self.build.apply(tree, events);
            if !self.build_shown {
                self.build_shown = true;
                self.show_tool_window(tree, &build::action(), false);
            }
        }
        for f in done {
            if !f.ok {
                crate::sounds::event(crate::sounds::SoundEvent::RunFailed);
                if self.settings.bool("build.show_first_error")
                    && let Some(m) = f.first_error()
                    && let Some(file) = m.file.clone()
                {
                    self.jump(tree, &file, Some((m.line as u32, m.col as u32)));
                }
            }
            self.launch_build_done(tree, &f);
        }
        for (file, line, col) in self.build.take_opens() {
            self.jump(tree, &file, Some((line as u32, col as u32)));
        }
        for fix in self.build.take_fixes() {
            self.apply_build_fix(tree, &fix);
        }
    }

    /// Apply a compiler's fix (D-614): its edits, by file, to the text as
    /// it is now (open editors' or the files').
    fn apply_build_fix(&mut self, tree: &mut WidgetTree, fix: &builds::BuildFix) {
        let mut files: Vec<&std::path::Path> = Vec::new();
        for e in &fix.edits {
            if !files.contains(&e.file.as_path()) {
                files.push(&e.file);
            }
        }
        let open = self.all_docs();
        let mut changes = Vec::new();
        for f in files {
            let text = open
                .iter()
                .find(|(_, p)| p == f)
                .and_then(|(e, _)| tree.get_mut_quiet::<EditorView>(*e))
                .map(|e| e.buffer.text())
                .or_else(|| std::fs::read_to_string(f).ok());
            let edits: Vec<&builds::FixEdit> = fix.edits.iter().filter(|e| e.file == f).collect();
            let Some(edits) = text.and_then(|t| builds::lsp_edits(&t, &edits)) else {
                self.notice = Some(format!(
                    "Can't apply \"{}\": {} changed",
                    fix.title,
                    f.display()
                ));
                return;
            };
            changes.push(oxide_lsp::FileChange::Edit {
                uri: oxide_lsp::path_to_uri(f),
                version: None,
                edits,
            });
        }
        let edit = oxide_lsp::WorkspaceEdit {
            changes,
            unsupported: false,
            cursor: None,
        };
        self.apply_edit(tree, &edit);
    }

    /// A debugger's download (D-525), for the configuration waiting on it:
    /// asked about once (the answer kept, as servers' are), fetched into
    /// OxIDE's downloads, then the configuration debugged.
    fn debugger_download(&mut self, tree: &mut WidgetTree) {
        use downloads::Status;
        let Some((name, d)) = self.debug_waiting.clone() else {
            return;
        };
        let url = d.file().map_or("", |f| f.url).to_string();
        let key = language::Consent {
            who: "OxIDE's debugger".into(),
            key: format!("download:{}", d.folder),
        };
        if let Some((overlay, choice)) = &self.debug_consent {
            let Some(c) = choice.take() else { return };
            tree.close_overlay(*overlay);
            self.debug_consent = None;
            let _ = consent::remember(&key, &url, c == 1);
            if c != 1 {
                self.debug_waiting = None;
                return;
            }
        }
        match consent::answer(&key, &url) {
            consent::Answer::Denied => {
                self.debug_waiting = None;
                self.notice = Some(format!(
                    "Debugging needs {}, which you chose not to download",
                    d.what
                ));
            }
            consent::Answer::Unknown => {
                let host = url
                    .split("://")
                    .nth(1)
                    .and_then(|r| r.split('/').next())
                    .unwrap_or("")
                    .to_string();
                let bytes = d.file().map_or(0, |f| f.bytes);
                let lines = [
                    format!(
                        "Debugging \u{201c}{name}\u{201d} needs {}. OxIDE downloads it ({}) from {host}, checks it, and keeps it in its own folder for next time.",
                        d.what,
                        analysis::size_text(bytes)
                    ),
                    "Nothing is installed elsewhere. OxIDE remembers your answer until a newer version is needed."
                        .to_string(),
                ];
                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                    tree,
                    &format!("Download {}?", d.what),
                    &refs,
                    &["Not Now", "Download"],
                    1,
                    0,
                );
                self.debug_consent = Some((overlay, choice));
            }
            consent::Answer::Allowed => match self.debug_downloads.status(&d) {
                None => {
                    if let Some(w) = self.waker.clone() {
                        self.debug_downloads.start(&d, &w);
                        self.notice = Some(format!(
                            "Downloading {} ({}) to debug with…",
                            d.what,
                            analysis::size_text(d.file().map_or(0, |f| f.bytes))
                        ));
                    }
                }
                Some(Status::Running(_)) => {}
                Some(Status::Done) => {
                    self.debug_waiting = None;
                    self.notice = Some(format!("Downloaded {}", d.what));
                    self.debug_now(tree, &name);
                }
                Some(Status::Failed(e)) => {
                    self.debug_waiting = None;
                    self.notice = Some(format!("Couldn't download {}: {e}", d.what));
                }
            },
        }
    }

    /// Debug a configuration now: its type's plan under its language's
    /// adapter.
    fn debug_now(&mut self, tree: &mut WidgetTree, name: &str) {
        let Some(c) = self.run_configs.get(name).cloned() else {
            return;
        };
        self.run_configs.selected = Some(c.name.clone());
        let plan = match self.run_configs.debug_plan(&self.root_dir, &c) {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        // A debugger to download first (D-525): asked about, fetched, then
        // this configuration debugged again (`debugger_download`).
        if let Some(d) = plan.download.clone().filter(|d| !d.ready()) {
            self.debug_waiting = Some((c.name.clone(), d));
            return;
        }
        // The configuration's adapter, else the language's first.
        let want = c
            .values
            .get(run_configs::ADAPTER)
            .cloned()
            .unwrap_or_default();
        let Some(a) = self
            .debug_adapters
            .iter()
            .filter(|a| a.language == plan.language)
            .find(|a| want.is_empty() || a.adapter_id == want)
        else {
            self.notice = Some(format!("No debugger for {}", plan.language));
            return;
        };
        // The plan's own adapter command, where it depends on the project
        // (D-522: its Python's debugpy), else the language's.
        let (command, args) = plan.adapter.clone().unwrap_or_else(|| {
            (
                (a.command)(&self.settings),
                a.args.iter().map(|s| s.to_string()).collect(),
            )
        });
        let spec = debug::AdapterSpec {
            command,
            args,
            transport: a.transport,
            adapter_id: a.adapter_id,
            launch: (a.launch)(&self.settings),
            offers_exceptions: !a.exception_filters.is_empty(),
        };
        let Some(waker) = self.waker.clone() else {
            return;
        };
        if let Some(f) = &plan.hosted_by {
            self.analysis.ensure_server(f, &waker);
        }
        self.debug.start(plan, spec, &waker);
        let tw = Action::new("toolwindow.debug");
        if let Some((a, w)) = self.find_tool_window(&tw)
            && !(self.areas[a].shown == Some(w) && self.area_visible(tree, a))
        {
            self.show_tool_window(tree, &tw, false);
        }
    }

    /// A ▶'s configuration: an existing one with its values, else a new
    /// temporary one. Selected; returns its name.
    fn marker_configuration(&mut self, m: &profile::RunMarker) -> String {
        self.run_configs
            .temporary(&m.kind, &m.name, m.values.clone())
    }

    /// Run or debug the selected configuration, else the ▶ at the caret.
    fn run_or_debug(&mut self, tree: &mut WidgetTree, debug: bool, context: bool) {
        let name = if context {
            None
        } else {
            self.run_configs.current().map(|c| c.name.clone())
        };
        let name = name.or_else(|| {
            let m = if context {
                self.tree_context_marker(tree)
            } else {
                None
            };
            let m = m.or_else(|| self.context_marker(tree))?;
            Some(self.marker_configuration(&m))
        });
        match name {
            Some(n) if debug => self.debug_configuration(tree, &n),
            // The title bar's Run is its Rerun while it runs (D-642).
            Some(n) if !context => self.rerun_configuration(&n),
            Some(n) => self.run_configuration(&n),
            None => {
                self.notice = Some(
                    if debug {
                        "Nothing to debug here"
                    } else {
                        "Nothing to run here"
                    }
                    .into(),
                )
            }
        }
    }

    /// Show the run configurations' popup: below `anchor`.
    fn show_run_menu(
        &mut self,
        tree: &mut WidgetTree,
        anchor: oxide_render::Rect,
        rows: Vec<(oxide_ui::kit::widgets::PopupItem, run_widget::Choice)>,
        selected: Option<usize>,
        search: bool,
    ) {
        let below = oxide_ui::kit::Placement::Below;
        if search {
            // The configurations (D-448): a project may have dozens.
            self.run_menu.show_searchable(
                tree,
                anchor,
                rows,
                selected,
                below,
                "Search run configurations",
                // Edit Configurations…, pinned under a hairline (D-449).
                1,
            );
        } else {
            self.run_menu
                .show_items(tree, anchor, rows, selected, below);
        }
    }

    /// Is this configuration running, or being debugged (D-641)?
    fn config_active(&self, tree: &mut WidgetTree, name: &str) -> bool {
        self.run.is_running(tree, name)
            || self
                .debug
                .session
                .as_ref()
                .is_some_and(|s| s.name == name && s.phase != debug::Phase::Ended)
    }

    /// A configuration's inline buttons in the run widget's list (D-641),
    /// IntelliJ's `createRunConfigurationWithInlines`: Run and Debug (for
    /// a type that debugs), or Rerun and Stop while it's active.
    fn config_inline(
        &self,
        tree: &mut WidgetTree,
        name: &str,
        kind: &str,
    ) -> Vec<(oxide_render::Icon, String)> {
        if self.config_active(tree, name) {
            return vec![
                (
                    oxide_ui::icons::run_rerun().clone(),
                    format!("Rerun '{name}'"),
                ),
                (
                    oxide_ui::icons::run_stop().clone(),
                    format!("Stop '{name}'"),
                ),
            ];
        }
        let mut out = vec![(oxide_ui::icons::run_run().clone(), format!("Run '{name}'"))];
        if self
            .run_configs
            .kind(kind)
            .is_some_and(|t| t.debug.is_some())
        {
            out.push((
                oxide_ui::icons::run_debug().clone(),
                format!("Debug '{name}'"),
            ));
        }
        out
    }

    /// An inline button clicked (D-641): its action, and the
    /// configuration selected after, as IntelliJ's
    /// `RunSpecifiedConfigExecutorAction`.
    fn config_inline_clicked(&mut self, tree: &mut WidgetTree, name: &str, button: usize) {
        if self.config_active(tree, name) {
            if button == 1 {
                if self.run.is_running(tree, name) {
                    self.run.stop_named(tree, name);
                } else {
                    self.debug.push_request(debug::Request::Stop);
                }
                return;
            }
            self.rerun_configuration(name);
        } else if button == 1 {
            self.debug_configuration(tree, name);
        } else {
            self.run_configuration(name);
        }
        self.run_configs.selected = Some(name.to_string());
    }

    /// The popups' last row.
    fn edit_item() -> (oxide_ui::kit::widgets::PopupItem, run_widget::Choice) {
        (
            oxide_ui::kit::widgets::PopupItem {
                label: "Edit Configurations…".into(),
                ..Default::default()
            },
            run_widget::Choice::Edit,
        )
    }

    /// Ask the configuration types what the project suggests, on a worker
    /// thread (they may run tools); `run_title_widget` merges the answer.
    fn detect_run_configs(&mut self) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let finders: Vec<(&'static str, run_configs::Detect)> = self
            .run_configs
            .types
            .iter()
            .filter_map(|t| Some((t.id, t.detect?)))
            .collect();
        self.run_detect_started = true;
        if finders.is_empty() {
            return;
        }
        let root = self.root_dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.run_detect = Some(rx);
        std::thread::Builder::new()
            .name("detect-run-configs".into())
            .spawn(move || {
                let found = finders
                    .into_iter()
                    .flat_map(|(kind, detect)| {
                        detect(&root).into_iter().map(move |(name, values)| {
                            run_configs::RunConfiguration {
                                name,
                                kind: kind.to_string(),
                                values,
                                ..Default::default()
                            }
                        })
                    })
                    .collect();
                let _ = tx.send(found);
                waker.wake();
            })
            .expect("spawn detect-run-configs");
    }

    /// Open Edit Configurations with the selected one.
    fn edit_run_configs(&mut self, tree: &mut WidgetTree) {
        // Look again: targets may have come or gone.
        self.detect_run_configs();
        let adapters = self
            .debug_adapters
            .iter()
            .map(|a| (a.language, a.adapter_id))
            .collect();
        // Build Project as a step needs a profile that builds (D-637).
        self.run_dialog.project_builds = !self.project_builds.is_empty();
        self.run_dialog.show(tree, &self.run_configs, adapters);
    }

    /// Keep the dialog's draft: names tidied, the selection following
    /// renames (the dialog's selection wins), shared ones written to the
    /// project.
    fn apply_run_configs(&mut self, mut d: run_configs_dialog::Draft) {
        run_configs_dialog::tidy(&mut d.list);
        let old = self.run_configs.selected.clone();
        let selected = d
            .selected
            .or_else(|| d.original.iter().position(|o| *o == old))
            .and_then(|i| d.list.get(i))
            .map(|c| c.name.clone());
        self.run_configs.list = d.list;
        // An edited detected configuration is the user's now (D-175).
        self.run_configs.adopt_edited(&self.run_detected);
        self.run_configs.selected =
            selected.or_else(|| self.run_configs.list.first().map(|c| c.name.clone()));
        if let Err(e) = self.run_configs.save_shared(&self.root_dir) {
            self.notice = Some(format!("Can't write .oxide/run.toml: {e}"));
        }
    }

    /// A configuration as a popup row.
    fn config_item(
        &self,
        c: &run_configs::RunConfiguration,
        label: String,
    ) -> oxide_ui::kit::widgets::PopupItem {
        oxide_ui::kit::widgets::PopupItem {
            label,
            icon: self.run_configs.kind(&c.kind).and_then(|t| t.icon.clone()),
            detail: if c.temporary {
                "temporary".into()
            } else if c.shared {
                "shared".into()
            } else {
                String::new()
            },
            ..Default::default()
        }
    }

    /// Run… (⌃⌥R) or Debug… (⌃⌥D): every configuration (that can), to
    /// run or debug, in the middle of the window.
    fn show_run_popup(&mut self, tree: &mut WidgetTree, debug: bool) {
        let rows: Vec<_> = self
            .run_configs
            .list
            .iter()
            .filter(|c| {
                !debug
                    || self
                        .run_configs
                        .kind(&c.kind)
                        .is_some_and(|t| t.debug.is_some())
            })
            .map(|c| {
                let choice = if debug {
                    run_widget::Choice::Debug(c.name.clone())
                } else {
                    run_widget::Choice::Run(c.name.clone())
                };
                (self.config_item(c, c.name.clone()), choice)
            })
            .collect();
        let mut rows = rows;
        rows.push(Self::edit_item());
        let selected = self
            .run_configs
            .selected
            .as_ref()
            .and_then(|n| rows.iter().position(|(i, _)| &i.label == n));
        let w = tree.frame(tree.root().expect("a root"));
        let anchor = oxide_render::Rect::new(w.x + w.w / 2.0 - 160.0, w.y + w.h * 0.22, 1.0, 1.0);
        self.show_run_menu(tree, anchor, rows, selected, true);
    }

    /// The title bar's run widget (ADR 0010): its clicks, the popups'
    /// choices, and showing the selected configuration.
    /// The title bar's branch widget (D-257): the current branch (hidden
    /// outside a repository); a click opens the branches popup under it.
    fn run_branch_widget(&mut self, tree: &mut WidgetTree) {
        let shown = self
            .git
            .repo
            .as_ref()
            .map(|_| branch_widget::shown(&self.git.branches));
        let changed = tree
            .get_mut_quiet::<branch_widget::BranchWidget>(self.branch_widget)
            .is_some_and(|w| w.set(shown));
        if changed {
            let before = tree.frame(self.title_row);
            tree.get_mut::<branch_widget::BranchWidget>(self.branch_widget);
            tree.set_needs_layout();
            tree.invalidate(before);
        }
        // Clicked: the Branches popup under it (the markers' commits come
        // with the popup's later steps; until then they open it too).
        match self.branch_clicked.take() {
            Some(branch_widget::Click::Widget(r)) => {
                let anchor = oxide_render::Rect::new(r.x, r.y, r.w, r.h);
                self.show_branches(tree, anchor);
            }
            // The markers: the incoming and outgoing commits (D-319).
            Some(branch_widget::Click::Markers(_)) => {
                if let Some(mut p) = self.branches_popup.take() {
                    p.close(tree);
                }
                self.show_sync_commits(tree);
            }
            None => {}
        }
    }

    /// The title bar's project widget (D-568): a click opens (or closes)
    /// the projects popup under it; what's chosen there is done.
    /// Open `path` in a new window or this one (ADR 0022), as the setting
    /// says or as asked; the app brings forward a window already showing
    /// it.
    fn open_project(&mut self, path: &std::path::Path) {
        self.projects_to_open.push(path.to_path_buf());
    }

    /// The next project to open: to the host, or asked about first
    /// (This Window / New Window, with "don't ask again").
    fn run_open_project(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        if let Some(p) = &self.open_prompt
            && let Some(c) = p.choice.take()
        {
            let p = self.open_prompt.take().expect("just seen");
            tree.close_overlay(p.overlay);
            let here = match c {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            };
            if let Some(here) = here {
                if p.remember.get() {
                    self.settings.set(
                        settings::OPEN_PROJECT_IN,
                        Some(serde_json::Value::String(
                            if here { "this" } else { "new" }.into(),
                        )),
                        settings::Scope::Global,
                    );
                    self.save_settings();
                }
                let args = vec![p.path.to_string_lossy().into_owned()];
                if here {
                    cx.open_window_here(args);
                } else {
                    cx.open_window(args);
                }
            }
        }
        if self.open_prompt.is_some() || self.projects_to_open.is_empty() {
            return;
        }
        let path = self.projects_to_open.remove(0);
        let args = vec![path.to_string_lossy().into_owned()];
        match self.settings.text(settings::OPEN_PROJECT_IN).as_str() {
            "new" => cx.open_window(args),
            "this" => cx.open_window_here(args),
            _ => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let remember = Rc::new(std::cell::Cell::new(false));
                let r = remember.clone();
                let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show_with(
                    tree,
                    "Open Project",
                    &[&format!("Open {name} in this window, or in a new one?")],
                    Some(Box::new(move |tree, body| {
                        let gap = tree.add_child(
                            body,
                            oxide_ui::kit::widgets::Panel::new(oxide_ui::kit::taffy::Style {
                                padding: oxide_ui::kit::taffy::Rect {
                                    left: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                                    right: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                                    top: oxide_ui::kit::taffy::LengthPercentage::length(12.0),
                                    bottom: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                                },
                                ..Default::default()
                            }),
                        );
                        tree.add_child(
                            gap,
                            oxide_ui::kit::widgets::Toggle::new("Remember, don't ask again", false)
                                .on_change(move |_, on| r.set(on)),
                        );
                    })),
                    &["Cancel", "This Window", "New Window"],
                    2,
                    0,
                );
                self.open_prompt = Some(OpenPrompt {
                    path,
                    overlay,
                    choice,
                    remember,
                });
            }
        }
    }

    fn run_project_widget(&mut self, tree: &mut WidgetTree) {
        if let Some(anchor) = self.project_clicked.take() {
            match self.project_popup.take() {
                Some(mut p) if p.is_open(tree) => p.close(tree),
                _ => {
                    let entries = project_widget::entries(state::recent(), &self.root_dir);
                    self.project_popup =
                        Some(project_widget::ProjectPopup::open(tree, anchor, entries));
                }
            }
        }
        let outcome = self.project_popup.as_mut().and_then(|p| p.sync(tree));
        if self
            .project_popup
            .as_ref()
            .is_some_and(|p| !p.is_open(tree))
        {
            self.project_popup = None;
        }
        let open = self.project_popup.is_some();
        if tree
            .get_mut_quiet::<project_widget::ProjectWidget>(self.project_widget)
            .is_some_and(|w| w.set_open(open))
        {
            let f = tree.frame(self.project_widget);
            tree.invalidate(f);
        }
        match outcome {
            Some(project_widget::Outcome::Open(path)) => self.open_project(&path),
            Some(project_widget::Outcome::Action(a)) => {
                self.perform_action_without_cx(tree, &a);
            }
            Some(project_widget::Outcome::Notice(n)) => self.notice = Some(n),
            None => {}
        }
    }

    fn run_title_widget(&mut self, tree: &mut WidgetTree) {
        // The project's suggested configurations (D-175).
        if !self.run_detect_started {
            self.detect_run_configs();
        }
        if let Some(found) = self.run_detect.as_ref().and_then(|r| r.try_recv().ok()) {
            self.run_detect = None;
            self.run_configs.merge_detected(found);
            self.run_detected = self
                .run_configs
                .list
                .iter()
                .filter(|c| c.detected)
                .cloned()
                .collect();
        }
        let clicks: Vec<run_widget::Click> = self.run_clicks.borrow_mut().drain(..).collect();
        for click in clicks {
            match click {
                run_widget::Click::Choose(r) => {
                    let mut rows: Vec<_> = self
                        .run_configs
                        .list
                        .iter()
                        .map(|c| {
                            let mut item = self.config_item(c, c.name.clone());
                            item.inline = self.config_inline(tree, &c.name, &c.kind);
                            (item, run_widget::Choice::Select(c.name.clone()))
                        })
                        .collect();
                    if let Some(c) = self.run_configs.current().filter(|c| c.temporary) {
                        rows.push((
                            oxide_ui::kit::widgets::PopupItem {
                                label: format!("Save '{}' Configuration", c.name),
                                ..Default::default()
                            },
                            run_widget::Choice::Save(c.name.clone()),
                        ));
                    }
                    rows.push(Self::edit_item());
                    let selected = self
                        .run_configs
                        .selected
                        .as_ref()
                        .and_then(|n| self.run_configs.list.iter().position(|c| &c.name == n));
                    self.show_run_menu(tree, r, rows, selected, true);
                }
                run_widget::Click::Destination(r) => {
                    if let Some((_, options, value)) = self.destination() {
                        let selected = options.iter().position(|(v, _)| *v == value);
                        let rows = options
                            .into_iter()
                            .map(|(v, label)| {
                                (
                                    oxide_ui::kit::widgets::PopupItem {
                                        label,
                                        ..Default::default()
                                    },
                                    run_widget::Choice::Destination(v),
                                )
                            })
                            .collect();
                        self.show_run_menu(tree, r, rows, selected.or(Some(0)), false);
                    }
                }
                run_widget::Click::Run => self.run_or_debug(tree, false, false),
                run_widget::Click::Debug => self.run_or_debug(tree, true, false),
                run_widget::Click::Stop => {
                    self.perform_action_without_cx(tree, &run::STOP);
                }
            }
        }
        // A row's inline Run, Debug, Rerun or Stop (D-641), the list kept
        // open with ⌘ held, IntelliJ's way to start several at once.
        for (choice, k) in self.run_menu.take_inline(tree) {
            if let run_widget::Choice::Select(n) = choice {
                self.config_inline_clicked(tree, &n, k);
            }
        }
        if let Some(choice) = self.run_menu.chosen(tree) {
            match choice {
                run_widget::Choice::Select(n) => self.run_configs.selected = Some(n),
                run_widget::Choice::Run(n) => self.run_configuration(&n),
                run_widget::Choice::Debug(n) => self.debug_configuration(tree, &n),
                run_widget::Choice::RunMarker(m) => {
                    let n = self.marker_configuration(&m);
                    self.run_configuration(&n);
                }
                run_widget::Choice::DebugMarker(m) => {
                    let n = self.marker_configuration(&m);
                    self.debug_configuration(tree, &n);
                }
                run_widget::Choice::Save(n) => self.run_configs.save_temporary(&n),
                run_widget::Choice::Edit => self.edit_run_configs(tree),
                run_widget::Choice::Destination(v) => self.set_destination(v),
            }
        }
        // A launch showing its settings first (D-637): Edit
        // Configurations at it.
        if std::mem::take(&mut self.launch_edit_open) {
            self.edit_run_configs(tree);
        }
        // Edit Configurations: Apply, OK, Run and Debug keep the draft;
        // Run and Debug then run or debug the selected one (OK too, for a
        // launch that showed it first, D-637), without showing it again.
        if let Some(outcome) = self.run_dialog.poll(tree) {
            use run_configs_dialog::Outcome;
            if outcome != Outcome::Cancel
                && let Some(d) = self.run_dialog.draft()
            {
                self.apply_run_configs(d);
                self.run_dialog.applied();
            }
            if outcome != Outcome::Apply {
                self.run_dialog.close(tree);
            }
            let editing = match outcome {
                Outcome::Apply => None,
                _ => self.launch_editing.take(),
            };
            if let Some(n) = self.run_configs.selected.clone() {
                let debug = match outcome {
                    Outcome::Run => Some(false),
                    Outcome::Debug => Some(true),
                    Outcome::Ok => editing.map(|(_, d)| d),
                    _ => None,
                };
                if let Some(debug) = debug
                    && self.launch_top(&n, debug, false)
                    && debug
                {
                    self.debug_now(tree, &n);
                }
            }
        }
        let current = self.run_configs.current();
        let kind = current.and_then(|c| self.run_configs.kind(&c.kind));
        let name = current.map(|c| c.name.clone());
        let icon = kind.and_then(|t| t.icon.clone());
        let debuggable = kind.is_some_and(|t| t.debug.is_some());
        // Rerun while the selected one runs (or is debugged); Stop while
        // anything does.
        let running = name.as_deref().is_some_and(|n| {
            self.run.is_running(tree, n)
                || self
                    .debug
                    .session
                    .as_ref()
                    .is_some_and(|s| s.name == n && s.phase != debug::Phase::Ended)
        });
        let stoppable = self.run.running() || self.debug.running();
        self.sync_destination(tree);
        let changed = tree
            .get_mut_quiet::<run_widget::RunWidget>(self.run_widget)
            .is_some_and(|w| w.set(name, icon, running, stoppable, debuggable));
        if changed {
            let before = tree.frame(self.title_row);
            tree.get_mut::<run_widget::RunWidget>(self.run_widget);
            tree.set_needs_layout();
            tree.invalidate(before);
        }
    }

    /// The selected configuration's destination field (ADR 0016), if its
    /// type has one: the field, its choices, and the configuration's
    /// value.
    fn destination(&self) -> Option<SelectedDestination> {
        let c = self.run_configs.current()?;
        let d = self.run_configs.kind(&c.kind)?.destination?;
        let options = (d.options)(&self.root_dir);
        let value = c.values.get(d.key).cloned().unwrap_or_default();
        Some((d, options, value))
    }

    /// The run widget's destination: the label of the selected
    /// configuration's value (else the first choice).
    fn sync_destination(&mut self, tree: &mut WidgetTree) {
        let label = self.destination().map(|(_, options, value)| {
            options
                .iter()
                .find(|(v, _)| *v == value)
                .or(options.first())
                .map(|(_, l)| l.clone())
                .unwrap_or_default()
        });
        let changed = tree
            .get_mut_quiet::<run_widget::RunWidget>(self.run_widget)
            .is_some_and(|w| w.set_destination(label));
        if changed {
            tree.get_mut::<run_widget::RunWidget>(self.run_widget);
            tree.set_needs_layout();
        }
    }

    /// Run the selected configuration at `value` (its destination field),
    /// saved as an edit is.
    fn set_destination(&mut self, value: String) {
        let Some((d, _, _)) = self.destination() else {
            return;
        };
        let Some(name) = self.run_configs.selected.clone() else {
            return;
        };
        if let Some(c) = self.run_configs.list.iter_mut().find(|c| c.name == name) {
            c.values.insert(d.key.to_string(), value);
            c.detected = false;
            c.temporary = false;
        }
        if let Err(e) = self.run_configs.save_shared(&self.root_dir) {
            self.notice = Some(format!("Can't write .oxide/run.toml: {e}"));
        }
    }

    /// Whether `path` can have breakpoints (a language's adapter takes it).
    fn debuggable(&self, path: &Path) -> bool {
        let ext = crate::language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        self.debug_adapters
            .iter()
            .any(|a| a.extensions.contains(&ext))
    }

    /// Toggle a breakpoint on `line` of `path`, and tell the session.
    fn toggle_breakpoint(&mut self, path: &Path, line: usize) {
        if !self.debuggable(path) {
            self.notice = Some("Breakpoints need a debugger for this file".into());
            return;
        }
        self.debug.breakpoints.toggle(path, line);
        self.debug.breakpoints_changed(path);
    }

    /// The debugger each frame (D-167): gutter clicks toggle breakpoints,
    /// edits move them, the session's news shows where it stopped, and the
    /// Debug window's buttons act.
    fn run_debug(&mut self, tree: &mut WidgetTree) {
        // The empty state (D-239): its links, and whether it shows.
        for link in self.debug.take_empty_links() {
            match link {
                debug::EmptyLink::Choose => {
                    self.perform_action_without_cx(tree, &run::CHOOSE_DEBUG);
                }
                // OxIDE's own documentation (D-452; RustRover's guide
                // until it had some, D-239).
                debug::EmptyLink::Help => self.show_docs(tree, Some("debugger")),
            }
        }
        self.debug.sync_empty(tree);
        let docs = self.all_docs();
        for (editor, path) in &docs {
            let f = tree.frame(*editor);
            let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                continue;
            };
            let clicks: Vec<(usize, bool, oxide_render::Rect)> = e
                .take_gutter_clicks()
                .into_iter()
                .map(|(line, right)| {
                    // The line's row in the gutter, for the popup.
                    let r = e.char_rect(e.buffer.line_col_to_char(line, 0));
                    (
                        line,
                        right,
                        oxide_render::Rect::new(f.x + 8.0, r.y, 40.0, r.h),
                    )
                })
                .collect();
            let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                continue;
            };
            let marks = e.breakpoints().to_vec();
            if self.debug.breakpoints.follow(path, &marks) {
                self.debug.breakpoints_changed(path);
            }
            for (line, right, rect) in clicks {
                if right {
                    // Right-click: its popup (D-180), adding one first.
                    if self.debug.breakpoints.at(path, line).is_none() {
                        self.toggle_breakpoint(path, line);
                    }
                    if let Some(b) = self.debug.breakpoints.at(path, line).cloned() {
                        self.bp_ui.show_popup(tree, rect, &b);
                    }
                } else {
                    self.toggle_breakpoint(path, line);
                }
            }
        }
        // The breakpoint popup's and dialog's edits.
        let root = self.root_dir.clone();
        for ask in self.bp_ui.poll(tree, &mut self.debug.breakpoints, &root) {
            match ask {
                debug_breakpoints::Ask::Changed(p) => self.debug.breakpoints_changed(&p),
                debug_breakpoints::Ask::Exceptions => self.debug.exceptions_changed(),
                debug_breakpoints::Ask::GoTo(p, l) => self.jump(tree, &p, Some((l as u32, 0))),
            }
        }
        let requests = self.debug.take_requests();
        let mut effects = Vec::new();
        for r in requests {
            effects.extend(self.debug.act(r));
        }
        self.debug.poll_edit(tree);
        effects.extend(self.debug.poll(self.waker.as_ref()));
        let mut here: Option<(PathBuf, usize)> = self
            .debug
            .session
            .as_ref()
            .filter(|s| s.phase == debug::Phase::Stopped)
            .and_then(|s| s.place());
        for e in effects {
            match e {
                debug::Effect::Show(p, l) => {
                    self.open_and_focus(tree, &p, Some((l as u32, 0)));
                    here = Some((p, l));
                }
                debug::Effect::Resumed => here = None,
                debug::Effect::Notice(n) => self.notice = Some(n),
                debug::Effect::Ended => {}
                debug::Effect::RunToCursor => self.run_to_cursor(tree),
                debug::Effect::ShowEvaluate => self.show_evaluate(tree),
                debug::Effect::ShowBreakpoints => self.show_breakpoints(tree),
                debug::Effect::EditValue(i, at) => self.debug.edit_value(tree, i, at),
                debug::Effect::HoverValue => {
                    if let Some((editor, word, anchor)) = self.debug_hover.take() {
                        self.debug.show_hover(tree, anchor, editor, word);
                    }
                }
                debug::Effect::Stopped => self.debug.stopped_anywhere(),
            }
        }
        // Breakpoints, the execution line and inline values (D-179) in
        // every editor showing a file.
        for (editor, path) in self.all_docs() {
            let marks = self.debug.breakpoints.marks(&path);
            let line = here.as_ref().filter(|(p, _)| *p == path).map(|(_, l)| *l);
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            let values = if line.is_some() {
                // Recomputed only when the text or the values change.
                let key = (editor, e.buffer.version(), self.debug.values_version());
                if self.inline_key != Some(key) {
                    self.inline_key = Some(key);
                    self.inline_values = self.debug.inline_values(&path, &e.buffer.text());
                }
                self.inline_values.clone()
            } else {
                Vec::new()
            };
            let mut rects = e.set_breakpoints(marks);
            rects.extend(e.set_execution_line(line));
            rects.extend(e.set_debug_values(values));
            for r in rects {
                tree.invalidate(r);
            }
        }
        if here.is_none() {
            self.inline_key = None;
        }
        // The value under the mouse closes when it moves to another word.
        if let Some((editor, word, overlay)) = self.debug.hover_shown() {
            let over_popup = tree
                .hovered()
                .is_some_and(|h| tree.is_descendant_or_self(h, overlay));
            let moved = tree
                .get_mut_quiet::<EditorView>(editor)
                .is_none_or(|e| e.hovered_word() != Some(word.clone()));
            if (moved && !over_popup) || !self.debug.stopped() {
                self.debug.close_hover(tree);
            }
        }
        self.debug.sync_ui(tree);
    }

    /// Evaluate Expression (⌥F8): the selection, else the expression at
    /// the caret, evaluated in a popup below the caret.
    fn show_evaluate(&mut self, tree: &mut WidgetTree) {
        if !self.debug.stopped() {
            self.notice = Some("Evaluate needs the program stopped".into());
            return;
        }
        let (expr, anchor) = match self.editors.active().map(|d| d.editor) {
            Some(editor) => match tree.get_mut_quiet::<EditorView>(editor) {
                Some(e) => {
                    let sel = e.buffer.selected_text();
                    let at = e.buffer.caret();
                    let expr = if sel.trim().is_empty() {
                        let text = e.buffer.rope().to_string();
                        let ci = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
                        expression_at(&text, ci)
                            .map(|r| text[r].to_string())
                            .unwrap_or_default()
                    } else {
                        sel
                    };
                    (expr, e.char_rect(at))
                }
                None => (String::new(), tree.frame(self.main)),
            },
            None => (String::new(), tree.frame(self.main)),
        };
        self.debug.show_evaluate(tree, anchor, &expr);
    }

    /// View Breakpoints (⇧⌘F8): every breakpoint, the caret line's (if
    /// any) selected.
    fn show_breakpoints(&mut self, tree: &mut WidgetTree) {
        let at = self.editors.active().and_then(|d| {
            let e = tree.get_mut_quiet::<EditorView>(d.editor)?;
            let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
            self.debug.breakpoints.at(&d.path, line).map(|b| b.id)
        });
        self.bp_ui.show_dialog(tree, at);
    }

    /// Run to Cursor (⌥F9): on to the caret's line, then stop there.
    fn run_to_cursor(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.editors.active() else {
            return;
        };
        let (editor, path) = (d.editor, d.path.clone());
        let Some(line) = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| e.buffer.char_to_line_col(e.buffer.caret()).0)
        else {
            return;
        };
        if !self.debug.stopped() {
            self.notice = Some("Run to Cursor needs the program stopped".into());
            return;
        }
        self.debug.run_to(&path, line);
    }

    /// The gutter's hierarchy markers (D-482): found and asked about in
    /// the background, shown with the run markers (a line's ▶ first), and
    /// clicks on them.
    fn run_hierarchy(&mut self, tree: &mut WidgetTree) {
        let open = self.all_docs();
        let shown: Vec<(WidgetId, PathBuf)> = std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .filter_map(|g| g.active().map(|d| (d.editor, d.path.clone())))
            .collect();
        // Without run markers, nothing else takes the clicks.
        if self.run_markers.is_empty() {
            for (editor, _) in &open {
                let Some(clicks) = tree.get_mut_quiet::<EditorView>(*editor).map(|e| {
                    let c = e.take_marker_clicks();
                    c.into_iter()
                        .map(|(l, i)| (l, i, e.marker_rect_at(l, i)))
                        .collect::<Vec<_>>()
                }) else {
                    continue;
                };
                for (line, i, rect) in clicks {
                    match self.gutter_icon(*editor, line, i) {
                        GutterIcon::Hierarchy(nth) => {
                            self.hierarchy_clicks.push((*editor, line, nth, rect));
                        }
                        GutterIcon::Bulb => self.pending_actions = Some(*editor),
                        GutterIcon::Toggle(nth) => self.flip_toggle(tree, *editor, line, nth),
                        GutterIcon::Run | GutterIcon::None => {}
                    }
                }
            }
        }
        // Clicks first: one the round hasn't worked out is asked about in
        // this sync.
        let mut out = Vec::new();
        for (editor, line, nth, rect) in std::mem::take(&mut self.hierarchy_clicks) {
            self.hierarchy_anchor = rect;
            out.extend(self.hierarchy.click(&mut self.analysis, editor, line, nth));
        }
        self.hierarchy
            .sync(tree, &mut self.analysis, &open, &shown, self.waker.as_ref());
        // The bulb follows the active editor's caret (D-508).
        let active = self.editors.active().map(|d| (d.editor, d.path.clone()));
        // A failed test's line has quick fixes (D-631).
        let fix_here = active
            .as_ref()
            .is_some_and(|(e, _)| self.failed_at_caret(tree, *e).is_some());
        self.bulb.sync(
            tree,
            &mut self.analysis,
            active.as_ref().map(|(e, p)| (*e, p.as_path())),
            &self.intention_finders,
            self.intentions.is_open(),
            fix_here,
            self.waker.as_ref(),
        );
        self.run_gutter
            .retain(|e, _| open.iter().any(|(d, _)| d == e));
        self.gutter_keys
            .retain(|e, _| open.iter().any(|(d, _)| d == e));
        self.sync_toggle_marks(tree, &open);
        for (editor, _) in &open {
            let key = (
                self.markers.get(editor).map(|m| m.0),
                self.hierarchy.generation(*editor),
                self.bulb.line_in(*editor).map(|l| (l, self.bulb.fix)),
                self.toggle_marks.get(editor).map_or(0, |(k, m)| {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (k, m).hash(&mut h);
                    h.finish()
                }),
            );
            if self.gutter_keys.get(editor) == Some(&key) {
                continue;
            }
            self.gutter_keys.insert(*editor, key);
            // A line's ▶ first, then its up and down (D-493).
            let mut gutter = self.run_gutter.get(editor).cloned().unwrap_or_default();
            let mut tips = Vec::new();
            for (line, icon, tip) in self.hierarchy.markers(*editor) {
                let nth = gutter.iter().filter(|m| m.0 == line).count();
                gutter.push((line, icon));
                tips.push(((line, nth), tip));
            }
            // Then a profile's checkboxes (D-602).
            if let Some((_, marks)) = self.toggle_marks.get(editor) {
                for (line, item, on, i) in marks {
                    let nth = gutter.iter().filter(|m| m.0 == *line).count();
                    let icon = if *on {
                        oxide_ui::icons::gutter_checkbox_on()
                    } else {
                        oxide_ui::icons::gutter_checkbox_off()
                    };
                    gutter.push((*line, icon.clone()));
                    let what = self.gutter_toggles.get(*i).map_or("", |t| t.what);
                    let tip = if *on {
                        format!("{what} `{item}` is on: click to turn it off")
                    } else {
                        format!("{what} `{item}` is off: click to turn it on")
                    };
                    tips.push(((*line, nth), tip));
                }
            }
            // Then the bulb, last on its line.
            if let Some(line) = self.bulb.line_in(*editor) {
                let nth = gutter.iter().filter(|m| m.0 == line).count();
                let bulb = if self.bulb.fix {
                    oxide_ui::icons::quickfix_bulb()
                } else {
                    oxide_ui::icons::intention_bulb()
                };
                gutter.push((line, bulb.clone()));
                tips.push(((line, nth), "Show Context Actions (⌥↩)".into()));
            }
            gutter.sort_by_key(|m| m.0);
            if let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) {
                e.set_gutter_marker_tips(tips);
                for r in e.set_gutter_markers(gutter) {
                    tree.invalidate(r);
                }
            }
        }
        out.append(&mut self.hierarchy.clicks);
        for click in out {
            match click {
                hierarchy::Click::Jump(path, line, column) => {
                    self.jump(tree, &path, Some((line, column)));
                }
                hierarchy::Click::Choose(places) => {
                    let root = self.root_dir.clone();
                    let anchor = self.hierarchy_anchor;
                    self.nav.choose(tree, places, anchor, &root);
                }
                hierarchy::Click::Notice(n) => self.notice = Some(n),
            }
        }
    }

    /// Each open editor's checkboxes (D-602), worked out again when its
    /// text or the settings change.
    fn sync_toggle_marks(&mut self, tree: &mut WidgetTree, open: &[(WidgetId, PathBuf)]) {
        self.toggle_marks
            .retain(|e, _| open.iter().any(|(d, _)| d == e));
        if self.gutter_toggles.is_empty() {
            self.toggle_marks.clear();
            return;
        }
        for (editor, path) in open {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let ext = language::file_ext(path).unwrap_or_default();
            let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                continue;
            };
            // The profiles' own state too (a sync's packages).
            let state: u64 = self
                .gutter_toggles
                .iter()
                .map(|t| (t.generation)())
                .fold(0, u64::wrapping_add);
            let key = (
                e.buffer.version(),
                self.settings_gen.wrapping_add(state << 32),
            );
            if self
                .toggle_marks
                .get(editor)
                .is_some_and(|(k, _)| *k == key)
            {
                continue;
            }
            let mut marks = Vec::new();
            let mut text = None;
            for (i, t) in self.gutter_toggles.iter().enumerate() {
                if !t.names.contains(&name.as_str()) && !t.extensions.contains(&ext.as_str()) {
                    continue;
                }
                let text = text.get_or_insert_with(|| e.buffer.rope().to_string());
                for (line, item) in (t.find)(&name, text) {
                    let on = (t.is_on)(&self.settings, &item);
                    marks.push((line, item, on, i));
                }
            }
            self.toggle_marks.insert(*editor, (key, marks));
        }
    }

    /// A gutter checkbox clicked (D-602): its item flipped in the
    /// settings, applied (language servers restart with it).
    fn flip_toggle(&mut self, tree: &mut WidgetTree, editor: WidgetId, line: usize, nth: usize) {
        let Some((item, on, i)) = self.toggle_marks.get(&editor).and_then(|(_, m)| {
            m.iter()
                .filter(|t| t.0 == line)
                .nth(nth)
                .map(|t| (t.1.clone(), t.2, t.3))
        }) else {
            return;
        };
        let Some(t) = self.gutter_toggles.get(i).cloned() else {
            return;
        };
        (t.set)(&mut self.settings, &item, !on);
        self.notice = Some(format!(
            "{} `{item}` turned {}",
            t.what,
            if on { "off" } else { "on" }
        ));
        self.apply_settings(tree);
    }

    /// Which of a line's gutter icons the `i`th is (D-493): its ▶, then
    /// its hierarchy markers, then the bulb (D-508).
    fn gutter_icon(&self, editor: WidgetId, line: usize, i: usize) -> GutterIcon {
        let run = usize::from(
            self.run_gutter
                .get(&editor)
                .is_some_and(|g| g.iter().any(|m| m.0 == line)),
        );
        if i < run {
            return GutterIcon::Run;
        }
        let marks = self
            .hierarchy
            .markers(editor)
            .iter()
            .filter(|m| m.0 == line)
            .count();
        let toggles = self
            .toggle_marks
            .get(&editor)
            .map_or(0, |(_, m)| m.iter().filter(|t| t.0 == line).count());
        if i - run < marks {
            GutterIcon::Hierarchy(i - run)
        } else if i - run - marks < toggles {
            GutterIcon::Toggle(i - run - marks)
        } else if i - run - marks == toggles && self.bulb.line_in(editor) == Some(line) {
            GutterIcon::Bulb
        } else {
            GutterIcon::None
        }
    }

    /// Where a failed test's mark goes on its line (D-629), byte offsets:
    /// the failing call's name from `column` (a character's), as IntelliJ
    /// marks its method's identifier (`assert_eq` of `assert_eq!(…)`),
    /// else the rest of the line; never inside its indentation.
    fn failed_call_range(text: &str, column: usize) -> (usize, usize) {
        let indent = text.len() - text.trim_start().len();
        let start = text
            .char_indices()
            .nth(column)
            .map_or(indent, |(b, _)| b)
            .max(indent)
            .min(text.len());
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let word_end = |from: usize| {
            from + text[from..]
                .find(|c: char| !word(c))
                .unwrap_or(text.len() - from)
        };
        let (mut start, mut end) = (start, word_end(start));
        // A path's call (`a::b::call(…)`): its last segment, the name
        // (D-631).
        while end > start && text[end..].starts_with("::") && text[end + 2..].starts_with(word) {
            start = end + 2;
            end = word_end(start);
        }
        let end = if end > start { end } else { text.len() };
        (start, end.max(start + 1))
    }

    /// Failed tests' lines in open editors (D-622), IntelliJ's failed
    /// line inspection: the failing call's name underlined as a runtime
    /// error (D-629), the failure's message as its tooltip. Again when the
    /// results or the open editors change.
    fn mark_failed_lines(&mut self, tree: &mut WidgetTree) {
        let docs = self.all_docs();
        let editors: Vec<WidgetId> = docs.iter().map(|(e, _)| *e).collect();
        let key = (self.run.results_version, editors);
        if key == self.failed_lines_for {
            return;
        }
        self.failed_lines_for = key;
        let failed = self.run.failed_lines();
        self.failed_marks.clear();
        for (editor, path) in &docs {
            let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                continue;
            };
            let lines = e.buffer.line_count();
            let marks: Vec<oxide_editor::EditorDiagnostic> = failed
                .iter()
                .filter(|f| f.path == *path && f.line < lines)
                .map(|f| {
                    let text = e.buffer.line(f.line).to_string();
                    let text = text.trim_end();
                    let (start, end) = Self::failed_call_range(text, f.column);
                    let message = if f.message.is_empty() {
                        format!("Test {} failed", f.test)
                    } else {
                        format!("Test {} failed: {}", f.test, f.message)
                    };
                    oxide_editor::EditorDiagnostic {
                        runtime: true,
                        line: f.line,
                        start,
                        end,
                        message,
                        error: false,
                    }
                })
                .collect();
            let by_message: Vec<(String, run::FailedLine)> = marks
                .iter()
                .zip(failed.iter().filter(|f| f.path == *path && f.line < lines))
                .map(|(m, f)| (m.message.clone(), f.clone()))
                .collect();
            if !by_message.is_empty() {
                self.failed_marks.insert(*editor, by_message);
            }
            for r in e.set_extra_diagnostics(marks) {
                tree.invalidate(r);
            }
        }
    }

    /// The failed test marked at `editor`'s caret (D-631), if any: a
    /// mark of `mark_failed_lines` (moved with edits) with the caret in it.
    fn failed_at_caret(&self, tree: &mut WidgetTree, editor: WidgetId) -> Option<run::FailedLine> {
        let marks = self.failed_marks.get(&editor)?;
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let (line, col) = e.buffer.char_to_line_col(e.buffer.caret());
        let text = e.buffer.line(line).to_string();
        let byte = text.char_indices().nth(col).map_or(text.len(), |(b, _)| b);
        let d = e
            .extra_diagnostics()
            .iter()
            .find(|d| d.runtime && d.line == line && d.start <= byte && byte <= d.end)?;
        marks
            .iter()
            .find(|(m, _)| *m == d.message)
            .map(|(_, f)| f.clone())
    }

    /// A failed line's quick fixes (D-631), IntelliJ's failed line
    /// inspection's: Debug 'TEST' (when its configuration type debugs),
    /// then Run 'TEST', the test's own ▶ configuration.
    fn test_fix_commands(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
    ) -> Vec<intentions::Command> {
        let Some(f) = self.failed_at_caret(tree, editor) else {
            return Vec::new();
        };
        let Some(m) = self
            .markers
            .get(&editor)
            .and_then(|(_, ms)| ms.iter().find(|m| m.test.as_deref() == Some(&f.test)))
            .cloned()
        else {
            return Vec::new();
        };
        let debuggable = self
            .run_configs
            .kind(&m.kind)
            .is_some_and(|t| t.debug.is_some());
        let mut out = Vec::new();
        if debuggable {
            out.push(intentions::Command {
                title: format!("Debug '{}'", m.name),
                icon: Some(oxide_ui::icons::run_debug().clone()),
                preview:
                    "Debugs the enclosing test and adds a breakpoint on the line of this line."
                        .into(),
                tag: self.ctx_commands.len(),
            });
            self.ctx_commands.push(CtxCommand::TestFix(TestFix {
                marker: m.clone(),
                debug: true,
                top: f.top.clone(),
            }));
        }
        out.push(intentions::Command {
            title: format!("Run '{}'", m.name),
            icon: Some(oxide_ui::icons::run_run().clone()),
            preview: "Runs the enclosing test.".into(),
            tag: self.ctx_commands.len(),
        });
        self.ctx_commands.push(CtxCommand::TestFix(TestFix {
            marker: m,
            debug: false,
            top: None,
        }));
        out
    }

    /// One of the workbench's own rows chosen in the ⌥⏎ or Surround With
    /// list.
    fn run_ctx_command(&mut self, tree: &mut WidgetTree, tag: usize) {
        match self.ctx_commands.get(tag).cloned() {
            Some(CtxCommand::TestFix(fix)) => self.apply_test_fix(tree, fix),
            // Surround With's live templates (D-646).
            Some(CtxCommand::LiveTemplate(editor, i)) => {
                if let Some(path) = self.path_of(editor)
                    && let Some(complete) =
                        self.live_templates.surround_with(tree, editor, &path, i)
                {
                    self.after_live_template(tree, editor, complete);
                }
            }
            Some(CtxCommand::ConfigureLiveTemplates) => {
                self.settings_dialog.show(tree, &self.settings, true);
                self.settings_dialog
                    .select_page(tree, settings_dialog::LIVE_TEMPLATES_PAGE);
            }
            None => {}
        }
    }

    /// A failed line's quick fix chosen (D-631): Run runs the test's
    /// configuration; Debug first adds a line breakpoint where the failure
    /// is in the project (IntelliJ's top stack trace line), unless one is
    /// there, then debugs it.
    fn apply_test_fix(&mut self, tree: &mut WidgetTree, fix: TestFix) {
        let name = self.marker_configuration(&fix.marker);
        if !fix.debug {
            self.run_configuration(&name);
            return;
        }
        if let Some((path, line)) = &fix.top
            && self.debuggable(path)
            && self.debug.breakpoints.at(path, *line).is_none()
        {
            self.debug.breakpoints.add(path, *line, false);
            self.debug.breakpoints_changed(path);
        }
        self.debug_configuration(tree, &name);
    }

    /// Run markers in open editors (recomputed when their text changes),
    /// clicks on them, and the Run window's runs (D-142).
    fn run_runs(&mut self, tree: &mut WidgetTree) {
        let results = self.run.test_results();
        self.mark_failed_lines(tree);
        if !self.run_markers.is_empty() {
            let docs = self.all_docs();
            self.markers.retain(|e, _| docs.iter().any(|(d, _)| d == e));
            self.preview_markers
                .retain(|e, _| docs.iter().any(|(d, _)| d == e));
            while let Ok((editor, version, found, previews)) = self.runnables_found.1.try_recv() {
                self.runnable_scans.remove(&editor);
                self.runnables.insert(editor, (version, found, previews));
            }
            self.runnables
                .retain(|e, _| docs.iter().any(|(d, _)| d == e));
            for (editor, path) in &docs {
                let ext = crate::language::file_ext(path);
                let ext = ext.as_deref().unwrap_or("");
                let Some((_, find)) = self
                    .run_markers
                    .iter()
                    .find(|(exts, _)| exts.contains(&ext))
                else {
                    continue;
                };
                let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                    continue;
                };
                // Recomputed when the text or the test results change.
                let version = e.buffer.version() ^ (self.run.results_version << 40);
                if self.markers.get(editor).is_some_and(|(v, _)| *v == version) {
                    continue;
                }
                // Found on a worker, shown once found for the text on
                // screen (D-205, D-358); without one (tests), here.
                let live_find = self
                    .editors
                    .live
                    .iter()
                    .find(|c| c.handles(path))
                    .map(|c| c.find);
                let text = e.buffer.version();
                let (found, previews) = match self.runnables.get(editor) {
                    Some((v, found, previews)) if *v == text => {
                        ((find.mark)(path, found.clone()), previews.clone())
                    }
                    _ if self.waker.is_none() => {
                        let t = e.buffer.text();
                        let previews = live_find.map(|f| f(path, &t)).unwrap_or_default();
                        ((find.mark)(path, (find.find)(path, &t)), previews)
                    }
                    _ => {
                        let waker = self.waker.clone().expect("a waker");
                        if self.runnable_scans.insert(*editor) {
                            let rope = e.buffer.rope().clone();
                            let (scan, path) = (find.find.clone(), path.clone());
                            let (tx, editor) = (self.runnables_found.0.clone(), *editor);
                            std::thread::spawn(move || {
                                let t = rope.to_string();
                                let found = scan(&path, &t);
                                let previews = live_find.map(|f| f(&path, &t)).unwrap_or_default();
                                let _ = tx.send((editor, text, found, previews));
                                waker.wake();
                            });
                        }
                        continue;
                    }
                };
                let results = &results;
                let icon = |m: &profile::RunMarker| -> oxide_render::Icon {
                    // A test's latest result, or its module's tests' (D-185).
                    use test_runner::Status;
                    let status = m.test.as_ref().and_then(|t| {
                        if let Some(s) = results.get(t) {
                            return Some(*s);
                        }
                        let prefix = format!("{t}::");
                        let under: Vec<Status> = results
                            .iter()
                            .filter(|(n, _)| n.starts_with(&prefix))
                            .map(|(_, s)| *s)
                            .collect();
                        if under.contains(&Status::Failed) {
                            Some(Status::Failed)
                        } else {
                            (!under.is_empty()).then_some(Status::Passed)
                        }
                    });
                    match status {
                        Some(Status::Failed) => oxide_ui::icons::gutter_run_error(),
                        Some(Status::Passed) => oxide_ui::icons::gutter_run_success(),
                        _ => oxide_ui::icons::gutter_run(),
                    }
                    .clone()
                };
                let mut gutter: Vec<(usize, oxide_render::Icon)> =
                    found.iter().map(|m| (m.line, icon(m))).collect();
                gutter.extend(
                    previews
                        .iter()
                        .map(|p| (p.line, oxide_ui::icons::gutter_run().clone())),
                );
                self.run_gutter.insert(*editor, gutter);
                self.markers.insert(*editor, (version, found));
                self.preview_markers.insert(*editor, previews);
            }
            // ▶ clicked: Run or Debug it, from a menu below it (IntelliJ's).
            for (editor, _) in &docs {
                let Some((clicks, rects)) = tree.get_mut_quiet::<EditorView>(*editor).map(|e| {
                    let c = e.take_marker_clicks();
                    let r: Vec<_> = c.iter().map(|&(l, i)| e.marker_rect_at(l, i)).collect();
                    (c, r)
                }) else {
                    continue;
                };
                for ((line, i), rect) in clicks.into_iter().zip(rects) {
                    // An implements / implemented marker (D-482) or the
                    // bulb (D-508): after the line's ▶, if it has one
                    // (D-493).
                    match self.gutter_icon(*editor, line, i) {
                        GutterIcon::Run => {}
                        GutterIcon::Hierarchy(nth) => {
                            self.hierarchy_clicks.push((*editor, line, nth, rect));
                            continue;
                        }
                        GutterIcon::Bulb => {
                            self.pending_actions = Some(*editor);
                            continue;
                        }
                        GutterIcon::Toggle(nth) => {
                            self.flip_toggle(tree, *editor, line, nth);
                            continue;
                        }
                        GutterIcon::None => continue,
                    }
                    // A preview's ▶: sent to the Preview tool window,
                    // shown (D-352).
                    if let Some(index) = self
                        .preview_markers
                        .get(editor)
                        .and_then(|ps| ps.iter().position(|p| p.line == line))
                    {
                        let path = docs
                            .iter()
                            .find(|(e, _)| e == editor)
                            .map(|(_, p)| p.clone());
                        if let Some(path) = path
                            && let Some(c) = self.editors.live.iter().find(|c| c.handles(&path))
                        {
                            let c = c.clone();
                            self.preview_panel.send(tree, &path, index, c);
                            let action = Self::preview_action();
                            self.show_tool_window(tree, &action, false);
                        }
                        continue;
                    }
                    let Some(m) = self
                        .markers
                        .get(editor)
                        .and_then(|(_, ms)| ms.iter().find(|m| m.line == line))
                        .cloned()
                    else {
                        continue;
                    };
                    let debuggable = self
                        .run_configs
                        .kind(&m.kind)
                        .is_some_and(|t| t.debug.is_some());
                    let icon = |i: &oxide_render::Icon| Some(i.clone());
                    let mut rows = vec![(
                        oxide_ui::kit::widgets::PopupItem {
                            label: format!("Run '{}'", m.name),
                            detail: "⌃⇧R".into(),
                            icon: icon(oxide_ui::icons::run_run()),
                            ..Default::default()
                        },
                        run_widget::Choice::RunMarker(m.clone()),
                    )];
                    if debuggable {
                        rows.push((
                            oxide_ui::kit::widgets::PopupItem {
                                label: format!("Debug '{}'", m.name),
                                detail: "⌃⇧D".into(),
                                icon: icon(oxide_ui::icons::run_debug()),
                                ..Default::default()
                            },
                            run_widget::Choice::DebugMarker(m),
                        ));
                    }
                    self.show_run_menu(tree, rect, rows, Some(0), false);
                }
            }
        }
        self.run_hierarchy(tree);
        self.run.autotest_delay = self.settings.int("test.autotest_delay").max(0) as u64;
        let out = self.run.sync(tree, self.waker.as_ref());
        // Set Auto-Test Delay (D-634): the project's.
        if let Some(secs) = out.autotest_delay {
            self.settings.set(
                "test.autotest_delay",
                Some(serde_json::Value::from(secs)),
                settings::Scope::Project,
            );
            self.save_settings();
        }
        // "Nothing to show" without runs (D-239).
        for link in self.run.take_empty_links() {
            match link {
                debug::EmptyLink::Choose => {
                    self.perform_action_without_cx(tree, &run::CHOOSE_RUN);
                }
                debug::EmptyLink::Help => self.show_docs(tree, Some("run-configurations")),
            }
        }
        self.run.sync_empty(tree);
        if out.show || out.focus {
            let tw = run::Run::action();
            if let Some((a, w)) = self.find_tool_window(&tw)
                && (out.focus || !(self.areas[a].shown == Some(w) && self.area_visible(tree, a)))
            {
                // D-637: "Focus run/debug tool window when started".
                self.show_tool_window(tree, &tw, out.focus);
            }
        }
        if let Some(n) = out.notice {
            self.notice = Some(n);
        }
        // The Run window's Debug: the same configuration, debugged.
        if let Some(name) = out.debug {
            self.debug_configuration(tree, &name);
        }
        // Some of a run's tests again (D-185): Rerun Failed in the same tab;
        // a test's (or module's) Run or Debug as a configuration of its own.
        if let Some(r) = out.run_tests {
            self.run_tests(tree, r);
        }
        if let Some(name) = out.goto_test {
            self.goto_test(tree, &name);
        }
        // View Difference (D-623): a failed equality's sides, as
        // IntelliJ's Comparison Failure.
        if let Some((test, expected, actual)) = out.diff {
            let path = self.root_dir.join(format!("Comparison Failure ({test})"));
            self.diff_tab_as_path = true;
            self.open_diff_texts(tree, &path, expected, actual, "Expected", "Actual");
            self.diff_tab_as_path = false;
        }
        // Its gear: Edit Configurations at that configuration.
        if let Some(name) = out.edit {
            if self.run_configs.get(&name).is_some() {
                self.run_configs.selected = Some(name);
            }
            self.edit_run_configs(tree);
        }
    }

    /// Run or debug some of a configuration's tests (D-185).
    fn run_tests(&mut self, tree: &mut WidgetTree, r: run::RunTests) {
        let Some(c) = self.run_configs.get(&r.config).cloned() else {
            self.notice = Some(format!("The configuration \"{}\" is gone", r.config));
            return;
        };
        let Some((for_tests, format)) = self.run_configs.kind(&c.kind).and_then(|t| {
            let f = t.for_tests?;
            Some((f, t.tests))
        }) else {
            self.notice = Some("These tests can't be run on their own".into());
            return;
        };
        let values = for_tests(&c.values, &r.tests);
        if r.same_tab {
            // Rerun Failed Tests: the same configuration's tab.
            let once = run_configs::RunConfiguration {
                values: values.clone(),
                ..c.clone()
            };
            let format = format.and_then(|f| f(&values));
            match self.run_configs.command(&self.root_dir, &once) {
                Ok(cmd) => self.run.start(cmd, format),
                Err(e) => self.notice = Some(e),
            }
            return;
        }
        let name = if r.tests.len() == 1 {
            format!("Test {}", r.label)
        } else {
            format!("Tests in {}", r.label)
        };
        let n = self.run_configs.temporary(&c.kind, &name, values);
        if r.debug {
            self.debug_configuration(tree, &n);
        } else {
            self.run_configuration(&n);
        }
    }

    /// Go to a test's (or module's) source (D-185): a ▶ for it in an open
    /// editor, else in the project's files.
    fn goto_test(&mut self, tree: &mut WidgetTree, name: &str) {
        let docs = self.all_docs();
        for (editor, path) in &docs {
            if let Some(m) = self
                .markers
                .get(editor)
                .and_then(|(_, ms)| ms.iter().find(|m| m.test.as_deref() == Some(name)))
            {
                let (p, l) = (path.clone(), m.line);
                self.jump(tree, &p, Some((l as u32, 0)));
                return;
            }
        }
        // The project's files of a language with runnables, not in
        // excluded folders (at most a few thousand looked at).
        let exts: Vec<&'static str> = self
            .run_markers
            .iter()
            .flat_map(|(e, _)| e.iter().copied())
            .collect();
        let mut stack = vec![self.root_dir.clone()];
        let mut looked = 0;
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                let file_name = e.file_name().to_string_lossy().into_owned();
                if p.is_dir() {
                    let rel = p
                        .strip_prefix(&self.root_dir)
                        .map(|r| r.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    if !file_name.starts_with('.')
                        && !oxide_index::is_excluded(&rel, &self.excluded)
                    {
                        stack.push(p);
                    }
                    continue;
                }
                let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
                if !exts.contains(&ext) {
                    continue;
                }
                looked += 1;
                if looked > 5000 {
                    break;
                }
                let Ok(text) = std::fs::read_to_string(&p) else {
                    continue;
                };
                let Some((_, find)) = self.run_markers.iter().find(|(e, _)| e.contains(&ext))
                else {
                    continue;
                };
                if let Some(m) = find
                    .markers(&p, &text)
                    .into_iter()
                    .find(|m| m.test.as_deref() == Some(name))
                {
                    self.jump(tree, &p, Some((m.line as u32, 0)));
                    return;
                }
            }
        }
        self.notice = Some(format!("Can't find {name}"));
    }

    /// A file's program to run from the Project tree (D-620): its first ▶
    /// that isn't a test (a `main`), from the file on disk (under 1 MB;
    /// editors autosave).
    fn file_main_marker(&self, path: &Path) -> Option<profile::RunMarker> {
        if !path.is_file() {
            return None;
        }
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
        let (_, find) = self.run_markers.iter().find(|(e, _)| e.contains(&ext))?;
        if std::fs::metadata(path).ok()?.len() > 1 << 20 {
            return None;
        }
        let text = std::fs::read_to_string(path).ok()?;
        find.markers(path, &text)
            .into_iter()
            .find(|m| m.test.is_none())
    }

    /// The configuration running the selection's tests (D-621, D-633):
    /// a profile's for one folder, or for the files among the selection
    /// whose ▶s include a test (IntelliJ's "Test multiple selected
    /// files" for several; folders in a selection of several are left
    /// out, as there).
    fn tests_in_paths(&self, paths: &[PathBuf]) -> Option<profile::RunRequest> {
        if self.tests_in.is_empty() {
            return None;
        }
        let with_tests = |path: &Path| -> Option<()> {
            let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
            let (_, find) = self.run_markers.iter().find(|(e, _)| e.contains(&ext))?;
            if std::fs::metadata(path).ok()?.len() > 1 << 20 {
                return None;
            }
            let text = std::fs::read_to_string(path).ok()?;
            find.markers(path, &text)
                .iter()
                .any(|m| m.test.is_some())
                .then_some(())
        };
        let asked: Vec<PathBuf> = match paths {
            [one] if one.is_dir() => vec![one.clone()],
            _ => paths
                .iter()
                .filter(|p| p.is_file() && with_tests(p).is_some())
                .cloned()
                .collect(),
        };
        if asked.is_empty() {
            return None;
        }
        self.tests_in.iter().find_map(|f| f(&asked))
    }

    /// Run Context Configuration in the Project tree (D-621): the
    /// selected file's program, else its tests or a folder's.
    fn tree_context_marker(&self, tree: &mut WidgetTree) -> Option<profile::RunMarker> {
        let view = self.project_tree_view(tree)?;
        let focus = tree.focused()?;
        if !tree.is_descendant_or_self(focus, view) {
            return None;
        }
        let selected = tree
            .get_mut_quiet::<oxide_ui::tree::TreeView>(view)
            .map(|v| v.selected_paths())
            .unwrap_or_default();
        if let [path] = selected.as_slice()
            && let Some(m) = self.file_main_marker(path)
        {
            return Some(m);
        }
        let r = self.tests_in_paths(&selected)?;
        Some(profile::RunMarker {
            line: 0,
            kind: r.kind,
            name: r.name,
            values: r.values,
            test: None,
        })
    }

    /// The run marker at the caret's line or the nearest above it in the
    /// active editor (Run Context Configuration).
    fn context_marker(&self, tree: &mut WidgetTree) -> Option<profile::RunMarker> {
        let editor = self.editors.active()?.editor;
        let caret = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| e.buffer.char_to_line_col(e.buffer.caret()).0)?;
        let (_, ms) = self.markers.get(&editor)?;
        ms.iter().rev().find(|m| m.line <= caret).cloned()
    }

    /// Profiles' file icons (D-112), for editor tabs too (D-131).
    /// The coding agents installed (ADR 0014), for the Agents window and
    /// new sessions. Sessions remembered for the project are kept (when
    /// the workbench remembers state).
    /// The coding agents contributed (ADR 0014), and a custom one (D-261):
    /// Settings ▸ Tools ▸ AI Agents turns each on or off and gives the
    /// custom one's name and command.
    /// Environment for coding agents' processes, from profiles (D-267).
    pub fn set_agent_env(&mut self, env: Vec<(String, String)>) {
        self.agent_env = env;
    }

    pub fn set_agents(&mut self, mut list: Vec<agents::AgentContribution>) {
        let store = self
            .persist
            .then(|| state::project_dir(&self.root_dir).map(|d| d.join("agents.json")))
            .flatten();
        list.push(agents::AgentContribution {
            id: agents::CUSTOM,
            name: "Custom agent".into(),
            icon: Some(oxide_ui::icons::tool_window_agents().clone()),
            command: agents::custom_command(""),
            default_enabled: false,
            limits: None,
            subagents: None,
        });
        // Keys live as long as the settings (declared once a run).
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let page = agents::SETTINGS_PAGE;
        let mut defs: Vec<settings::SettingDef> = list
            .iter()
            .map(|a| {
                settings::SettingDef::bool(
                    leak(agents::enabled_key(a.id)),
                    leak(format!("Enable {}", a.name)),
                    page,
                    a.default_enabled,
                )
                .section("Agents")
            })
            .collect();
        defs.push(settings::SettingDef {
            help: "Agents that take instructions from OxIDE are asked to put decisions that are yours to make (unclear requests, real trade-offs) to you as questions, answered in a card above the prompt. Applies to sessions started from then on.",
            ..settings::SettingDef::bool(
                agents::ASK_QUESTIONS_KEY,
                "Encourage agents to ask questions",
                page,
                true,
            )
            .section("Behaviour")
        });
        defs.push(
            settings::SettingDef::text(
                "agents.custom.name",
                "Custom agent's name",
                page,
                "Custom agent",
            )
            .section("Custom Agent"),
        );
        defs.push(settings::SettingDef {
            help: "Any agent that speaks ACP, with its arguments (quotes group words).",
            ..settings::SettingDef::text(
                "agents.custom.command",
                "Custom agent's command",
                page,
                "",
            )
            .section("Custom Agent")
        });
        self.settings.declare(defs);
        let panel = std::mem::take(&mut self.agents);
        self.agents = panel.with_agents(list, store);
        self.agents.set_env(self.agent_env.clone());
        self.apply_agent_settings();
    }

    /// Which agents are on, and the custom one, from Settings (D-261).
    fn apply_agent_settings(&mut self) {
        let settings = &self.settings;
        self.agents
            .set_enabled(|id| settings.bool(&agents::enabled_key(id)));
        self.agents
            .set_ask_questions(settings.bool(agents::ASK_QUESTIONS_KEY));
        let name = self.settings.text("agents.custom.name");
        let name = if name.trim().is_empty() {
            "Custom agent".to_string()
        } else {
            name.trim().to_string()
        };
        let command = agents::custom_command(&self.settings.text("agents.custom.command"));
        self.agents.set_command(agents::CUSTOM, &name, command);
    }

    /// The agents' requests (ADR 0014): their tabs, files, reviews and
    /// undos.
    fn run_agents(&mut self, tree: &mut WidgetTree) {
        self.sync_available(tree, &agents::action());
        let wake = self.waker.clone().map(|w| {
            let w: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(move || w.wake());
            w
        });
        let branch = self.git.repo.as_ref().map(|_| {
            self.git
                .branches
                .current
                .clone()
                .unwrap_or_else(|| "detached".into())
        });
        self.agents.set_branch(branch);
        for effect in self.agents.poll(tree, wake) {
            self.agent_effect(tree, effect);
        }
        // Chats' tabs spin while their agent works, and show a dot while
        // it waits for you (D-474).
        let mut changed = false;
        for (container, working, needs_input) in self.agents.tab_states() {
            for g in std::iter::once(&mut self.editors).chain(self.other_groups.iter_mut()) {
                if let Some(d) = g.docs.iter_mut().find(|d| d.editor == container)
                    && (d.working, d.needs_input) != (working, needs_input)
                {
                    d.working = working;
                    d.needs_input = needs_input;
                    changed = true;
                }
            }
        }
        if changed {
            self.editors.sync_modified(tree);
            for g in &mut self.other_groups {
                g.sync_modified(tree);
            }
        }
    }

    /// One of the IDE's tools, called by an agent (D-368): the Preview
    /// window driven. Calls that start a build answer once it's done.
    fn run_agent_tool(&mut self, tree: &mut WidgetTree, call: agent_tools::ToolCall) {
        use agent_tools::text;
        let args = call.arguments.clone();
        let fail = |me: &Self, why: String| me.agents.answer_tool(&call, text(why, true));
        if let Some(result) = agent_tools::docs_call(&self.docs, &call.name, &args) {
            return self.agents.answer_tool(&call, result);
        }
        match call.name.as_str() {
            "preview_list" | "preview_show" => {
                let Some(file) = args["file"].as_str().filter(|f| !f.is_empty()) else {
                    return fail(self, "Say which file (`file`).".into());
                };
                let path = if Path::new(file).is_absolute() {
                    PathBuf::from(file)
                } else {
                    self.root_dir.join(file)
                };
                let Some(c) = self.editors.live.iter().find(|c| c.handles(&path)).cloned() else {
                    return fail(
                        self,
                        format!("{file}: the IDE has no previews for this kind of file."),
                    );
                };
                // Its text as it is in an editor, else on disk.
                let open = self
                    .all_docs()
                    .into_iter()
                    .find(|(_, p)| *p == path)
                    .and_then(|(e, _)| tree.get_mut_quiet::<EditorView>(e))
                    .map(|e| e.buffer.text());
                let Some(source) = open.or_else(|| std::fs::read_to_string(&path).ok()) else {
                    return fail(self, format!("{file}: no such file."));
                };
                let markers = (c.find)(&path, &source);
                let listed = || {
                    markers
                        .iter()
                        .enumerate()
                        .map(|(i, m)| format!("{i}: {} (line {})", m.name, m.line + 1))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                if markers.is_empty() {
                    return fail(self, format!("{file} has no previews."));
                }
                if call.name == "preview_list" {
                    return self.agents.answer_tool(&call, text(listed(), false));
                }
                let index = match &args["preview"] {
                    serde_json::Value::Null => Some(0),
                    serde_json::Value::Number(n) => n.as_u64().map(|n| n as usize),
                    serde_json::Value::String(s) => markers
                        .iter()
                        .position(|m| m.name.eq_ignore_ascii_case(s.trim()))
                        .or_else(|| s.trim().parse().ok()),
                    _ => None,
                }
                .filter(|&i| i < markers.len());
                let Some(index) = index else {
                    return fail(self, format!("No such preview. {file} has:\n{}", listed()));
                };
                self.preview_panel.send(tree, &path, index, c);
                let action = Self::preview_action();
                self.show_tool_window(tree, &action, false);
                self.wait_for_preview(tree, call);
            }
            "preview_configure" => {
                let Some(status) = self.preview_panel.status() else {
                    return fail(self, "Nothing is showing: show a preview first.".into());
                };
                let mut changed = false;
                if let Some(d) = args["device"].as_str().map(str::trim) {
                    let found = status.devices.iter().position(|(id, name)| {
                        id.eq_ignore_ascii_case(d) || name.eq_ignore_ascii_case(d)
                    });
                    match found {
                        Some(i) => {
                            self.preview_panel.choose_device(i);
                            changed = true;
                        }
                        None => {
                            let names: Vec<&str> =
                                status.devices.iter().map(|(_, n)| n.as_str()).collect();
                            return fail(
                                self,
                                if names.is_empty() {
                                    "This preview shows in one place only.".into()
                                } else {
                                    format!("No device {d}. There are: {}.", names.join(", "))
                                },
                            );
                        }
                    }
                }
                match args["appearance"].as_str() {
                    Some("dark") => {
                        self.preview_panel.set_dark(true);
                        changed = true;
                    }
                    Some("light") => {
                        self.preview_panel.set_dark(false);
                        changed = true;
                    }
                    Some(other) => {
                        return fail(self, format!("No appearance {other}: light or dark."));
                    }
                    None => {}
                }
                if changed {
                    self.wait_for_preview(tree, call);
                } else {
                    let s = preview_report(&self.root_dir, Some(&status));
                    self.agents.answer_tool(&call, text(s, false));
                }
            }
            "preview_refresh" => {
                if self.preview_panel.status().is_none() {
                    return fail(self, "Nothing is showing: show a preview first.".into());
                }
                self.preview_panel.refresh();
                self.wait_for_preview(tree, call);
            }
            "preview_status" => {
                let status = self.preview_panel.status();
                let s = preview_report(&self.root_dir, status.as_ref());
                self.agents.answer_tool(&call, text(s, false));
            }
            other => fail(self, format!("No tool {other}.")),
        }
    }

    /// Answer `call` once the preview has settled (D-368): built or
    /// failed after what it asked, or nothing happened for a while.
    fn wait_for_preview(&mut self, tree: &mut WidgetTree, call: agent_tools::ToolCall) {
        let generation = self.preview_panel.status().map_or(0, |s| s.generation);
        self.preview_waits
            .push((call, generation, std::time::Instant::now()));
        self.run_preview_waits(tree);
    }

    /// The agents' tool calls waiting on the preview, answered once it
    /// settles (each frame while any wait; a timed redraw keeps checking).
    fn run_preview_waits(&mut self, tree: &mut WidgetTree) {
        if self.preview_waits.is_empty() {
            return;
        }
        use preview_panel::PaneState;
        let now = std::time::Instant::now();
        let status = self.preview_panel.status();
        let waits = std::mem::take(&mut self.preview_waits);
        for (call, generation, asked) in waits {
            let waited = now.duration_since(asked);
            let quiet = waited >= std::time::Duration::from_secs(2);
            let settled = match &status {
                Some(s) => match s.state {
                    PaneState::Ready | PaneState::Failed(_) => s.generation > generation || quiet,
                    PaneState::Idle => waited >= std::time::Duration::from_secs(5),
                    PaneState::Working(_) => false,
                },
                None => quiet,
            };
            if settled || waited >= std::time::Duration::from_secs(180) {
                let failed = status
                    .as_ref()
                    .is_some_and(|s| matches!(s.state, PaneState::Failed(_)));
                let report = preview_report(&self.root_dir, status.as_ref());
                self.agents
                    .answer_tool(&call, agent_tools::text(report, failed));
            } else {
                self.preview_waits.push((call, generation, asked));
            }
        }
        if !self.preview_waits.is_empty() {
            tree.invalidate_at(
                oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                now + std::time::Duration::from_millis(250),
            );
        }
    }

    /// Do what the agents ask (ADR 0014, D-261).
    fn agent_effect(&mut self, tree: &mut WidgetTree, effect: agents::Effect) {
        match &effect {
            agents::Effect::Tool(call) => self.run_agent_tool(tree, call.clone()),
            agents::Effect::ShowTab {
                container,
                title,
                icon,
            } => {
                if !self.select_tab(tree, *container) {
                    let path = self.root_dir.join(tab_name(title));
                    let i = self.editors.add_widget(tree, &path, *container);
                    self.editors.docs[i].icon = icon.clone();
                    self.editors.refresh_tabs(tree);
                }
            }
            agents::Effect::AgentMenu { agents, at } => {
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let mut acts = Vec::new();
                let mut entries: Vec<MenuEntry> = Vec::new();
                for (i, name, why) in agents {
                    acts.push(CtxAct::AgentNew(*i));
                    let title = match why {
                        Some(w) => format!("{name} ({w})"),
                        None => name.clone(),
                    };
                    entries.push(
                        MenuRow::new(title, acts.len() - 1)
                            .enabled(why.is_none())
                            .into(),
                    );
                }
                entries.push(MenuEntry::Separator);
                acts.push(CtxAct::AgentSettings);
                entries.push(MenuRow::new("Configure Agents…", acts.len() - 1).into());
                self.show_ctx_menu(tree, entries, acts, *at);
            }
            agents::Effect::AssetsMenu { chat, at, items } => {
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let mut acts: Vec<CtxAct> = Vec::new();
                let mut entries: Vec<MenuEntry> = Vec::new();
                let mut section = "";
                for item in items {
                    if item.section != section {
                        section = &item.section;
                        if !entries.is_empty() {
                            entries.push(MenuEntry::Separator);
                        }
                        acts.push(CtxAct::CopyText(String::new()));
                        entries.push(
                            MenuRow::new(section.to_string(), acts.len() - 1)
                                .enabled(false)
                                .into(),
                        );
                    }
                    let (open, copy, insert) = match &item.target {
                        agents::AssetTarget::Url(u) => (
                            CtxAct::OpenUrl(u.clone()),
                            ("Copy Link", u.clone()),
                            u.clone(),
                        ),
                        agents::AssetTarget::File(p) => (
                            CtxAct::OpenFile(p.clone()),
                            ("Copy Path", p.display().to_string()),
                            format!(
                                "`{}`",
                                p.strip_prefix(&self.root_dir).unwrap_or(p).display()
                            ),
                        ),
                    };
                    let mut sub: Vec<MenuEntry> = Vec::new();
                    acts.push(open);
                    sub.push(MenuRow::new("Open", acts.len() - 1).into());
                    acts.push(CtxAct::CopyText(copy.1));
                    sub.push(MenuRow::new(copy.0, acts.len() - 1).into());
                    acts.push(CtxAct::AgentInsert(*chat, insert));
                    sub.push(MenuRow::new("Add to Message", acts.len() - 1).into());
                    entries.push(MenuRow::submenu(&item.label, sub).into());
                }
                self.show_ctx_menu(tree, entries, acts, *at);
            }
            agents::Effect::ChangeMenu { chat, path, at } => {
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let acts = vec![
                    CtxAct::AgentFileDiff(*chat, path.clone()),
                    CtxAct::OpenFile(path.clone()),
                    CtxAct::AgentRollback(*chat, Some(path.clone()), 1),
                ];
                let entries: Vec<MenuEntry> = vec![
                    MenuRow::new("Show Diff", 0).into(),
                    MenuRow::new("Open File", 1).into(),
                    MenuEntry::Separator,
                    MenuRow::new("Rollback…", 2).into(),
                ];
                self.show_ctx_menu(tree, entries, acts, *at);
            }
            agents::Effect::MessageMenu {
                chat,
                entry,
                user,
                can_fork,
                at,
            } => {
                use agents::MessageAct as M;
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let mut rows: Vec<(&str, M)> = vec![("Copy", M::Copy)];
                if *user {
                    rows.push(("Edit", M::Edit));
                    rows.push(("Run Again", M::RunAgain));
                } else {
                    rows.push(("Quote Reply", M::Quote));
                }
                if *can_fork {
                    rows.push(("Fork Session", M::Fork));
                }
                let acts: Vec<CtxAct> = rows
                    .iter()
                    .map(|(_, a)| CtxAct::AgentMessage(*chat, *entry, *a))
                    .collect();
                let entries: Vec<MenuEntry> = rows
                    .iter()
                    .enumerate()
                    .map(|(k, (t, _))| MenuRow::new(*t, k).into())
                    .collect();
                self.show_ctx_menu(tree, entries, acts, *at);
            }
            agents::Effect::ContextMenu { chat, at } => {
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let acts = vec![
                    CtxAct::AgentSend(*chat, "/context".into()),
                    CtxAct::AgentSend(*chat, "/compact".into()),
                ];
                let entries: Vec<MenuEntry> = vec![
                    MenuRow::new("Show Context Usage", 0).into(),
                    MenuRow::new("Compact Session", 1).into(),
                ];
                self.show_ctx_menu(tree, entries, acts, *at);
            }
            agents::Effect::ReviewText { path, before } => {
                self.open_diff(tree, path, before.clone(), "At the session's start");
            }
            agents::Effect::Accept { files, skipped } => {
                let mut what = match files.len() {
                    1 => "Copy the agent's changes to 1 file into your checkout?".to_string(),
                    n => format!("Copy the agent's changes to {n} files into your checkout?"),
                };
                if !skipped.is_empty() {
                    what.push_str(&format!(
                        " {} you've changed since will be left as they are.",
                        skipped.len()
                    ));
                }
                let (dialog, choice) = oxide_ui::kit::widgets::Dialog::show(
                    tree,
                    "Accept Changes",
                    &[what.as_str(), "Local History keeps what they are now."],
                    &["Accept", "Cancel"],
                    0,
                    1,
                );
                self.accept_confirm = Some((dialog, choice, files.clone(), skipped.clone()));
            }
            agents::Effect::CopyText(t) => {
                #[cfg(not(test))]
                oxide_ui::clipboard::set(t);
                #[cfg(test)]
                let _ = t;
            }
            agents::Effect::ConfirmRollback { chat, path, files } => {
                self.run_ctx_act(tree, CtxAct::AgentRollback(*chat, path.clone(), *files));
            }
            agents::Effect::ChangesMenu { chat, at } => {
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let acts = vec![
                    CtxAct::AgentChanges(*chat, false),
                    CtxAct::AgentChanges(*chat, true),
                ];
                let entries: Vec<MenuEntry> = vec![
                    MenuRow::new("Review Code", 0).into(),
                    MenuRow::new("Undo All Changes", 1).into(),
                ];
                self.show_ctx_menu(tree, entries, acts, *at);
            }
            agents::Effect::Read {
                path, line, limit, ..
            } => {
                let text = self.text_now(tree, path);
                let r = text
                    .map(|t| Some(oxide_acp::slice_lines(&t, *line, *limit)))
                    .ok_or_else(|| format!("can't read {}", path.display()));
                self.agents.answer(&effect, r);
            }
            agents::Effect::Write { path, content, .. } => {
                let r = self.agent_write(tree, path, content);
                self.agents.answer(&effect, r);
            }
            agents::Effect::Review { path, steps } => self.review_agent_edit(tree, path, steps),
            agents::Effect::ReviewAll(files) => {
                for (path, steps) in files {
                    self.review_agent_edit(tree, path, steps);
                }
            }
            // Back as it was; Local History keeps what it is now.
            agents::Effect::Undo { path, steps } => {
                let now = self.text_now(tree, path);
                match agents::revert(now.as_deref(), steps) {
                    Ok(Some(text)) => {
                        if let Err(e) = self.agent_write(tree, path, &text) {
                            self.notice = Some(format!("Can't undo: {e}"));
                        }
                    }
                    // The agent made it: it goes (to the Trash).
                    Ok(None) => self.delete_path(tree, path),
                    Err(e) => self.notice = Some(format!("Can't undo {}: {e}", file_name(path))),
                }
            }
            agents::Effect::Retitle { container, title } => {
                let path = self.root_dir.join(tab_name(title));
                let c = *container;
                for g in std::iter::once(&mut self.editors).chain(self.other_groups.iter_mut()) {
                    if let Some(i) = g.docs.iter().position(|d| d.editor == c) {
                        let from = g.docs[i].path.clone();
                        g.retarget(tree, &|p: &Path| (p == from).then(|| path.clone()));
                    }
                }
            }
            agents::Effect::AttachMenu { chat, at } => self.show_attach_menu(tree, *chat, *at),
            agents::Effect::SessionMenu { id, title, at } => {
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let acts = vec![
                    CtxAct::RenameSession(id.clone(), title.clone()),
                    CtxAct::DeleteSession(id.clone(), title.clone()),
                ];
                let entries: Vec<MenuEntry> = vec![
                    MenuRow::new("Rename…", 0).into(),
                    MenuRow::new("Delete…", 1).into(),
                ];
                self.show_ctx_menu(tree, entries, acts, *at);
            }
            agents::Effect::OpenSettings => {
                self.settings_dialog.show(tree, &self.settings, true);
                self.settings_dialog
                    .select_page(tree, agents::SETTINGS_PAGE);
            }
            agents::Effect::CloseTab(container) => self.close_tab(tree, *container),
            agents::Effect::Notice(n) => self.notice = Some(n.clone()),
        }
    }

    /// A worktree's changes written into your checkout (D-267), as an
    /// agent's writes are: Local History keeps each file's text, open
    /// editors take the new; deleted files go to the Trash.
    fn accept_files(
        &mut self,
        tree: &mut WidgetTree,
        files: &[(PathBuf, Option<String>)],
        skipped: &[PathBuf],
    ) {
        let mut done = 0;
        for (path, text) in files {
            match text {
                Some(t) => match self.agent_write(tree, path, t) {
                    Ok(_) => done += 1,
                    Err(e) => self.notice = Some(format!("Can't write {}: {e}", file_name(path))),
                },
                None => {
                    self.delete_path(tree, path);
                    done += 1;
                }
            }
        }
        let mut msg = match done {
            1 => "Accepted 1 file into your checkout".to_string(),
            n => format!("Accepted {n} files into your checkout"),
        };
        if !skipped.is_empty() {
            let names: Vec<String> = skipped.iter().map(|p| file_name(p)).collect();
            msg.push_str(&format!(
                "; left out what you changed: {}",
                names.join(", ")
            ));
        }
        self.notice = Some(msg);
    }

    /// A diff of what the file was before the agent's edits against now.
    fn review_agent_edit(&mut self, tree: &mut WidgetTree, path: &Path, steps: &[agents::Step]) {
        let now = self.text_now(tree, path);
        match agents::revert(now.as_deref(), steps) {
            Ok(before) => self.open_diff(
                tree,
                path,
                before.unwrap_or_default(),
                "Before the agent's edit",
            ),
            Err(e) => self.notice = Some(format!("Can't review {}: {e}", file_name(path))),
        }
    }

    /// A chat's Add menu (D-261): the selection in each open file that has
    /// one, then the open files.
    /// The chat's + menu, as Air's (D-287): Reference a File (@), which
    /// types `@` and opens the file lookup, and Attach Image…, the file
    /// picker for images and videos. The open files are first in the
    /// lookup; a selection goes by the editor's Add to Agent Chat.
    fn show_attach_menu(&mut self, tree: &mut WidgetTree, chat: usize, at: (f32, f32)) {
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        let acts = vec![CtxAct::StartMention(chat), CtxAct::ChooseFiles(chat)];
        let entries: Vec<MenuEntry> = vec![
            MenuRow::new("Reference a File", 0)
                .icon(oxide_ui::icons::attach())
                .keys("@")
                .into(),
            MenuRow::new("Attach Image\u{2026}", 1)
                .icon(oxide_ui::icons::picture())
                .into(),
        ];
        self.show_ctx_menu(tree, entries, acts, at);
    }

    /// A file's text as the user sees it: an open editor's, else the
    /// disk's.
    fn text_now(&self, tree: &mut WidgetTree, path: &Path) -> Option<String> {
        let open = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| p == path)
            .and_then(|(e, _)| tree.get_mut_quiet::<EditorView>(e).map(|e| e.buffer.text()));
        open.or_else(|| oxide_text::read_text(path).ok().map(|(t, _)| t))
    }

    /// An agent writes a file (D-260): Local History keeps what it was;
    /// it's written to disk and every editor showing it takes the new text
    /// as one undoable edit. What it was (`None`: a new file).
    fn agent_write(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        content: &str,
    ) -> Result<Option<String>, String> {
        let before = self.text_now(tree, path);
        if let Some(b) = &before {
            self.history.record(path, b, "Before an agent's edit");
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, content).map_err(|e| e.to_string())?;
        if let Ok((disk, format)) = oxide_text::read_text(path) {
            for (editor, p) in self.all_docs() {
                if p == path {
                    Self::load_from_disk(tree, editor, &disk, format);
                }
            }
        }
        Ok(before)
    }

    /// Languages' comment syntax (D-251), for editors opened from now.
    pub fn set_comments(&mut self, comments: Vec<language::CommentContribution>) {
        self.comments = comments;
    }

    /// Languages' pairs (D-583), for files opened from now (and every
    /// open one when the settings change).
    pub fn set_pairs(&mut self, pairs: Vec<language::PairsContribution>) {
        self.pairs = pairs;
    }

    /// Languages' readers of functions and calls, for Change Signature
    /// (D-603).
    pub fn set_signatures(&mut self, sigs: Vec<language::SignatureContribution>) {
        self.signatures = sigs;
    }

    /// A live template chosen in ⌘J's popup goes in (D-627).
    pub(crate) fn run_live_templates(&mut self, tree: &mut WidgetTree) {
        if self.live_templates.is_open()
            && let Some((editor, complete)) = self.live_templates.run(tree)
        {
            self.after_live_template(tree, editor, complete);
        }
    }

    /// A live template went into `editor` (D-627): not typing, for the
    /// lookup; completion opens at a `complete()` field.
    fn after_live_template(&mut self, tree: &mut WidgetTree, editor: WidgetId, complete: bool) {
        self.analysis.completion.edited_for_user(tree, editor);
        self.params.edited_for_user(tree, editor);
        if complete {
            self.analysis.complete_now = true;
        }
    }

    /// Languages' live templates (D-627).
    pub fn set_live_templates(
        &mut self,
        contributions: Vec<live_templates::LiveTemplatesContribution>,
    ) {
        self.live_templates = live_templates::Engine::new(contributions);
        self.live_templates.root = Some(self.root_dir.clone());
        // What stops Apply on Live Templates (D-647), IntelliJ's: the
        // page's working copy's problem, else the draft's.
        let built_in = self.live_templates.built_in.clone();
        let page = self.live_templates_problem.clone();
        self.settings_dialog.validator = Some(Rc::new(move |s: &settings::Settings| {
            let templates = live_templates::effective(
                &built_in,
                &live_templates::from_json(&s.live_templates()),
            );
            page.borrow()
                .clone()
                .or_else(|| live_templates_page::problem(&templates))
                .map(|m| (settings_dialog::LIVE_TEMPLATES_PAGE.to_string(), m))
        }));
        let user = self.settings.live_templates();
        self.live_templates.sync_settings(&user);
        self.sync_space_expansion();
    }

    /// Settings ▸ Editor ▸ Live Templates' "By default expand with"
    /// (D-643).
    fn expand_default(&self) -> live_templates::ExpandWith {
        live_templates::ExpandWith::from_setting(
            &self.settings.text(live_templates::EXPAND_WITH_KEY),
        )
    }

    /// The editors' check as Space is typed (D-643): the abbreviations
    /// that expand with Space, by the templates and settings now.
    fn sync_space_expansion(&mut self) {
        let names = self
            .live_templates
            .space_abbreviations(self.expand_default());
        oxide_editor::set_space_expansion(if names.is_empty() {
            None
        } else {
            Some(Rc::new(move |line: &str| {
                live_templates::abbreviation(line, names.iter().map(String::as_str)).is_some()
            }))
        });
    }

    /// A live template by Tab, Enter or Space (D-643): what the key did.
    fn expand_live_template(
        &mut self,
        tree: &mut WidgetTree,
        key: live_templates::ExpandWith,
    ) -> live_templates::Expanded {
        let Some(d) = self.editors.active() else {
            return live_templates::Expanded::No;
        };
        let (editor, path) = (d.editor, d.path.clone());
        let default = self.expand_default();
        let r = self
            .live_templates
            .expand_by_key(tree, editor, &path, key, default);
        if let live_templates::Expanded::Inserted(complete) = r {
            self.analysis.cancel_completion(tree);
            self.after_live_template(tree, editor, complete);
        }
        r
    }

    /// Space held back by an editor for a live template (D-643): it
    /// expands, else the space goes in after all.
    fn poll_space_expansion(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.editors.active() else {
            return;
        };
        let editor = d.editor;
        if !tree
            .get_mut_quiet::<EditorView>(editor)
            .is_some_and(|e| e.take_space_expansion())
        {
            return;
        }
        if self.expand_live_template(tree, live_templates::ExpandWith::Space)
            == live_templates::Expanded::No
            && let Some(e) = tree.get_mut::<EditorView>(editor)
        {
            e.buffer.type_text(" ");
            let f = tree.frame(editor);
            tree.invalidate(f);
        }
    }

    /// Languages' movers (D-604).
    pub fn set_moves(&mut self, moves: Vec<language::MoveContribution>) {
        self.moves = moves;
    }

    /// Move (D-611), RustRover's: the dialog; then each ticked item's
    /// references asked for; then the language's plan, its problems to
    /// confirm (Continue or Cancel), and the change or its preview in the
    /// Find window.
    fn run_move(&mut self, tree: &mut WidgetTree) {
        let Some(flow) = self.move_flow.take() else {
            return;
        };
        match flow {
            MoveFlow::Open { mut dialog, source } => match dialog.sync(tree) {
                None => self.move_flow = Some(MoveFlow::Open { dialog, source }),
                Some(move_dialog::Choice::Cancel) => {}
                Some(move_dialog::Choice::Refactor(a)) => self.move_find(tree, source, a, false),
                Some(move_dialog::Choice::Preview(a)) => self.move_find(tree, source, a, true),
            },
            MoveFlow::Finding(mut f) => {
                let mine: Vec<(usize, oxide_lsp::RequestId, Option<serde_json::Value>)> = self
                    .analysis
                    .answers
                    .extract_if(.., |(s, id, _)| {
                        f.asks.iter().any(|a| (a.1, a.2) == (*s, *id))
                    })
                    .collect();
                for (s, id, v) in mine {
                    let Some(i) = f.asks.iter().position(|a| (a.1, a.2) == (s, id)) else {
                        continue;
                    };
                    let (name_at, _, _) = f.asks.remove(i);
                    for (p, start, end) in locations(v.as_ref()) {
                        let Some(text) = self.text_now(tree, &p) else {
                            continue;
                        };
                        f.refs
                            .push((name_at, p, byte_at(&text, start)..byte_at(&text, end)));
                    }
                }
                if !f.asks.is_empty() {
                    self.move_flow = Some(MoveFlow::Finding(f));
                    return;
                }
                self.move_plan(tree, f);
            }
            MoveFlow::Conflicts {
                overlay,
                choice,
                find,
                outcome,
            } => match choice.take() {
                None => {
                    self.move_flow = Some(MoveFlow::Conflicts {
                        overlay,
                        choice,
                        find,
                        outcome,
                    })
                }
                Some(c) => {
                    tree.close_overlay(overlay);
                    if c == 0 {
                        self.move_go(tree, find, outcome);
                    }
                }
            },
            MoveFlow::Previewing { find, outcome, tag } => match self.usages.take_refactor(tree) {
                Some((t, go)) if t == tag => {
                    if go {
                        self.apply_move(tree, &find, outcome);
                    }
                }
                Some(_) | None => {
                    self.move_flow = Some(MoveFlow::Previewing { find, outcome, tag })
                }
            },
        }
    }

    /// Files dropped or pasted after Cut into folder `dir` (D-248): a
    /// language's move asks first, as RustRover's does (its dialog, the
    /// folder filled in); others move at once.
    fn move_into(&mut self, tree: &mut WidgetTree, paths: Vec<PathBuf>, dir: PathBuf) {
        // Into another folder of the project.
        let ours = paths.iter().all(|p| p.parent() != Some(dir.as_path()))
            && dir.starts_with(&self.root_dir)
            && self.files_mover(tree, &paths).is_some();
        if ours {
            self.start_move_files_into(tree, paths, Some(dir));
            return;
        }
        let moves = paths
            .into_iter()
            .filter_map(|p| Some((p.clone(), dir.join(p.file_name()?))))
            .collect();
        self.start_move(tree, moves);
    }

    /// The language that moves these files and folders itself, if one
    /// does (its mover's index), and what moves.
    fn files_mover(
        &self,
        tree: &mut WidgetTree,
        paths: &[PathBuf],
    ) -> Option<(usize, language::MoveFilesStart)> {
        let open = self.open_texts(tree);
        let read = |p: &Path| {
            open.get(p)
                .cloned()
                .or_else(|| oxide_text::read_text(p).ok().map(|(t, _)| t))
        };
        self.moves
            .iter()
            .enumerate()
            .find_map(|(i, m)| (m.files_start)(paths, &read).map(|s| (i, s)))
    }

    /// Move… for files and folders (F6 in the Project tool window, D-612):
    /// the dialog, the language's if it moves them (RustRover's "Move
    /// (Rust)"), else IntelliJ's plain one.
    fn start_move_files(&mut self, tree: &mut WidgetTree, paths: Vec<PathBuf>) {
        self.start_move_files_into(tree, paths, None);
    }

    /// The dialog, starting in `into` (a drop's or paste's folder) or the
    /// files' own.
    fn start_move_files_into(
        &mut self,
        tree: &mut WidgetTree,
        paths: Vec<PathBuf>,
        into: Option<PathBuf>,
    ) {
        let paths: Vec<PathBuf> = paths.into_iter().filter(|p| *p != self.root_dir).collect();
        if paths.is_empty() || self.files_flow.is_some() {
            return;
        }
        let mover = self.files_mover(tree, &paths);
        let elements = mover
            .as_ref()
            .map_or_else(|| paths.clone(), |(_, s)| s.elements.clone());
        let title = mover
            .as_ref()
            .map_or("Move", |(i, _)| self.moves[*i].files_title);
        let shown = |p: &Path| {
            p.strip_prefix(&self.root_dir)
                .unwrap_or(p)
                .display()
                .to_string()
        };
        let what = match elements.as_slice() {
            [one] if one.is_dir() => format!("Move directory {}", shown(one)),
            [one] => format!("Move file {}", shown(one)),
            all if all.iter().all(|p| p.is_dir()) => "Move specified directories".to_string(),
            all if all.iter().all(|p| !p.is_dir()) => "Move specified files".to_string(),
            _ => "Move specified files and directories".to_string(),
        };
        let dir = into
            .as_deref()
            .or_else(|| elements.first().and_then(|p| p.parent()))
            .map_or_else(String::new, shown);
        let dialog = move_dialog::MoveFilesDialog::show(tree, title, &what, &dir);
        self.files_flow = Some(FilesFlow::Open {
            dialog,
            paths,
            mover,
        });
    }

    /// Files of the same names in the folder moved to (D-649), IntelliJ's
    /// `CopyFilesOrDirectoriesHandler.checkFileExist`: asked about one
    /// at a time ("File 'X' already exists in directory 'Y'": Overwrite or
    /// Skip, and for all when several are moved); then the move of what's
    /// left. `all`: the for-all answer so far (0 Overwrite, 1 Skip).
    fn files_ask_existing(
        &mut self,
        tree: &mut WidgetTree,
        mut paths: Vec<PathBuf>,
        mover: Option<(usize, language::MoveFilesStart)>,
        a: move_dialog::FilesAnswer,
        mut done: Vec<PathBuf>,
        all: Option<usize>,
    ) {
        let target = {
            let t = PathBuf::from(a.target.trim());
            if t.is_absolute() {
                t
            } else {
                self.root_dir.join(t)
            }
        };
        let several = paths.len() > 1 || paths.iter().any(|p| p.is_dir());
        let clash = paths.iter().find(|p| {
            !done.contains(p)
                && p.is_file()
                && p.parent() != Some(target.as_path())
                && p.file_name().is_some_and(|n| target.join(n).is_file())
        });
        let Some(clash) = clash.cloned() else {
            if paths.is_empty() {
                return;
            }
            // What's skipped isn't moved; its declarations aren't asked
            // about.
            let mover = mover.map(|(i, mut st)| {
                st.elements
                    .retain(|e| paths.iter().any(|p| e.starts_with(p) || p.starts_with(e)));
                st.decls
                    .retain(|(f, _)| paths.iter().any(|p| f.starts_with(p)));
                (i, st)
            });
            return self.files_chosen(tree, paths, mover, a, target);
        };
        let name = clash
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let existing = target.join(&name);
        match all {
            Some(0) => {
                self.delete_path(tree, &existing);
                done.push(clash);
                return self.files_ask_existing(tree, paths, mover, a, done, all);
            }
            Some(_) => {
                paths.retain(|p| *p != clash);
                return self.files_ask_existing(tree, paths, mover, a, done, all);
            }
            None => {}
        }
        let message = format!(
            "File \u{2018}{name}\u{2019} already exists in directory \u{2018}{}\u{2019}",
            target.display()
        );
        let buttons: &[&str] = if several {
            &["Overwrite", "Skip", "Overwrite for all", "Skip for all"]
        } else {
            &["Overwrite", "Skip"]
        };
        let (overlay, choice) =
            oxide_ui::kit::widgets::Dialog::show(tree, "Move", &[&message], buttons, 0, 1);
        self.files_flow = Some(FilesFlow::Exists {
            overlay,
            choice,
            paths,
            mover,
            answer: a,
            done,
            clash,
        });
    }

    /// The files' dialog answered, nothing in the way: the references to
    /// find, then the plan.
    fn files_chosen(
        &mut self,
        tree: &mut WidgetTree,
        paths: Vec<PathBuf>,
        mover: Option<(usize, language::MoveFilesStart)>,
        a: move_dialog::FilesAnswer,
        target: PathBuf,
    ) {
        let Some((i, start)) = mover else {
            // No language moves these: as any file moves.
            if let Err(e) = std::fs::create_dir_all(&target) {
                self.notice = Some(format!("Can't make {}: {e}", target.display()));
                return;
            }
            let moves = paths
                .iter()
                .filter_map(|p| Some((p.clone(), target.join(p.file_name()?))))
                .collect();
            self.start_move(tree, moves);
            return;
        };
        let mut asks = Vec::new();
        if a.search_references {
            for (file, at) in &start.decls {
                if let Some((s, id)) =
                    self.sig_ask(tree, file, *at, "textDocument/references", Some(false))
                {
                    asks.push((file.clone(), *at, s, id));
                }
            }
        }
        let f = FilesFind {
            paths,
            mover: i,
            target,
            search: a.search_references,
            open: a.open_in_editor,
            asks,
            refs: Vec::new(),
        };
        if f.asks.is_empty() {
            self.files_plan(tree, f);
        } else {
            self.files_flow = Some(FilesFlow::Finding(f));
        }
    }

    /// Moving files and folders (D-612), each frame: the dialog answered,
    /// the references found, then the language's plan, its question or
    /// problems, and the change.
    fn run_move_files(&mut self, tree: &mut WidgetTree) {
        let Some(flow) = self.files_flow.take() else {
            return;
        };
        match flow {
            FilesFlow::Open {
                mut dialog,
                paths,
                mover,
            } => match dialog.sync(tree) {
                None => {
                    self.files_flow = Some(FilesFlow::Open {
                        dialog,
                        paths,
                        mover,
                    })
                }
                Some(None) => {}
                Some(Some(a)) => self.files_ask_existing(tree, paths, mover, a, Vec::new(), None),
            },
            FilesFlow::Exists {
                overlay,
                choice,
                mut paths,
                mover,
                answer,
                mut done,
                clash,
            } => {
                let Some(c) = choice.get() else {
                    if tree.is_overlay(overlay) {
                        self.files_flow = Some(FilesFlow::Exists {
                            overlay,
                            choice,
                            paths,
                            mover,
                            answer,
                            done,
                            clash,
                        });
                    }
                    return;
                };
                tree.close_overlay(overlay);
                let all = (c >= 2).then(|| c - 2);
                if c % 2 == 0 {
                    // Overwrite: the file there goes to the Trash.
                    let target = {
                        let t = PathBuf::from(answer.target.trim());
                        if t.is_absolute() {
                            t
                        } else {
                            self.root_dir.join(t)
                        }
                    };
                    if let Some(n) = clash.file_name() {
                        let existing = target.join(n);
                        self.delete_path(tree, &existing);
                    }
                    done.push(clash);
                } else {
                    paths.retain(|p| *p != clash);
                }
                self.files_ask_existing(tree, paths, mover, answer, done, all);
            }
            FilesFlow::Finding(mut f) => {
                let mine: Vec<(usize, oxide_lsp::RequestId, Option<serde_json::Value>)> = self
                    .analysis
                    .answers
                    .extract_if(.., |(s, id, _)| {
                        f.asks.iter().any(|a| (a.2, a.3) == (*s, *id))
                    })
                    .collect();
                for (s, id, v) in mine {
                    let Some(i) = f.asks.iter().position(|a| (a.2, a.3) == (s, id)) else {
                        continue;
                    };
                    let (file, at, _, _) = f.asks.remove(i);
                    for (p, start, end) in locations(v.as_ref()) {
                        let Some(text) = self.text_now(tree, &p) else {
                            continue;
                        };
                        f.refs.push((
                            file.clone(),
                            at,
                            p,
                            byte_at(&text, start)..byte_at(&text, end),
                        ));
                    }
                }
                if f.asks.is_empty() {
                    self.files_plan(tree, f);
                } else {
                    self.files_flow = Some(FilesFlow::Finding(f));
                }
            }
            FilesFlow::Confirm {
                overlay,
                choice,
                find,
                outcome,
                question,
            } => match choice.take() {
                None => {
                    self.files_flow = Some(FilesFlow::Confirm {
                        overlay,
                        choice,
                        find,
                        outcome,
                        question,
                    })
                }
                Some(c) => {
                    tree.close_overlay(overlay);
                    if c == 0 {
                        let mut outcome = outcome;
                        if question {
                            // Not in the module tree: the moves alone.
                            outcome.files.clear();
                            outcome.conflicts.clear();
                        }
                        self.files_apply(tree, &find, outcome);
                    }
                }
            },
        }
    }

    /// The language's plan for moving files, with the references found;
    /// its question or problems shown first, if any.
    fn files_plan(&mut self, tree: &mut WidgetTree, f: FilesFind) {
        let Some(mover) = self.moves.get(f.mover).cloned() else {
            return;
        };
        let open = self.open_texts(tree);
        let read = |p: &Path| {
            open.get(p)
                .cloned()
                .or_else(|| oxide_text::read_text(p).ok().map(|(t, _)| t))
        };
        let found = f.refs.clone();
        let refs = |file: &Path, at: usize| -> Vec<(PathBuf, std::ops::Range<usize>)> {
            found
                .iter()
                .filter(|(d, n, _, _)| d == file && *n == at)
                .map(|(_, _, p, r)| (p.clone(), r.clone()))
                .collect()
        };
        let request = language::MoveFilesRequest {
            paths: f.paths.clone(),
            target: f.target.clone(),
            search: f.search,
            read: &read,
            refs: &refs,
        };
        let outcome = match (mover.plan_files)(&request) {
            Ok(o) => o,
            Err(e) => {
                let _ = oxide_ui::kit::widgets::Dialog::show(tree, "Error", &[&e], &["OK"], 0, 0);
                return;
            }
        };
        let (title, lines, buttons, question) = if let Some(q) = &outcome.question {
            ("Move", vec![q.clone()], ["OK", "Cancel"], true)
        } else if !outcome.conflicts.is_empty() {
            (
                "Problems Detected",
                outcome.conflicts.clone(),
                ["Continue", "Cancel"],
                false,
            )
        } else {
            self.files_apply(tree, &f, outcome);
            return;
        };
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (overlay, choice) =
            oxide_ui::kit::widgets::Dialog::show(tree, title, &lines, &buttons, 0, 1);
        self.files_flow = Some(FilesFlow::Confirm {
            overlay,
            choice,
            find: f,
            outcome,
            question,
        });
    }

    /// Make the change: the files' edits, then the moves (as any move,
    /// D-248: open files follow), the moved files opened if asked.
    fn files_apply(
        &mut self,
        tree: &mut WidgetTree,
        f: &FilesFind,
        outcome: language::MoveFilesOutcome,
    ) {
        if let Err(e) = std::fs::create_dir_all(&f.target) {
            self.notice = Some(format!("Can't make {}: {e}", f.target.display()));
            return;
        }
        for (from, to) in &outcome.moves {
            if to.exists() {
                let name = to
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.notice = Some(format!("{name} already exists"));
                return;
            }
            // Saved first: the move takes what's on screen with it.
            self.editors.save_under(tree, from);
            for g in &mut self.other_groups {
                g.save_under(tree, from);
            }
        }
        let mut edit = oxide_lsp::WorkspaceEdit::default();
        for (path, new) in &outcome.files {
            let Some(old) = self.text_now(tree, path) else {
                continue;
            };
            let (r, t) = change_signature::minimal_edit(&old, new);
            edit.changes.push(oxide_lsp::FileChange::Edit {
                uri: oxide_lsp::path_to_uri(path),
                version: None,
                edits: vec![(
                    oxide_lsp::Range {
                        start: lsp_position(&old, r.start),
                        end: lsp_position(&old, r.end),
                    },
                    t,
                )],
            });
        }
        let edits = if edit.changes.is_empty() {
            Vec::new()
        } else {
            vec![edit]
        };
        let moves = outcome.moves.clone();
        self.finish_move(tree, moves.clone(), edits);
        if f.open {
            for (from, to) in &moves {
                if to.is_file() && !from.is_dir() {
                    let _ = self.open(tree, to);
                }
            }
        }
    }

    /// The open documents' texts, by path.
    fn open_texts(&self, tree: &mut WidgetTree) -> std::collections::HashMap<PathBuf, String> {
        self.all_docs()
            .into_iter()
            .filter_map(|(e, p)| Some((p, tree.get_mut_quiet::<EditorView>(e)?.buffer.text())))
            .collect()
    }

    /// The dialog answered: the target (made if new, in memory for now),
    /// then the items' references asked for (if searching).
    fn move_find(
        &mut self,
        tree: &mut WidgetTree,
        source: PathBuf,
        a: move_dialog::Answer,
        preview: bool,
    ) {
        let Some(mover) = language::move_for(&self.moves, &source) else {
            return;
        };
        let target = {
            let t = PathBuf::from(a.target.trim());
            if t.is_absolute() {
                t
            } else {
                self.root_dir.join(t)
            }
        };
        let Some(text) = self.text_now(tree, &source) else {
            return;
        };
        let created = if self.text_now(tree, &target).is_some() {
            Vec::new()
        } else {
            let open = self.open_texts(tree);
            let read = |p: &Path| {
                open.get(p)
                    .cloned()
                    .or_else(|| oxide_text::read_text(p).ok().map(|(t, _)| t))
            };
            match (mover.new_target)(&target, &read) {
                Ok(e) => e,
                Err(e) => {
                    self.sig_hint(tree, &format!("Cannot perform refactoring.\n{e}"));
                    return;
                }
            }
        };
        let mut asks = Vec::new();
        if a.search_references {
            for &item in &a.items {
                if let Some(n) = (mover.name_at)(&text, item)
                    && let Some((s, id)) =
                        self.sig_ask(tree, &source, n, "textDocument/references", Some(false))
                {
                    asks.push((n, s, id));
                }
            }
        }
        self.move_flow = Some(MoveFlow::Finding(MoveFind {
            source,
            items: a.items,
            target,
            created,
            asks,
            refs: Vec::new(),
            preview,
        }));
    }

    /// The language's plan, with the references found; its problems shown
    /// first, if any.
    fn move_plan(&mut self, tree: &mut WidgetTree, f: MoveFind) {
        let Some(mover) = language::move_for(&self.moves, &f.source) else {
            return;
        };
        let open = self.open_texts(tree);
        let created = f.created.clone();
        let read = |p: &Path| {
            created
                .iter()
                .find(|(q, _)| q == p)
                .map(|(_, t)| t.clone())
                .or_else(|| open.get(p).cloned())
                .or_else(|| oxide_text::read_text(p).ok().map(|(t, _)| t))
        };
        let found = f.refs.clone();
        let source = f.source.clone();
        let refs = |file: &Path, at: usize| -> Vec<(PathBuf, std::ops::Range<usize>)> {
            found
                .iter()
                .filter(|(n, _, _)| file == source && *n == at)
                .map(|(_, p, r)| (p.clone(), r.clone()))
                .collect()
        };
        let request = language::MoveRequest {
            source: f.source.clone(),
            items: f.items.clone(),
            target: f.target.clone(),
            read: &read,
            refs: &refs,
        };
        match (mover.plan)(&request) {
            Err(e) => self.sig_hint(tree, &format!("Cannot perform refactoring.\n{e}")),
            Ok(mut outcome) => {
                // The new file and its declaration, where the move itself
                // didn't change them further.
                for (p, t) in &f.created {
                    if !outcome.files.iter().any(|(q, _)| q == p) {
                        outcome.files.push((p.clone(), t.clone()));
                    }
                }
                if outcome.conflicts.is_empty() {
                    self.move_go(tree, f, outcome);
                    return;
                }
                let lines: Vec<&str> = outcome.conflicts.iter().map(String::as_str).collect();
                let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                    tree,
                    "Problems Detected",
                    &lines,
                    &["Continue", "Cancel"],
                    0,
                    1,
                );
                self.move_flow = Some(MoveFlow::Conflicts {
                    overlay,
                    choice,
                    find: f,
                    outcome,
                });
            }
        }
    }

    /// The change, or its preview: the items and their references in the
    /// Find window, Do Refactor there.
    fn move_go(&mut self, tree: &mut WidgetTree, f: MoveFind, outcome: language::MoveOutcome) {
        if !f.preview {
            self.apply_move(tree, &f, outcome);
            return;
        }
        let Some(mover) = language::move_for(&self.moves, &f.source) else {
            return;
        };
        let Some(text) = self.text_now(tree, &f.source) else {
            return;
        };
        let place = |p: &Path, t: &str, r: std::ops::Range<usize>| {
            let a = lsp_position(t, r.start);
            let b = lsp_position(t, r.end);
            usages::Usage {
                path: p.to_path_buf(),
                line: a.line,
                start: a.character,
                end: if b.line == a.line {
                    b.character
                } else {
                    a.character
                },
            }
        };
        let mut names = Vec::new();
        let mut list = Vec::new();
        for &item in &f.items {
            if let Some(n) = (mover.name_at)(&text, item) {
                let end = n + text[n..]
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(0);
                names.push(text[n..end].to_string());
                list.push(place(&f.source, &text, n..end));
            }
        }
        let mut texts: Vec<(PathBuf, String)> = vec![(f.source.clone(), text.clone())];
        for (_, p, r) in &f.refs {
            let Some(t) = self.text_now(tree, p) else {
                continue;
            };
            let u = place(p, &t, r.clone());
            if !list.contains(&u) {
                list.push(u);
            }
            if !texts.iter().any(|(q, _)| q == p) {
                texts.push((p.clone(), t));
            }
        }
        let tag = self.next_refactor_tag;
        self.next_refactor_tag += 1;
        let root = self.root_dir.clone();
        let text_of = |p: &Path| texts.iter().find(|(q, _)| q == p).map(|(_, t)| t.clone());
        let title = if names.is_empty() {
            "Move".to_string()
        } else {
            names.join(", ")
        };
        self.usages
            .show_refactoring(tree, &title, list, &root, &text_of, tag);
        let action = usages::Usages::action();
        self.sync_available(tree, &action);
        self.show_tool_window(tree, &action, false);
        self.move_flow = Some(MoveFlow::Previewing {
            find: f,
            outcome,
            tag,
        });
    }

    /// Make the change: each file's new text as its least edit, a new
    /// file made with its text.
    fn apply_move(&mut self, tree: &mut WidgetTree, f: &MoveFind, outcome: language::MoveOutcome) {
        let mut edit = oxide_lsp::WorkspaceEdit::default();
        for (path, new) in outcome.files {
            let uri = oxide_lsp::path_to_uri(&path);
            match self.text_now(tree, &path) {
                Some(old) => {
                    let (r, t) = change_signature::minimal_edit(&old, &new);
                    edit.changes.push(oxide_lsp::FileChange::Edit {
                        uri,
                        version: None,
                        edits: vec![(
                            oxide_lsp::Range {
                                start: lsp_position(&old, r.start),
                                end: lsp_position(&old, r.end),
                            },
                            t,
                        )],
                    });
                }
                None => {
                    edit.changes.push(oxide_lsp::FileChange::Create {
                        uri: uri.clone(),
                        overwrite: false,
                        ignore_if_exists: true,
                    });
                    let zero = oxide_lsp::Position {
                        line: 0,
                        character: 0,
                    };
                    edit.changes.push(oxide_lsp::FileChange::Edit {
                        uri,
                        version: None,
                        edits: vec![(
                            oxide_lsp::Range {
                                start: zero,
                                end: zero,
                            },
                            new,
                        )],
                    });
                }
            }
        }
        if !edit.changes.is_empty() {
            self.apply_edit(tree, &edit);
        }
        let file = f
            .target
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let n = f.items.len();
        self.notice = Some(format!(
            "Moved {n} item{} to {file}",
            if n == 1 { "" } else { "s" }
        ));
    }

    /// Change Signature (D-610), RustRover's flow: the function found
    /// (a call's resolved), refused where RustRover refuses, a trait's
    /// method offered for an implementation's; its usages (and a trait
    /// method's implementations and theirs) found; the dialog; conflicts to
    /// confirm; the usages previewed or the change made.
    fn run_change_signature(&mut self, tree: &mut WidgetTree) {
        let Some(flow) = self.sig_flow.take() else {
            return;
        };
        let answer = |wb: &mut Self, server: usize, id: oxide_lsp::RequestId| {
            let i = wb
                .analysis
                .answers
                .iter()
                .position(|(s, a, _)| (*s, *a) == (server, id))?;
            Some(wb.analysis.answers.remove(i).2)
        };
        match flow {
            SigFlow::Locating { server, id } => match answer(self, server, id) {
                None => self.sig_flow = Some(SigFlow::Locating { server, id }),
                Some(v) => match v.as_ref().and_then(first_location) {
                    Some((path, start)) => self.start_signature(tree, path, start, true),
                    None => self.sig_hint(tree, SIG_CARET),
                },
            },
            SigFlow::Base {
                server,
                id,
                path,
                at,
            } => match answer(self, server, id) {
                None => {
                    self.sig_flow = Some(SigFlow::Base {
                        server,
                        id,
                        path,
                        at,
                    })
                }
                Some(v) => match v.as_ref().and_then(first_location) {
                    Some((p, start)) => self.start_signature(tree, p, start, false),
                    // No base found: the implementation itself.
                    None => self.start_signature(tree, path, at, false),
                },
            },
            SigFlow::Prompt {
                overlay,
                choice,
                path,
                at,
                info,
            } => match choice.take() {
                None => {
                    self.sig_flow = Some(SigFlow::Prompt {
                        overlay,
                        choice,
                        path,
                        at,
                        info,
                    })
                }
                Some(c) => {
                    tree.close_overlay(overlay);
                    if c == 0 {
                        // Yes: the trait's method (the server's declaration).
                        match self.sig_ask(tree, &path, at, "textDocument/declaration", None) {
                            Some((server, id)) => {
                                self.sig_flow = Some(SigFlow::Base {
                                    server,
                                    id,
                                    path,
                                    at,
                                })
                            }
                            None => self.find_signature_usages(tree, path, at, info),
                        }
                    } else {
                        // No, and Cancel too (RustRover's): the implementation.
                        self.find_signature_usages(tree, path, at, info);
                    }
                }
            },
            SigFlow::Finding(mut f) => {
                let mine: Vec<(usize, oxide_lsp::RequestId, Option<serde_json::Value>)> = self
                    .analysis
                    .answers
                    .extract_if(.., |(s, id, _)| {
                        f.asks.iter().any(|a| (a.0, a.1) == (*s, *id))
                    })
                    .collect();
                for (s, id, v) in mine {
                    let Some(i) = f.asks.iter().position(|a| (a.0, a.1) == (s, id)) else {
                        continue;
                    };
                    let (_, _, implementations) = f.asks.remove(i);
                    for (p, start, end) in locations(v.as_ref()) {
                        let Some(text) = self.text_now(tree, &p) else {
                            continue;
                        };
                        if implementations {
                            let at = byte_at(&text, start);
                            if f.impls.iter().any(|(q, a)| *q == p && *a == at) {
                                continue;
                            }
                            f.impls.push((p.clone(), at));
                            // Each implementation's usages too.
                            if let Some(ask) =
                                self.sig_ask(tree, &p, at, "textDocument/references", Some(true))
                            {
                                f.asks.push((ask.0, ask.1, false));
                            }
                        } else {
                            let r = byte_at(&text, start)..byte_at(&text, end);
                            if !f.usages.iter().any(|(q, x)| *q == p && *x == r) {
                                f.usages.push((p, r));
                            }
                        }
                    }
                }
                if !f.asks.is_empty() {
                    self.sig_flow = Some(SigFlow::Finding(f));
                    return;
                }
                let Some(sig) = language::signature_for(&self.signatures, &f.path) else {
                    return;
                };
                // The type fields complete from the language's types,
                // as seen from the function (D-648).
                let types: Option<change_signature::TypeList> = sig.types.map(|t| {
                    let (path, at) = (f.path.clone(), f.at);
                    let text = self.text_now(tree, &f.path).unwrap_or_default();
                    Rc::new(move |word: &str| t(&path, &text, at, word))
                        as change_signature::TypeList
                });
                let dialog = change_signature::ChangeSignatureDialog::show(
                    tree,
                    f.info.clone(),
                    sig.validate,
                    sig.signature,
                    types,
                );
                self.sig_flow = Some(SigFlow::Open { dialog, found: f });
            }
            SigFlow::Open { mut dialog, found } => match dialog.sync(tree) {
                None => self.sig_flow = Some(SigFlow::Open { dialog, found }),
                Some(change_signature::Choice::Cancel) => {}
                Some(change_signature::Choice::Refactor(after)) => {
                    let ch = self.signature_change(tree, &found, after);
                    self.confirm_signature(tree, ch, false);
                }
                Some(change_signature::Choice::Preview(after)) => {
                    let ch = self.signature_change(tree, &found, after);
                    self.confirm_signature(tree, ch, true);
                }
            },
            SigFlow::Conflicts {
                overlay,
                choice,
                change,
                preview,
            } => match choice.take() {
                None => {
                    self.sig_flow = Some(SigFlow::Conflicts {
                        overlay,
                        choice,
                        change,
                        preview,
                    })
                }
                Some(c) => {
                    tree.close_overlay(overlay);
                    if c == 0 {
                        self.signature_go(tree, change, preview);
                    }
                }
            },
            SigFlow::Previewing { change, tag } => match self.usages.take_refactor(tree) {
                Some((t, go)) if t == tag => {
                    if go {
                        self.apply_signature(tree, change);
                    }
                }
                Some(_) | None => self.sig_flow = Some(SigFlow::Previewing { change, tag }),
            },
        }
    }

    /// Ask `method` at byte `at` of `path` (with `include_declaration` for
    /// references) of the server for files like it.
    fn sig_ask(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        at: usize,
        method: &str,
        include_declaration: Option<bool>,
    ) -> Option<(usize, oxide_lsp::RequestId)> {
        let ext = language::file_ext(path);
        let server = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| language::file_ext(p) == ext)
            .and_then(|(e, _)| self.analysis.server_of(e))
            .or_else(|| self.analysis.running_for(path))?;
        let text = self.text_now(tree, path)?;
        let pos = lsp_position(&text, at);
        let mut params = serde_json::json!({
            "textDocument": { "uri": oxide_lsp::path_to_uri(path) },
            "position": { "line": pos.line, "character": pos.character },
        });
        if let Some(d) = include_declaration {
            params["context"] = serde_json::json!({ "includeDeclaration": d });
        }
        let id = self.analysis.ask(server, method, params)?;
        Some((server, id))
    }

    /// RustRover's error hint at the caret ("Cannot perform refactoring."
    /// and why, or the caret message alone).
    fn sig_hint(&mut self, tree: &mut WidgetTree, msg: &str) {
        let Some(editor) = self.editors.active().map(|d| d.editor) else {
            self.notice = Some(msg.replace('\n', " "));
            return;
        };
        let md = msg.replace('\n', "  \n");
        self.caret_popup(tree, editor, &md);
    }

    /// The function whose name is at `at` of `path`: refused, offered as
    /// its trait's (if `ask_base`), or its usages found.
    fn start_signature(&mut self, tree: &mut WidgetTree, path: PathBuf, at: usize, ask_base: bool) {
        let Some(sig) = language::signature_for(&self.signatures, &path) else {
            self.sig_hint(tree, SIG_CARET);
            return;
        };
        let Some(text) = self.text_now(tree, &path) else {
            return;
        };
        let Some(info) = (sig.read)(&text, at) else {
            self.sig_hint(tree, SIG_CARET);
            return;
        };
        if !path.starts_with(&self.root_dir) {
            self.sig_hint(
                tree,
                "Cannot perform refactoring.\nCannot change signature of function in a foreign crate",
            );
            return;
        }
        let inactive = self.inactive_ranges(tree, &path);
        if info.cfg_params.iter().any(|a| {
            inactive
                .iter()
                .any(|r| r.start < a.end.max(a.start + 1) && a.start < r.end)
        }) {
            self.sig_hint(
                tree,
                "Cannot perform refactoring.\nCannot change signature of function with cfg-disabled parameters",
            );
            return;
        }
        if ask_base && let Some(t) = &info.implements {
            let message = format!(
                "Method {} implements base method of trait {t}.\nDo you want to refactor the base method?",
                info.config.name
            );
            let lines: Vec<&str> = message.lines().collect();
            let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                tree,
                "Change Signature",
                &lines,
                &["Yes", "No", "Cancel"],
                0,
                2,
            );
            self.sig_flow = Some(SigFlow::Prompt {
                overlay,
                choice,
                path,
                at,
                info,
            });
            return;
        }
        self.find_signature_usages(tree, path, at, info);
    }

    /// Ask for the function's usages, and a trait method's
    /// implementations.
    fn find_signature_usages(
        &mut self,
        tree: &mut WidgetTree,
        path: PathBuf,
        at: usize,
        info: language::SignatureInfo,
    ) {
        let mut asks = Vec::new();
        if let Some(a) = self.sig_ask(tree, &path, at, "textDocument/references", Some(true)) {
            asks.push((a.0, a.1, false));
        }
        if info.in_trait
            && let Some(a) = self.sig_ask(tree, &path, at, "textDocument/implementation", None)
        {
            asks.push((a.0, a.1, true));
        }
        if asks.is_empty() {
            self.sig_hint(tree, "No language server for this file");
            return;
        }
        self.sig_flow = Some(SigFlow::Finding(SigFound {
            path,
            at,
            info,
            asks,
            usages: Vec::new(),
            impls: Vec::new(),
        }));
    }

    /// The change to make, with the files as they are now.
    fn signature_change(
        &mut self,
        tree: &mut WidgetTree,
        f: &SigFound,
        after: language::SignatureConfig,
    ) -> language::SignatureChange {
        let function = (
            f.path.clone(),
            self.text_now(tree, &f.path).unwrap_or_default(),
            f.at,
        );
        let impls = f
            .impls
            .iter()
            .map(|(p, a)| (p.clone(), self.text_now(tree, p).unwrap_or_default(), *a))
            .collect();
        let usages = f
            .usages
            .iter()
            .map(|(p, r)| {
                (
                    p.clone(),
                    self.text_now(tree, p).unwrap_or_default(),
                    r.clone(),
                )
            })
            .collect();
        let mut files: Vec<PathBuf> = vec![f.path.clone()];
        for (p, _) in &f.usages {
            if !files.contains(p) {
                files.push(p.clone());
            }
        }
        let mut inactive = Vec::new();
        for p in files {
            for r in self.inactive_ranges(tree, &p) {
                inactive.push((p.clone(), r));
            }
        }
        language::SignatureChange {
            function,
            impls,
            usages,
            before: f.info.config.clone(),
            after,
            inactive,
        }
    }

    /// Conflicts first (Continue or Cancel), then the preview or the
    /// change.
    fn confirm_signature(
        &mut self,
        tree: &mut WidgetTree,
        change: language::SignatureChange,
        preview: bool,
    ) {
        let Some(sig) = language::signature_for(&self.signatures, &change.function.0) else {
            return;
        };
        let problems = (sig.conflicts)(&change);
        if problems.is_empty() {
            self.signature_go(tree, change, preview);
            return;
        }
        let lines: Vec<&str> = problems.iter().map(String::as_str).collect();
        let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
            tree,
            "Problems Detected",
            &lines,
            &["Continue", "Cancel"],
            0,
            1,
        );
        self.sig_flow = Some(SigFlow::Conflicts {
            overlay,
            choice,
            change,
            preview,
        });
    }

    /// The preview (the usages in the Find window, Do Refactor there), or
    /// the change.
    fn signature_go(
        &mut self,
        tree: &mut WidgetTree,
        change: language::SignatureChange,
        preview: bool,
    ) {
        if !preview {
            self.apply_signature(tree, change);
            return;
        }
        let place = |p: &Path, t: &str, r: std::ops::Range<usize>| {
            let a = lsp_position(t, r.start);
            let b = lsp_position(t, r.end);
            usages::Usage {
                path: p.to_path_buf(),
                line: a.line,
                start: a.character,
                end: if b.line == a.line {
                    b.character
                } else {
                    a.character
                },
            }
        };
        let len = change.before.name.len();
        let (fp, ft, fa) = &change.function;
        let mut list = vec![place(fp, ft, *fa..fa + len)];
        for (p, t, a) in &change.impls {
            list.push(place(p, t, *a..a + len));
        }
        for (p, t, r) in &change.usages {
            let u = place(p, t, r.clone());
            if !list.contains(&u) {
                list.push(u);
            }
        }
        let tag = self.next_refactor_tag;
        self.next_refactor_tag += 1;
        let root = self.root_dir.clone();
        let mut texts: Vec<(PathBuf, String)> = vec![(fp.clone(), ft.clone())];
        texts.extend(change.impls.iter().map(|(p, t, _)| (p.clone(), t.clone())));
        texts.extend(change.usages.iter().map(|(p, t, _)| (p.clone(), t.clone())));
        let text_of = |p: &Path| texts.iter().find(|(q, _)| q == p).map(|(_, t)| t.clone());
        self.usages
            .show_refactoring(tree, &change.before.name, list, &root, &text_of, tag);
        let action = usages::Usages::action();
        self.sync_available(tree, &action);
        self.show_tool_window(tree, &action, false);
        self.sig_flow = Some(SigFlow::Previewing { change, tag });
    }

    /// Make the change: each file's new text, as the least edit.
    fn apply_signature(&mut self, tree: &mut WidgetTree, change: language::SignatureChange) {
        let Some(sig) = language::signature_for(&self.signatures, &change.function.0) else {
            return;
        };
        let mut edit = oxide_lsp::WorkspaceEdit::default();
        for (path, new) in (sig.change)(&change) {
            let Some(old) = self.text_now(tree, &path) else {
                continue;
            };
            let (r, t) = change_signature::minimal_edit(&old, &new);
            edit.changes.push(oxide_lsp::FileChange::Edit {
                uri: oxide_lsp::path_to_uri(&path),
                version: None,
                edits: vec![(
                    oxide_lsp::Range {
                        start: lsp_position(&old, r.start),
                        end: lsp_position(&old, r.end),
                    },
                    t,
                )],
            });
        }
        if !edit.changes.is_empty() {
            self.apply_edit(tree, &edit);
        }
    }

    /// Code switched off in `path` (the server's unnecessary marks), in
    /// bytes; none for a file that isn't open.
    fn inactive_ranges(&self, tree: &mut WidgetTree, path: &Path) -> Vec<std::ops::Range<usize>> {
        let Some(editor) = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| p == path)
            .map(|(e, _)| e)
        else {
            return Vec::new();
        };
        let Some(text) = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| e.buffer.text())
        else {
            return Vec::new();
        };
        self.analysis
            .diagnostics_of(editor)
            .iter()
            .filter(|d| d.unnecessary)
            .map(|d| byte_at(&text, d.range.start)..byte_at(&text, d.range.end))
            .collect()
    }

    /// Languages' requests of their servers' own (D-595), as actions with
    /// their titles and keys.
    pub fn set_server_requests(&mut self, requests: Vec<language::ServerRequest>) {
        self.server_requests = requests;
    }

    /// The contributed request for `action` in `path`'s language, by index.
    fn server_request_for(&self, action: &Action, path: &Path) -> Option<usize> {
        let ext = language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        self.server_requests
            .iter()
            .position(|r| r.action == *action && r.extensions.contains(&ext))
    }

    /// Languages' ways of optimizing imports (D-593).
    pub fn set_imports(&mut self, imports: Vec<language::ImportsContribution>) {
        self.imports = imports;
    }

    /// Languages' code for the colour scheme preview (D-592).
    pub fn set_scheme_demos(&mut self, demos: Vec<language::SchemeDemo>) {
        self.scheme_demos = demos;
    }

    /// Languages' statement styles (D-587), for files opened from now.
    pub fn set_statements(&mut self, statements: Vec<language::StatementsContribution>) {
        self.statements = statements;
    }

    /// What types in pairs in `path`'s editor, from its language and the
    /// Smart Keys settings (D-583).
    fn pairs_for(&self, path: &Path) -> oxide_text::Pairs {
        language::pairs_for(
            &self.pairs,
            path,
            self.syntax.has_grammar(path),
            &self.settings,
        )
    }

    /// Languages' previews (D-316), for files opened from now.
    /// Table languages (CSV, TSV; D-387), for files opened from now. All
    /// groups' tables queue their right-clicks in one place.
    pub fn set_tables(&mut self, tables: Vec<language::TableContribution>) {
        let tables = Rc::new(tables);
        self.editors.tables = tables.clone();
        for g in &mut self.other_groups {
            g.tables = tables.clone();
            g.table_menus = self.editors.table_menus.clone();
        }
    }

    pub fn set_previews(&mut self, previews: Vec<language::PreviewContribution>) {
        let previews = Rc::new(previews);
        self.editors.previews = previews.clone();
        for g in &mut self.other_groups {
            g.previews = previews.clone();
        }
    }

    /// Languages' shader previews (D-555), for files opened from now.
    pub fn set_shader_previews(&mut self, shaders: Vec<language::ShaderPreviewContribution>) {
        let shaders = Rc::new(shaders);
        self.editors.shaders = shaders.clone();
        for g in &mut self.other_groups {
            g.shaders = shaders.clone();
        }
    }

    /// Profiles' live previews (D-333), for files opened from now; their
    /// markers in the gutter.
    pub fn set_live_previews(&mut self, live: Vec<live_preview::LivePreviewContribution>) {
        let live = Rc::new(live);
        self.editors.live = live.clone();
        for g in &mut self.other_groups {
            g.live = live.clone();
        }
    }

    pub fn set_file_icons(&mut self, icons: Vec<language::FileIcon>) {
        let icons = Rc::new(icons);
        *self.file_icons.borrow_mut() = icons.clone();
        self.editors.icons = icons.clone();
        for g in &mut self.other_groups {
            g.icons = icons.clone();
        }
    }

    /// Folder names left out of search (and, in the app, the project
    /// view): generic ones plus profiles' (D-081).
    /// Languages' symbol icons (D-145).
    pub fn set_symbol_icons(&mut self, icons: Vec<language::SymbolIcons>) {
        self.symbol_icons = icons;
    }

    /// Folder names to exclude (the platform's and the profiles'; D-382):
    /// with the user's marks, what the Project view, search, the index and
    /// the watcher leave out.
    pub fn set_excluded(&mut self, dirs: Vec<String>) {
        self.folders.names = dirs;
        self.apply_folders();
    }

    /// Profiles' folder kinds (sources, tests…; D-382).
    pub fn set_folder_kinds(&mut self, kinds: Vec<oxide_ui::tree::KindOf>) {
        self.folders.kinds = kinds;
    }

    /// The folder rules changed: search and the index follow.
    fn apply_folders(&mut self) {
        self.excluded = self.folders.excluded();
        self.search.set_excluded(self.excluded.clone());
        // The index leaves them out too: build it again without them.
        if self.index.is_some() {
            self.start_index();
        }
    }

    /// What the folder `dir` is now: marked, else what the profiles say
    /// (D-382).
    fn folder_kind(&self, dir: &Path) -> Option<oxide_ui::tree::FolderKind> {
        let rel = dir
            .strip_prefix(&self.root_dir)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(m) = self.folders.marks.get(&rel) {
            return *m;
        }
        let siblings: Vec<String> = dir
            .parent()
            .and_then(|p| std::fs::read_dir(p).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let siblings: Vec<&str> = siblings.iter().map(String::as_str).collect();
        self.folders.profile_kind(&rel, &siblings)
    }

    /// Mark Directory as ▸ (D-382): `dir` becomes `kind` (`None`:
    /// unmarked), kept with the project; everything reads the folders again.
    fn mark_folder(
        &mut self,
        tree: &mut WidgetTree,
        dir: &Path,
        kind: Option<oxide_ui::tree::FolderKind>,
    ) {
        let Ok(rel) = dir.strip_prefix(&self.root_dir) else {
            return;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if rel.is_empty() {
            return;
        }
        let siblings: Vec<String> = dir
            .parent()
            .and_then(|p| std::fs::read_dir(p).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let siblings: Vec<&str> = siblings.iter().map(String::as_str).collect();
        let profile = self.folders.profile_kind(&rel, &siblings);
        self.folders.mark(&rel, kind, profile);
        self.apply_folders();
        self.rescan_project(tree);
        self.save_state(tree);
    }

    /// Start (or restart) the trigram index for Find in Files (ADR 0012),
    /// kept in the project's state folder when state is kept at all.
    fn start_index(&mut self) {
        let Some(w) = self.waker.clone() else {
            return;
        };
        // The old one saves and stops first.
        self.index = None;
        let store = self
            .persist
            .then(|| state::project_dir(&self.root_dir))
            .flatten()
            .map(|d| oxide_index::service::store_in(&d));
        self.index = Some(oxide_index::IndexService::start(
            self.root_dir.clone(),
            self.excluded.clone(),
            store,
            std::sync::Arc::new(move || w.wake()),
        ));
    }

    /// Answer Search Everywhere and act on a choice.
    fn run_search(&mut self, tree: &mut WidgetTree) {
        match self.search.poll(tree, &mut self.analysis) {
            Some(search::Chosen::File(path)) => {
                self.jump(tree, &path, None);
            }
            Some(search::Chosen::Position(path, line, col)) => {
                self.jump(tree, &path, Some((line, col)));
            }
            None => {}
        }
    }

    /// Where the caret is now (for Back).
    fn here(&self, tree: &mut WidgetTree) -> Option<navigation::Place> {
        let d = self.editors.active()?;
        navigation::Place::of(tree, d.editor, &d.path)
    }

    /// Where you edit, for Last Edit Location (D-585): the active editor's
    /// caret whenever its text's version moved on since the last frame.
    /// (A version compare a frame; nothing while you don't type.)
    fn track_edits(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.editors.active() else {
            self.edit_seen = None;
            return;
        };
        let editor = d.editor;
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let version = e.buffer.version();
        let seen = self.edit_seen.replace((editor, version));
        if seen.is_some_and(|(id, v)| id == editor && v != version)
            && let Some(p) = self.here(tree)
        {
            self.nav.edited(p);
        }
    }

    /// Navigate: remember where we were, then open `path` at `at`.
    fn jump(&mut self, tree: &mut WidgetTree, path: &Path, at: Option<(u32, u32)>) {
        let here = self.here(tree);
        self.nav.leaving(here);
        self.open_and_focus(tree, path, at);
    }

    /// Requests at the caret answered (D-595): Type Info, Quick
    /// Definition and languages' own, shown in a popup under the caret,
    /// opened in the browser or said in the status bar. The popup goes
    /// when the caret or text moves on.
    fn run_requests(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, editor, version, caret)) = self.request_popup {
            let stale = tree
                .get_mut_quiet::<EditorView>(editor)
                .is_none_or(|e| e.buffer.version() != version || e.buffer.caret() != caret);
            if stale || !tree.is_overlay(popup) {
                tree.close_overlay(popup);
                self.request_popup = None;
            }
        }
        let Some((editor, asked, result)) = self.analysis.request_result.take() else {
            return;
        };
        let answer = match (asked, result) {
            // Call Hierarchy (D-596): the first function at the caret.
            (analysis::Asked::CallHierarchy, result) => {
                let item = result
                    .as_ref()
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .cloned();
                let server = self.analysis.server_of(editor);
                match (item, server) {
                    (Some(item), Some(server)) => {
                        self.call_hierarchy.show(&mut self.analysis, server, item);
                        let action = call_hierarchy::CallHierarchy::action();
                        self.sync_available(tree, &action);
                        self.show_tool_window(tree, &action, false);
                        self.call_hierarchy.sync(tree, &mut self.analysis);
                    }
                    _ => self.notice = Some("No function at the caret".into()),
                }
                return;
            }
            (_, None) => {
                language::ServerAnswer::Nothing("The language server couldn't answer".into())
            }
            (analysis::Asked::Contributed(i), Some(v)) => match self.server_requests.get(i) {
                Some(r) => (r.answer)(&v),
                None => return,
            },
            (analysis::Asked::TypeInfo, Some(v)) => type_info(&v),
            (analysis::Asked::QuickDefinition, Some(v)) => {
                let open: Vec<(PathBuf, oxide_syntax::Rope)> = self
                    .all_docs()
                    .into_iter()
                    .filter_map(|(e, p)| {
                        Some((
                            p,
                            tree.get_mut_quiet::<EditorView>(e)?.buffer.rope().clone(),
                        ))
                    })
                    .collect();
                let read = |p: &Path| -> Option<String> {
                    open.iter()
                        .find(|(q, _)| q == p)
                        .map(|(_, r)| r.to_string())
                        .or_else(|| oxide_text::read_text(p).ok().map(|(t, _)| t))
                };
                quick_definition(&v, &read, &self.root_dir)
            }
        };
        match answer {
            language::ServerAnswer::Nothing(msg) => self.notice = Some(msg),
            language::ServerAnswer::Open(url) => {
                if !oxide_ui::open_url(&url) {
                    self.notice = Some(format!("Can't open {url}"));
                }
            }
            language::ServerAnswer::Markdown(md) => self.caret_popup(tree, editor, &md),
        }
    }

    /// `md` in a popup under `editor`'s caret, until the caret or text
    /// moves on (`run_requests`).
    fn caret_popup(&mut self, tree: &mut WidgetTree, editor: WidgetId, md: &str) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let (version, caret) = (e.buffer.version(), e.buffer.caret());
        let anchor = e.char_rect(caret);
        if let Some((old, ..)) = self.request_popup.take() {
            tree.close_overlay(old);
        }
        let doc =
            oxide_ui::kit::widgets::doc_popup::DocPopup::new(md, Some(&self.syntax.code_styler()));
        let popup = oxide_ui::kit::widgets::doc_popup::show_with(
            tree,
            doc,
            None,
            anchor,
            oxide_ui::kit::Placement::Below,
        );
        self.request_popup = Some((popup, editor, version, caret));
    }

    /// Error Description (⌘F1, D-598): the problem at the caret in full,
    /// with a link to the page that explains it if its server gave one.
    fn show_error_description(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let at = e.buffer.utf16_position(e.buffer.caret());
        match error_description(self.analysis.diagnostics_of(editor), at) {
            Some(md) => self.caret_popup(tree, editor, &md),
            None => self.notice = Some("No problem at the caret".into()),
        }
    }

    /// Highlight the uses of the symbol at the caret (D-586), IntelliJ's
    /// "Highlight usages of element at caret". When the active editor's
    /// caret or text changes: highlights go when the text changed or the
    /// caret left them (staying while it moves within one), and the server
    /// is asked again (only once this frame's edits have reached it:
    /// `synced`). Answers apply only to the caret and text they're for.
    fn run_usage_highlights(
        &mut self,
        tree: &mut WidgetTree,
        active: Option<WidgetId>,
        synced: bool,
    ) {
        if let Some((editor, version, caret, uses)) = self.analysis.highlight_result.take()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && e.buffer.version() == version
            && e.buffer.caret() == caret
        {
            for r in e.set_usages(uses) {
                tree.invalidate(r);
            }
            self.usages_shown = Some((editor, version));
        }
        let on = self.settings.bool("editor.highlight_usages");
        // Another editor's, or stale: cleared.
        if let Some((shown, version)) = self.usages_shown {
            let stale = tree
                .get_mut_quiet::<EditorView>(shown)
                .is_none_or(|e| e.buffer.version() != version);
            if !on || active != Some(shown) || stale {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(shown) {
                    for r in e.set_usages(Vec::new()) {
                        tree.invalidate(r);
                    }
                }
                self.usages_shown = None;
            }
        }
        let Some(editor) = active.filter(|_| on && synced) else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let caret = e.buffer.caret();
        let key = (editor, e.buffer.version(), caret);
        if self.usages_seen == Some(key) {
            return;
        }
        self.usages_seen = Some(key);
        // Within one of the uses shown: the same symbol, nothing to ask.
        if e.usages()
            .iter()
            .any(|(r, _)| r.start <= caret && caret <= r.end)
        {
            return;
        }
        let cleared = if e.usages().is_empty() {
            Vec::new()
        } else {
            self.usages_shown = None;
            e.set_usages(Vec::new())
        };
        // Only on (or just after) a word, with one caret and no selection.
        let on_word = {
            let rope = e.buffer.rope();
            let word = |c: char| c.is_alphanumeric() || c == '_';
            (caret < rope.len_chars() && word(rope.char(caret)))
                || (caret > 0 && word(rope.char(caret - 1)))
        };
        let ask = on_word && e.buffer.sel.is_empty() && !e.buffer.has_extra_carets();
        for r in cleared {
            tree.invalidate(r);
        }
        if ask {
            self.analysis.document_highlight(tree, editor);
        }
    }

    /// Hover docs and Quick Documentation, and Parameter Info. `synced`:
    /// this frame's edits have just been sent to the servers.
    fn run_hover(&mut self, tree: &mut WidgetTree, synced: bool) {
        self.run_requests(tree);
        self.call_hierarchy.sync(tree, &mut self.analysis);
        let active = self.editors.active().map(|d| d.editor);
        self.run_usage_highlights(tree, active, synced);
        // While stopped, resting on an expression shows its value instead
        // of documentation (D-179).
        if self.debug.stopped()
            && let Some(editor) = active
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && let Some(at) = e.hover_request(std::time::Instant::now())
        {
            let text = e.buffer.rope().to_string();
            let ci = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
            if let Some(r) = expression_at(&text, ci) {
                let expr = text[r.clone()].to_string();
                let chars = |b: usize| text[..b].chars().count();
                let (start, end) = (chars(r.start), chars(r.end));
                let anchor = e.char_rect(start);
                if let Some(word) = e.hovered_word() {
                    self.debug_hover = Some((editor, word, anchor));
                    let _ = end;
                    self.debug.hover(&expr);
                }
            }
        }
        self.poll_space_expansion(tree);
        self.run_live_templates(tree);
        let active = self.editors.active().map(|d| d.editor);
        self.live_templates.run_choices(tree, active);
        // Reformatting templates (D-645): by range only, quietly.
        for (editor, range) in self.live_templates.take_reformats(tree) {
            self.analysis.format_template(tree, editor, range);
        }
        if let Some((editor, edits)) = self.analysis.template_format_result.take()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && !edits.is_empty()
        {
            let edits = workspace_edit::char_edits(&e.buffer, &edits);
            for r in e.apply_template_format(edits) {
                tree.invalidate(r);
            }
        }
        let styler = self.syntax.code_styler();
        self.analysis.completion.sync_docs(tree, &styler);
        if let Some(editor) = self.analysis.completion.take_accepted_call() {
            self.params.after_completion(editor);
        }
        if let Some(msg) = self
            .params
            .run(tree, &mut self.analysis, active, synced, &styler)
        {
            self.notice = Some(msg);
        }
        // A file's text: the open editor's if it's open (it may be newer
        // than the disk), else the disk's. Ropes clone in O(1).
        let open: Vec<(PathBuf, oxide_syntax::Rope)> = self
            .all_docs()
            .into_iter()
            .filter_map(|(editor, path)| {
                let e = tree.get_mut_quiet::<EditorView>(editor)?;
                Some((path, e.buffer.rope().clone()))
            })
            .collect();
        let text_of = |p: &Path| -> Option<String> {
            match open.iter().find(|(q, _)| q == p) {
                Some((_, rope)) => Some(rope.to_string()),
                None => oxide_text::read_text(p).ok().map(|(t, _)| t),
            }
        };
        // Not over ⌥Enter's list (the mouse rests where it clicked).
        if self.intentions.is_open() {
            self.hover.close(tree);
        } else if let Some(msg) =
            self.hover
                .run(tree, &mut self.analysis, &styler, active, &text_of)
        {
            self.notice = Some(msg);
        }
        if let Some((path, at)) = self.hover.navigate.take() {
            self.jump(tree, &path, at);
        }
    }

    /// Act on go-to results and the target chooser.
    fn run_navigation(&mut self, tree: &mut WidgetTree) {
        if let Some((editor, at)) = self.analysis.probe_result.take()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && let Some(r) = e.confirm_link(at)
        {
            tree.invalidate(r);
        }
        if let Some((editor, kind, locations)) = self.analysis.goto_result.take() {
            // ⌘B on a declaration: its only definition is itself, so show
            // its usages instead (IntelliJ's "Declaration or Usages").
            if kind == oxide_lsp::Goto::Definition
                && let [l] = locations.as_slice()
                && self.is_at(tree, editor, l)
            {
                self.analysis
                    .goto(tree, oxide_lsp::Goto::References, editor);
                return;
            }
            let mut places: Vec<navigation::Place> = locations
                .iter()
                .filter_map(navigation::Place::from_location)
                .collect();
            // One per line (two derives on one line are two impls).
            let mut seen = std::collections::HashSet::new();
            places.retain(|p| seen.insert((p.path.clone(), p.line)));
            // Usages: this file's first, then by path and line (the
            // server's order varies).
            if kind == oxide_lsp::Goto::References {
                if let Some(name) = self.usages_for.take() {
                    self.show_usages_window(tree, editor, &name, &locations);
                    return;
                }
                let here = self.path_of(editor);
                places.sort_by(|a, b| {
                    (Some(&a.path) != here.as_ref(), &a.path, a.line).cmp(&(
                        Some(&b.path) != here.as_ref(),
                        &b.path,
                        b.line,
                    ))
                });
            }
            // ⌘U where nothing is implemented: the server answers with
            // the item itself.
            if kind == oxide_lsp::Goto::Declaration
                && (places.is_empty()
                    || locations.len() == 1 && self.is_at(tree, editor, &locations[0]))
            {
                self.notice = Some("No super method found".into());
                return;
            }
            match places.len() {
                0 if kind == oxide_lsp::Goto::References => {
                    self.notice = Some("No usages found".into());
                }
                0 => self.notice = Some("Cannot find declaration to go to".into()),
                1 => {
                    let p = places.remove(0);
                    self.jump(tree, &p.path, Some((p.line, p.column)));
                }
                _ => {
                    let anchor = tree
                        .get_mut_quiet::<EditorView>(editor)
                        .map(|e| e.caret_rect)
                        .unwrap_or_default();
                    let root = self.root_dir.clone();
                    self.nav.choose(tree, places, anchor, &root);
                }
            }
        }
        if let Some(p) = self.nav.chosen(tree) {
            self.jump(tree, &p.path, Some((p.line, p.column)));
        }
    }

    /// Find Usages' results in the Find tool window, this file's first.
    fn show_usages_window(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        name: &str,
        locations: &[oxide_lsp::Location],
    ) {
        let mut found: Vec<usages::Usage> = locations
            .iter()
            .filter_map(|l| {
                Some(usages::Usage {
                    path: oxide_lsp::uri_to_path(&l.uri)?,
                    line: l.range.start.line,
                    start: l.range.start.character,
                    end: if l.range.end.line == l.range.start.line {
                        l.range.end.character
                    } else {
                        u32::MAX
                    },
                })
            })
            .collect();
        if found.is_empty() {
            self.notice = Some("No usages found".into());
            return;
        }
        let here = self.path_of(editor);
        found.sort_by(|a, b| {
            (Some(&a.path) != here.as_ref(), &a.path, a.line, a.start).cmp(&(
                Some(&b.path) != here.as_ref(),
                &b.path,
                b.line,
                b.start,
            ))
        });
        found.dedup();
        // Open editors' text (it may be newer than the disk).
        let open: Vec<(PathBuf, String)> = self
            .all_docs()
            .into_iter()
            .filter_map(|(editor, path)| {
                let e = tree.get_mut_quiet::<EditorView>(editor)?;
                Some((path, e.buffer.text()))
            })
            .collect();
        let text_of = |p: &Path| match open.iter().find(|(q, _)| q == p) {
            Some((_, t)) => Some(t.clone()),
            None => oxide_text::read_text(p).ok().map(|(t, _)| t),
        };
        let root = self.root_dir.clone();
        self.set_usage_looks();
        self.usages.show(tree, name, found, &root, &text_of);
        // Rerun asks again from where it was asked (D-236).
        if let Some(path) = self.path_of(editor)
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            let (line, col) = e.buffer.utf16_position(e.buffer.caret());
            let rerun = usages::Rerun::Usages {
                name: name.to_string(),
                path,
                line,
                col,
            };
            self.usages.set_rerun(tree, rerun);
        }
        self.show_tool_window(tree, &usages::Usages::action(), true);
        if let Some(list) = self.usages.list() {
            tree.set_focus(Some(list));
        }
    }

    /// Whether `editor`'s caret is inside location `l` (in its file).
    fn is_at(&self, tree: &mut WidgetTree, editor: WidgetId, l: &oxide_lsp::Location) -> bool {
        let Some(d) = self.editors.docs.iter().find(|d| d.editor == editor) else {
            return false;
        };
        if oxide_lsp::uri_to_path(&l.uri).as_deref() != Some(d.path.as_path()) {
            return false;
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let at = e.buffer.utf16_position(e.buffer.caret());
        let (start, end) = (
            (l.range.start.line, l.range.start.character),
            (l.range.end.line, l.range.end.character),
        );
        start <= at && at <= end
    }

    /// Save every modified document, in every group.
    fn save_all(&mut self, tree: &mut WidgetTree) {
        self.editors.save_all(tree);
        for g in &mut self.other_groups {
            g.save_all(tree);
        }
    }

    /// Every open view, in every group: (editor, file).
    pub fn all_docs(&self) -> Vec<(WidgetId, PathBuf)> {
        std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .flat_map(|g| g.docs.iter().map(|d| (d.editor, d.path.clone())))
            .collect()
    }

    /// The file a view shows, in any group.
    fn path_of(&self, editor: WidgetId) -> Option<PathBuf> {
        std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .flat_map(|g| &g.docs)
            .find(|d| d.editor == editor)
            .map(|d| d.path.clone())
    }

    /// Make other group `i` the current one.
    fn switch_group(&mut self, i: usize) {
        if i < self.other_groups.len() {
            std::mem::swap(&mut self.editors, &mut self.other_groups[i]);
        }
    }

    /// Select the tab showing `widget` (a diff, a merge, a chat), in
    /// whichever group has it: that group becomes current. Whether found.
    fn select_tab(&mut self, tree: &mut WidgetTree, widget: WidgetId) -> bool {
        if let Some(g) = self.other_groups.iter().position(|g| g.contains(widget)) {
            self.switch_group(g);
        }
        match self.editors.docs.iter().position(|d| d.editor == widget) {
            Some(i) => {
                self.editors.select(tree, i);
                true
            }
            None => false,
        }
    }

    /// Close the tab showing `widget`, in whichever group has it; a group
    /// left empty goes (the current group stays current).
    fn close_tab(&mut self, tree: &mut WidgetTree, widget: WidgetId) {
        if let Some(i) = self.editors.docs.iter().position(|d| d.editor == widget) {
            self.editors.close(tree, i);
            if self.editors.docs.is_empty() {
                self.remove_current_group(tree);
            }
            return;
        }
        let Some(g) = self.other_groups.iter().position(|g| g.contains(widget)) else {
            return;
        };
        let group = &mut self.other_groups[g];
        if let Some(i) = group.docs.iter().position(|d| d.editor == widget) {
            group.close(tree, i);
        }
        if group.docs.is_empty() {
            let group = self.other_groups.remove(g);
            self.drop_group(tree, group);
        }
    }

    /// Follow the focus into another group (a click in its editor or tab
    /// bar).
    fn follow_focus(&mut self, tree: &mut WidgetTree) {
        let Some(f) = tree.focused() else { return };
        if tree.is_descendant_or_self(f, self.editors.container) {
            return;
        }
        if let Some(i) = self
            .other_groups
            .iter()
            .position(|g| tree.is_descendant_or_self(f, g.container))
        {
            self.switch_group(i);
        }
    }

    /// The view each file is registered under (kept while it's open, so
    /// servers aren't told it closed and reopened), and the other views'
    /// aliases.
    fn primaries(
        &mut self,
    ) -> (
        Vec<(WidgetId, PathBuf)>,
        std::collections::HashMap<WidgetId, WidgetId>,
    ) {
        let all = self.all_docs();
        self.primaries
            .retain(|path, e| all.iter().any(|(v, p)| v == e && p == path));
        for (v, p) in &all {
            self.primaries.entry(p.clone()).or_insert(*v);
        }
        let primaries = self
            .primaries
            .iter()
            .map(|(p, e)| (*e, p.clone()))
            .collect();
        let aliases = all
            .iter()
            .filter_map(|(v, p)| {
                let primary = self.primaries[p];
                (primary != *v).then_some((*v, primary))
            })
            .collect();
        (primaries, aliases)
    }

    /// Split (D-340): the current tab in a new group beside (`Row`) or
    /// below (`Column`) the current one, sliding in. A file shows again,
    /// as another view of the same document; a tab that can't show twice
    /// (a diff, a merge, an agent's chat) moves into it. The current
    /// group's island splits in two, so splits nest either way.
    fn split_editor(&mut self, tree: &mut WidgetTree, direction: FlexDirection) -> bool {
        let Some(i) = self
            .editors
            .selected
            .filter(|&i| i < self.editors.docs.len())
        else {
            return false;
        };
        let (path, editor) = {
            let d = &self.editors.docs[i];
            (d.path.clone(), d.editor)
        };
        let h = (self.highlighter_for)(&path);
        let view = tree.get_mut_quiet::<EditorView>(editor).map(|e| {
            let mut v = e.share(h);
            v.scroll_y = e.scroll_y;
            v
        });
        let mut group = self.new_group(tree, direction);
        match view {
            Some(view) => {
                group.add_view(tree, &path, view);
            }
            None => {
                let icon = self.editors.docs[i].icon.clone();
                if let Some(doc) = self.editors.take(tree, i) {
                    let j = group.put(tree, doc);
                    group.docs[j].icon = icon;
                    group.refresh_tabs(tree);
                }
            }
        }
        // The new group is current; the old one joins the others.
        std::mem::swap(&mut self.editors, &mut group);
        self.other_groups.push(group);
        true
    }

    /// A new, empty group sharing the current group's place: the current
    /// one's island split in two, the new one at the right (`Row`) or
    /// bottom (`Column`) with half of it, sliding in as a tool window
    /// does (D-340).
    fn new_group(&mut self, tree: &mut WidgetTree, direction: FlexDirection) -> EditorArea {
        use oxide_ui::kit::widgets::{Axis, Side, SplitOptions, set_pane_visible, split};
        self.settle_splits(tree, Some(self.editors.container));
        let mut group = EditorArea::new(tree);
        group.icons = self.editors.icons.clone();
        group.previews = self.editors.previews.clone();
        group.tables = self.editors.tables.clone();
        group.shaders = self.editors.shaders.clone();
        group.table_menus = self.editors.table_menus.clone();
        group.live = self.editors.live.clone();
        group.colors = self.editors.colors.clone();
        group.closed = self.editors.closed.clone();
        let old = self.editors.container;
        let parent = tree.parent(old).unwrap_or(self.groups_box);
        let at = tree
            .children(parent)
            .iter()
            .position(|c| *c == old)
            .unwrap_or(0);
        let frame = tree.frame(old);
        let gap = theme::metrics().island_gap;
        let (axis, len) = if direction == FlexDirection::Row {
            (Axis::Horizontal, frame.w)
        } else {
            (Axis::Vertical, frame.h)
        };
        let size = if len > 0.0 {
            ((len - gap) / 2.0).round().max(GROUP_MIN)
        } else {
            400.0
        };
        tree.detach(old);
        let s = split(
            tree,
            parent,
            old,
            group.container,
            SplitOptions {
                gap: Some(gap),
                min: GROUP_MIN,
                max_fraction: 0.9,
                ..SplitOptions::new(axis, Side::Trailing, size)
            },
        );
        // In the old group's place.
        tree.detach(s);
        tree.insert_at(parent, at, s);
        set_pane_visible(tree, s, false, false);
        set_pane_visible(tree, s, true, true);
        self.group_splits.push(s);
        tree.set_needs_layout();
        group
    }

    /// Take a group's island away (the group already out of the list):
    /// it slides out and the other side of its split takes the room
    /// (D-340); the split goes once it's done.
    fn drop_group(&mut self, tree: &mut WidgetTree, group: EditorArea) {
        use oxide_ui::kit::widgets::{in_sized_pane, set_flex_visible, set_pane_visible};
        let container = group.container;
        self.settle_splits(tree, Some(container));
        group.hide_placeholder(tree);
        let mut up = tree.parent(container);
        let split = loop {
            match up {
                Some(w) if self.group_splits.contains(&w) => break Some(w),
                Some(w) if w != self.groups_box => up = tree.parent(w),
                _ => break None,
            }
        };
        let Some(s) = split else {
            tree.remove(container);
            tree.set_needs_layout();
            return;
        };
        let Some((leading, trailing)) = oxide_ui::kit::widgets::split_contents(tree, s) else {
            tree.remove(container);
            tree.set_needs_layout();
            return;
        };
        let other = if leading == container {
            trailing
        } else {
            leading
        };
        if in_sized_pane(tree, s, container) {
            set_pane_visible(tree, s, false, true);
        } else {
            set_flex_visible(tree, s, false, true);
        }
        self.closing_splits.push((s, other));
        tree.set_needs_layout();
    }

    /// Replace each split whose closed group has slid out by its other
    /// side; and at once, done or not, those `around` is in (it's about
    /// to move or go).
    fn settle_splits(&mut self, tree: &mut WidgetTree, around: Option<WidgetId>) {
        let mut i = 0;
        while i < self.closing_splits.len() {
            let (s, other) = self.closing_splits[i];
            let now = around.is_some_and(|w| tree.is_descendant_or_self(w, s));
            if !now && oxide_ui::kit::widgets::is_sliding(tree, s) {
                i += 1;
                continue;
            }
            self.closing_splits.remove(i);
            self.group_splits.retain(|&g| g != s);
            let Some(parent) = tree.parent(s) else {
                continue;
            };
            let at = tree
                .children(parent)
                .iter()
                .position(|c| *c == s)
                .unwrap_or(0);
            tree.detach(other);
            tree.remove(s);
            tree.insert_at(parent, at, other);
            tree.set_needs_layout();
            let f = tree.frame(parent);
            tree.invalidate(f);
        }
    }

    /// The groups' islands in the tree's order (left to right, top to
    /// bottom, depth first).
    fn group_order(&self, tree: &WidgetTree) -> Vec<WidgetId> {
        let groups: Vec<WidgetId> = std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .map(|g| g.container)
            .collect();
        let mut order = Vec::new();
        let mut stack = vec![self.groups_box];
        while let Some(w) = stack.pop() {
            if groups.contains(&w) {
                order.push(w);
                continue;
            }
            stack.extend(tree.children(w).iter().rev());
        }
        order
    }

    /// Close the current group (unsplit): its views close (saving first),
    /// and the next group becomes current. A file still open elsewhere
    /// stays open there.
    fn unsplit(&mut self, tree: &mut WidgetTree) -> bool {
        if self.other_groups.is_empty() {
            return false;
        }
        while !self.editors.docs.is_empty() {
            self.editors.close(tree, self.editors.docs.len() - 1);
        }
        self.remove_current_group(tree);
        true
    }

    /// The current group is empty and others exist: remove it (sliding
    /// out). The group that was current before it is current again.
    fn remove_current_group(&mut self, tree: &mut WidgetTree) {
        let Some(next) = self.other_groups.pop() else {
            return;
        };
        let old = std::mem::replace(&mut self.editors, next);
        self.drop_group(tree, old);
        if let Some(d) = self.editors.active() {
            tree.set_focus(Some(d.editor));
        }
    }

    /// An editor tab dragged from the current group (D-344): the group
    /// under the mouse makes room for it (its tab bar where the mouse is;
    /// another group's island anywhere, at the end), and the drop moves it
    /// there. A tab dropped in another group moves into it (that group is
    /// current then); one already showing the file there just selects it.
    /// A group left empty slides out.
    fn drag_tab(&mut self, tree: &mut WidgetTree, drag: oxide_ui::kit::widgets::TabDrag) {
        use oxide_ui::kit::widgets::{TabBar, TabDrag};
        let (from, pos, dropped) = match drag {
            TabDrag::Move { from, pos } => (from, pos, false),
            TabDrag::Drop { from, pos } => (from, pos, true),
        };
        let width = tree
            .get_mut_quiet::<TabBar>(self.editors.tab_bar)
            .map_or(100.0, |b| b.dragged_width());
        let inside = |r: oxide_render::Rect| {
            pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
        };
        // (group: 0 the current one, k the other group k-1; slot)
        let mut target: Option<(usize, usize)> = None;
        let groups = 1 + self.other_groups.len();
        for g in 0..groups {
            let group = if g == 0 {
                &self.editors
            } else {
                &self.other_groups[g - 1]
            };
            let shown = !tree.is_hidden(group.tab_bar);
            let on_bar = tree
                .get_mut_quiet::<TabBar>(group.tab_bar)
                .filter(|b| shown && b.over(pos))
                .map(|b| b.slot_at(pos.0));
            if let Some(slot) = on_bar {
                target = Some((g, slot));
                break;
            }
            if g > 0 && inside(tree.frame(group.container)) {
                target = Some((g, group.docs.len()));
                break;
            }
        }
        for g in 0..groups {
            let group = if g == 0 {
                &self.editors
            } else {
                &self.other_groups[g - 1]
            };
            let slot = match target {
                Some((t, s)) if t == g && !dropped => Some((s, width)),
                _ => None,
            };
            group.set_drop_slot(tree, slot);
        }
        if !dropped {
            return;
        }
        match target {
            Some((0, to)) => self.editors.move_doc(tree, from, to),
            Some((g, to)) => {
                let Some(doc) = self.editors.take(tree, from) else {
                    return;
                };
                let there = &mut self.other_groups[g - 1];
                match there.position(&doc.path) {
                    // The file shows there already: that tab, this view
                    // gone (a file's view; another kind of tab can't be
                    // there twice).
                    Some(i) if tree.get_mut_quiet::<EditorView>(doc.editor).is_some() => {
                        tree.remove(doc.host.unwrap_or(doc.editor));
                        there.select(tree, i);
                    }
                    _ => {
                        let icon = doc.icon.clone();
                        let i = there.put_at(tree, doc, to);
                        there.docs[i].icon = icon;
                        there.refresh_tabs(tree);
                    }
                }
                // The group dropped on is current; the one dragged from
                // goes if it's empty now.
                let next = self.other_groups.remove(g - 1);
                let source = std::mem::replace(&mut self.editors, next);
                if source.docs.is_empty() {
                    self.drop_group(tree, source);
                } else {
                    self.other_groups.push(source);
                }
                if let Some(d) = self.editors.active() {
                    tree.set_focus(Some(d.editor));
                }
            }
            None => {}
        }
    }

    /// Focus the next group (⌥⇥).
    fn next_splitter(&mut self, tree: &mut WidgetTree) -> bool {
        if self.other_groups.is_empty() {
            return false;
        }
        // In the tree's order, after the current one.
        let order = self.group_order(tree);
        let here = order.iter().position(|c| *c == self.editors.container);
        let next = here.map_or(0, |i| (i + 1) % order.len());
        if let Some(i) = self
            .other_groups
            .iter()
            .position(|g| g.container == order[next])
        {
            self.switch_group(i);
            if let Some(d) = self.editors.active() {
                tree.set_focus(Some(d.editor));
            }
        }
        true
    }

    /// Keep other views of each file in step with edits made in one
    /// (a full repaint of a view whose text changed elsewhere), and their
    /// colours with the syntax layer's.
    fn sync_views(
        &mut self,
        tree: &mut WidgetTree,
        aliases: &std::collections::HashMap<WidgetId, WidgetId>,
    ) {
        for v in aliases.keys().chain(aliases.values()) {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(*v) {
                let mut rects = e.sync_shared();
                rects.extend(e.restyle_if_changed());
                for r in rects {
                    tree.invalidate(r);
                }
            }
        }
    }

    /// The project's state to remember (D-105).
    pub fn capture_state(&self, tree: &mut WidgetTree) -> state::Workspace {
        // Every group's tabs, each file once (splits themselves aren't
        // remembered yet).
        let mut seen = std::collections::HashSet::new();
        let tabs: Vec<state::Tab> = self
            .all_docs()
            .into_iter()
            .filter(|(_, path)| seen.insert(path.clone()))
            .filter_map(|(editor, path)| {
                let e = tree.get_mut_quiet::<EditorView>(editor)?;
                Some(state::Tab {
                    path,
                    caret: e.buffer.utf16_position(e.buffer.caret()),
                    scroll_y: e.scroll_y,
                })
            })
            .collect();
        let active = self
            .editors
            .active()
            .and_then(|d| tabs.iter().position(|t| t.path == d.path));
        let mut ws = state::Workspace {
            tabs,
            active,
            ..Default::default()
        };
        for (a, area) in self.areas.iter().enumerate() {
            ws.shown[a] = area
                .shown
                .filter(|_| self.area_visible(tree, a))
                .and_then(|w| area.windows[w].0.as_str().strip_prefix("toolwindow."))
                .map(str::to_string);
            ws.sizes[a] = oxide_ui::kit::widgets::pane_size(tree, area.split);
            // A pair's second is its share of their place (D-222, D-394).
            if let (p, true) = pair_of(a) {
                ws.sizes[a] = Some(self.pair_fraction[p]);
            }
        }
        ws.settings = self.settings.project_values();
        // Tool windows moved (D-241).
        ws.anchors = self
            .moved
            .iter()
            .map(|(id, to)| (id.clone(), to.key().to_string()))
            .collect();
        ws.run = self.run_configs.local_json();
        // Run Anything's command lines (D-639), kept per project as
        // IntelliJ's `RunAnythingCache`.
        ws.run["anything"] = serde_json::json!(self.anything_recent);
        ws.debug = serde_json::json!({
            "breakpoints": self.debug.breakpoints.to_json(&self.root_dir),
            "exceptions": self.debug.breakpoints.exceptions_json(),
            "watches": self.debug.watches,
        });
        // Folds, per file still there (D-214); the most recent 300.
        ws.folds = self
            .fold_memory
            .iter()
            .filter(|(p, f)| !f.is_empty() && p.is_file())
            .map(|(p, f)| (p.clone(), f.clone()))
            .take(300)
            .collect();
        // Recent Files and bookmarks (D-251), of files still there.
        ws.recent = self
            .recent_files
            .iter()
            .filter(|p| p.is_file())
            .cloned()
            .collect();
        ws.bookmarks = self
            .bookmarks
            .iter()
            .filter(|(p, _)| p.is_file())
            .cloned()
            .collect();
        ws.branches = self.branch_memory.to_json();
        ws.folders = self.folders.marks_json();
        ws.stripes = self.stripe_order(tree);
        // Where Find in Files' and Settings' windows were (ADR 0013,
        // D-324), each its own key.
        let mut windows = serde_json::Map::new();
        if let Some(f) = self.find_in_files.frame() {
            windows.insert(
                "find_in_files".into(),
                serde_json::json!([f.x, f.y, f.w, f.h]),
            );
        }
        if let Some(f) = self.settings_dialog.frame {
            windows.insert("settings".into(), serde_json::json!([f.x, f.y, f.w, f.h]));
        }
        if let Some(w) = self.settings_dialog.sidebar {
            windows.insert("settings_sidebar".into(), serde_json::json!(w));
        }
        if let Some(f) = self.docs_window.frame {
            windows.insert("docs".into(), serde_json::json!([f.x, f.y, f.w, f.h]));
        }
        ws.windows = serde_json::Value::Object(windows);
        ws
    }

    /// Reopen remembered tabs (where they still exist) and the tool-window
    /// layout. Call before opening files asked for on the command line,
    /// which then come on top.
    pub fn restore_state(&mut self, tree: &mut WidgetTree) {
        if !self.persist {
            return;
        }
        let _ = state::opened(&self.root_dir);
        // Global settings, and the project's overrides (ADR 0008).
        if let Some(dir) = state::data_dir() {
            self.settings.load(&dir.join("settings.toml"));
            if let Some(e) = self.settings.error.take() {
                self.notice = Some(e);
            }
        }
        // Local History in the project's state folder (D-219).
        self.history =
            history::History::open(state::project_dir(&self.root_dir).map(|d| d.join("history")));
        let Some(ws) = state::Workspace::load(&self.root_dir) else {
            return;
        };
        self.settings.set_project_values(ws.settings.clone());
        let frame = |key: &str| {
            ws.windows[key].as_array().and_then(|a| {
                let n: Vec<f32> = a
                    .iter()
                    .filter_map(|v| v.as_f64())
                    .map(|v| v as f32)
                    .collect();
                (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0)
                    .then(|| oxide_render::Rect::new(n[0], n[1], n[2], n[3]))
            })
        };
        self.find_in_files.set_frame(frame("find_in_files"));
        self.settings_dialog.frame = frame("settings");
        self.docs_window.frame = frame("docs");
        self.settings_dialog.sidebar = ws.windows["settings_sidebar"].as_f64().map(|v| v as f32);
        self.fold_memory = ws.folds.clone().into_iter().collect();
        self.recent_files = ws.recent.clone();
        self.bookmarks = ws.bookmarks.clone();
        self.branch_memory = branches::model::Memory::from_json(&ws.branches);
        // Folders marked (D-382): read again with them.
        self.folders.set_marks_json(&ws.folders);
        if !self.folders.marks.is_empty() {
            self.apply_folders();
            self.rescan_project(tree);
        }
        self.load_run_configs(&ws.run);
        self.anything_recent = ws.run["anything"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        // Breakpoints and watches (D-180).
        self.debug
            .breakpoints
            .load(&ws.debug["breakpoints"], &self.root_dir);
        self.debug
            .breakpoints
            .load_exceptions(&ws.debug["exceptions"]);
        self.debug.watches = ws.debug["watches"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|w| w.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        // The minimap used to be remembered per project (D-147): a hidden
        // one carries over as the global setting, once.
        if ws.minimap == Some(false)
            && self
                .settings
                .get_in("editor.minimap", settings::Scope::Global)
                .is_none()
        {
            self.settings.set(
                "editor.minimap",
                Some(serde_json::Value::Bool(false)),
                settings::Scope::Global,
            );
            self.save_settings();
        }
        for t in &ws.tabs {
            if !t.path.is_file() {
                continue;
            }
            let Ok(i) = self.open(tree, &t.path) else {
                continue;
            };
            let editor = self.editors.docs[i].editor;
            let outside = !t.path.starts_with(&self.root_dir);
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                if outside {
                    e.buffer.set_read_only(true);
                }
                let at = e.buffer.char_at_utf16(t.caret.0, t.caret.1);
                e.buffer.set_caret(at, false);
                e.scroll_y = t.scroll_y;
            }
        }
        if let Some(i) = ws.active.and_then(|a| {
            let path = &ws.tabs.get(a)?.path;
            self.editors.position(path)
        }) {
            self.editors.select(tree, i);
        }
        // Tool windows where they were moved (D-241), before what shows.
        for (id, k) in &ws.anchors {
            if let Some(to) = Anchor::from_key(k) {
                let action = Action(format!("toolwindow.{id}").into());
                self.move_tool_window(tree, &action, to, false);
            }
        }
        // Their buttons in the order they were dragged to (D-383).
        let order = ws.stripes.clone();
        self.apply_stripe_order(tree, &order);
        for a in 0..AREAS {
            // A pair's second is a share of their place (D-222, D-394); a
            // height from before (D-220, D-221) goes back to half.
            if let (p, true) = pair_of(a) {
                if let Some(f) = ws.sizes[a].filter(|f| *f > 0.0 && *f < 1.0) {
                    self.pair_fraction[p] = f;
                    self.pair_set[p] = None;
                }
            } else if let Some(size) = ws.sizes[a] {
                oxide_ui::kit::widgets::set_pane_size(tree, self.areas[a].split, size);
            }
            match &ws.shown[a] {
                Some(id) => {
                    let action = Action(format!("toolwindow.{id}").into());
                    if self.find_tool_window(&action).is_some() {
                        self.show_tool_window(tree, &action, false);
                    }
                }
                None => {
                    if self.areas[a].shown.is_some() {
                        let area = &mut self.areas[a];
                        if let Some(w) = area.shown.take() {
                            Self::set_button_selected(tree, area.windows[w].2, false);
                        }
                        self.set_area_visible(tree, a, false, false);
                    }
                }
            }
        }
        self.focus_editor(tree);
    }

    fn save_state(&mut self, tree: &mut WidgetTree) {
        if self.persist
            && let Err(e) = self.capture_state(tree).save(&self.root_dir)
        {
            eprintln!("can't save the workspace state: {e}");
        }
    }

    /// Open `path` in a tab, focus it, and put the caret at an LSP position.
    /// Files outside the project (library sources) open read-only.
    fn open_and_focus(&mut self, tree: &mut WidgetTree, path: &Path, at: Option<(u32, u32)>) {
        match self.open(tree, path) {
            Ok(i) => {
                let editor = self.editors.docs[i].editor;
                let outside = !path.starts_with(&self.root_dir);
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                    if outside {
                        e.buffer.set_read_only(true);
                    }
                    if let Some((line, col)) = at {
                        e.go_to(line, col);
                    }
                }
                tree.set_focus(Some(editor));
                let f = tree.frame(editor);
                tree.invalidate(f);
            }
            Err(e) => set_label(
                tree,
                self.status_left,
                format!("Can't open {}: {e}", path.display()),
            ),
        }
    }

    /// A rescanned project: the Project view's tree and the file list.
    fn apply_rescan(
        &mut self,
        tree: &mut WidgetTree,
        files_tree: oxide_ui::tree::FileTree,
        files: Vec<String>,
    ) {
        self.search.set_files(files);
        let mut files_tree = Some(files_tree);
        let bodies: Vec<WidgetId> = self
            .areas
            .iter()
            .flat_map(|a| a.windows.iter().map(|w| w.1))
            .flat_map(|content| tree.children(content).to_vec())
            .flat_map(|w| {
                // The files may be one of several project views (D-337).
                let mut v = vec![w];
                v.extend(tree.children(w).iter().copied());
                v
            })
            .collect();
        for body in bodies {
            if let Some(view) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(body)
                && view.tree.root == self.root_dir
                && let Some(t) = files_tree.take()
            {
                view.set_scan_rules(self.folders.rules());
                view.set_tree(t);
                let f = tree.frame(body);
                tree.invalidate(f);
            }
        }
    }

    /// Changes on disk from other apps (D-117): swap in the rescanned
    /// Project view and file index, reload open documents, and tell the
    /// profiles.
    fn run_watch(&mut self, tree: &mut WidgetTree) {
        let Some(watch) = &self.watch else { return };
        let batches = watch.take();
        if batches.is_empty() {
            return;
        }
        let mut paths = Vec::new();
        let mut rescan = None;
        for b in batches {
            paths.extend(b.paths);
            if b.rescan.is_some() {
                rescan = b.rescan;
            }
        }
        paths.sort();
        paths.dedup();
        // Files or Git's own state changed: status again (D-152).
        self.git.refresh();
        if let Some(index) = &self.index {
            index.changed(paths.clone());
        }
        if let Some((files_tree, files)) = rescan {
            self.apply_rescan(tree, files_tree, files);
        }
        self.reload_changed(tree, &paths);
        self.analysis.files_changed(&paths);
        // Rerun Automatically (D-625).
        let delay =
            std::time::Duration::from_secs(self.settings.int("test.autotest_delay").max(0) as u64);
        self.run.files_changed(&paths, delay, self.waker.as_ref());
        if let Some(w) = &self.waker {
            for (t, _) in &mut self.tasks {
                t.files_changed(&paths, w);
            }
        }
    }

    /// Open documents another app changed: reload those without unsaved
    /// edits (as one undoable edit, so carets stay put); keep the others
    /// and say so. Our own saves match the saved hash and are skipped.
    fn reload_changed(&mut self, tree: &mut WidgetTree, paths: &[PathBuf]) {
        let mut seen = std::collections::HashSet::new();
        for (editor, path) in self.all_docs() {
            if !paths.contains(&path) || !seen.insert(path.clone()) {
                continue;
            }
            // Gone, unreadable or not text: keep the editor as it is.
            let Ok((disk, format)) = oxide_text::read_text(&path) else {
                continue;
            };
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            let mine = e.buffer.format();
            if e.buffer.saved_hash() == Some(oxide_text::hash_text(&disk))
                && (mine.line_ending, mine.encoding) == (format.line_ending, format.encoding)
            {
                continue;
            }
            if e.is_dirty() {
                // Ask (IntelliJ's File Cache Conflict), one file at a time.
                if !self.conflicts.contains(&path) {
                    self.conflicts.push(path);
                }
                continue;
            }
            Self::load_from_disk(tree, editor, &disk, format);
        }
        self.close_deleted(tree, paths);
    }

    /// Replace an editor's text with `disk` as one undoable edit (carets
    /// and markers kept around the change), now matching the file.
    fn load_from_disk(
        tree: &mut WidgetTree,
        editor: WidgetId,
        disk: &str,
        format: oxide_text::FileFormat,
    ) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let (range, text) = watch::splice(&e.buffer.text(), disk);
        let rects = e.apply_edits_keeping_caret(vec![(range, text)]);
        // The file's separator and encoding; the indent stays as it was.
        let mut f = e.buffer.format();
        (f.line_ending, f.encoding) = (format.line_ending, format.encoding);
        e.buffer.set_format(f);
        e.buffer.mark_saved();
        for r in rects {
            tree.invalidate(r);
        }
    }

    /// Close the tabs of files deleted on disk, unless they have unsaved
    /// edits (those stay, so nothing is lost; saving recreates the file).
    fn close_deleted(&mut self, tree: &mut WidgetTree, paths: &[PathBuf]) {
        let current = self.editors.container;
        loop {
            let found = std::iter::once(&self.editors)
                .chain(&self.other_groups)
                .enumerate()
                .find_map(|(g, group)| {
                    group.docs.iter().enumerate().find_map(|(i, d)| {
                        let gone = paths.contains(&d.path) && !d.path.exists();
                        let clean = tree
                            .get_mut_quiet::<EditorView>(d.editor)
                            .is_some_and(|e| !e.is_dirty());
                        (gone && clean).then_some((g, i))
                    })
                });
            let Some((g, i)) = found else { break };
            if g > 0 {
                self.switch_group(g - 1);
            }
            self.editors.close(tree, i);
            if self.editors.docs.is_empty() {
                self.remove_current_group(tree);
            }
        }
        // Back to the group that was current, if it's still there.
        if let Some(i) = self
            .other_groups
            .iter()
            .position(|g| g.container == current)
        {
            self.switch_group(i);
        }
    }

    /// The Terminal tool window's sessions (D-129): start one when it
    /// opens empty, take output, hide it when the last one closes.
    fn run_terminal(&mut self, tree: &mut WidgetTree) {
        let action = Action(format!("toolwindow.{}", "terminal").into());
        let Some((a, w)) = self.find_tool_window(&action) else {
            return;
        };
        let shown = self.areas[a].shown == Some(w) && self.area_visible(tree, a);
        let root = self.root_dir.clone();
        let out = self.terminal.sync(tree, shown, &root, self.waker.as_ref());
        if out.hide && self.areas[a].shown == Some(w) {
            self.hide_area(tree, a);
        }
        if let Some(n) = out.notice {
            self.notice = Some(n);
        }
        // The bell (D-453); Escape back to the editor.
        if out.bell {
            oxide_ui::beep();
        }
        if out.focus_editor {
            self.focus_editor(tree);
        }
        // The ⌄ menu (D-444): ask for a host, or the Terminal's settings.
        if let Some(at) = out.ssh {
            self.file_prompt
                .show_titled(tree, at, "New SSH Session", "user@host");
            self.file_prompt_for = Some(FilePrompt::SshSession);
        }
        if out.settings {
            self.settings_dialog.show(tree, &self.settings, true);
            self.settings_dialog.select_page(tree, "Tools/Terminal");
        }
    }

    /// The File Cache Conflict dialog (D-126): a file with unsaved edits
    /// changed on disk. Load File System Changes replaces the text (one
    /// undo step); Keep Memory Changes keeps it, to be saved over the
    /// file. Escape and Enter keep.
    fn run_conflicts(&mut self, tree: &mut WidgetTree) {
        if let Some((path, overlay, choice)) = &self.conflict {
            let Some(c) = choice.take() else { return };
            let (path, overlay) = (path.clone(), *overlay);
            tree.close_overlay(overlay);
            self.conflict = None;
            if c == 0
                && let Ok((disk, format)) = oxide_text::read_text(&path)
                && let Some((editor, _)) = self.all_docs().into_iter().find(|(_, p)| *p == path)
            {
                Self::load_from_disk(tree, editor, &disk, format);
            }
            self.focus_editor(tree);
        }
        while let Some(path) = (!self.conflicts.is_empty()).then(|| self.conflicts.remove(0)) {
            // Still a conflict? (Saved or reloaded since, or closed.)
            let Some((editor, _)) = self.all_docs().into_iter().find(|(_, p)| *p == path) else {
                continue;
            };
            let Ok((disk, _)) = oxide_text::read_text(&path) else {
                continue;
            };
            let still = tree.get_mut_quiet::<EditorView>(editor).is_some_and(|e| {
                e.is_dirty() && e.buffer.saved_hash() != Some(oxide_text::hash_text(&disk))
            });
            if !still {
                continue;
            }
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let message = format!("Changes have been made to '{name}' in memory and on disk.");
            let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                tree,
                "File Cache Conflict",
                &[&message],
                &["Load File System Changes", "Keep Memory Changes"],
                1,
                1,
            );
            self.conflict = Some((path, overlay, choice));
            break;
        }
    }

    /// Start tasks once a waker exists, then apply their results.
    fn run_tasks(&mut self, tree: &mut WidgetTree, waker: Option<Waker>) {
        if self.waker.is_none()
            && let Some(w) = waker
        {
            let sw = w.clone();
            self.search.start(std::sync::Arc::new(move || sw.wake()));
            let ww = w.clone();
            match watch::Watch::start(
                &self.root_dir,
                self.excluded.clone(),
                self.folders.rules(),
                move || ww.wake(),
            ) {
                Ok(watch) => self.watch = Some(watch),
                Err(e) => eprintln!("not watching {}: {e}", self.root_dir.display()),
            }
            for (t, _) in &mut self.tasks {
                t.start(w.clone());
            }
            // The active profiles' tasks have started (D-345).
            for p in &mut self.profile_state.parts {
                p.started |= self.profile_state.active.contains(&p.id);
            }
            self.waker = Some(w);
            self.start_index();
        }
        if self.waker.is_some() {
            let mut failed = false;
            let mut opens = Vec::new();
            let mut asked = Vec::new();
            let mut runs = Vec::new();
            let mut asks_run = Vec::new();
            let mut builds = Vec::new();
            for (t, status) in &mut self.tasks {
                if let Some(s) = t.poll(tree) {
                    *status = Some(s);
                }
                opens.extend(t.take_opens());
                asked.extend(t.take_actions());
                runs.extend(t.take_runs());
                asks_run.extend(t.take_run_asks());
                builds.extend(t.take_builds());
                // Syncs and builds in the Build window (D-252); one that
                // fails shows it, as IntelliJ does.
                let events = t.build_events();
                if !events.is_empty() {
                    failed |= self.build.apply(tree, events);
                }
            }
            if failed {
                self.show_tool_window(tree, &build::action(), false);
            }
            // Builds a profile asked for (D-619), as Build Project's.
            for b in builds {
                self.start_build(b, builds::Purpose::Asked);
            }
            self.run_builds(tree);
            self.advance_launch(tree);
            self.run_anything_typing(tree);
            self.run_anything_choice(tree);
            self.poll_rerun_ask(tree);
            // Debugs and edits a profile asked for (D-640), on the
            // configuration a ▶ would make.
            for (r, ask) in asks_run {
                let n = self.run_configs.temporary(&r.kind, &r.name, r.values);
                match ask {
                    profile::RunAsk::Debug => self.debug_configuration(tree, &n),
                    profile::RunAsk::Edit => {
                        self.run_configs.selected = Some(n);
                        self.edit_run_configs(tree);
                    }
                }
            }
            // Runs a profile asked for (D-464), as a ▶'s.
            for r in runs {
                let n = self.run_configs.temporary(&r.kind, &r.name, r.values);
                self.run_configuration(&n);
            }
            // Actions a profile asked for (D-341).
            for action in asked {
                self.perform_action_without_cx(tree, &action);
            }
            // Files a profile's window asked for (D-290).
            for path in opens {
                if let Err(e) = self.open(tree, &path) {
                    set_label(
                        tree,
                        self.status_left,
                        format!("Can't open {}: {e}", path.display()),
                    );
                }
            }
            self.build.sync(tree);
            self.run_agents(tree);
            // Rerun and Stop (D-254): the profile's actions.
            for a in self.build.take_actions() {
                self.perform_action_without_cx(tree, &a);
            }
        }
    }

    /// Register the workbench's actions, keys and menu items on a window.
    pub fn install(
        &self,
        keymap: &mut Keymap,
        registry: &mut ActionRegistry,
        menu: &mut Option<MenuBar>,
    ) {
        install_builtin(keymap, registry);
        // Plugins' actions (D-380): titles, and keys if they ask for any
        // (never a plain key).
        for a in &self.extensions.actions {
            if registry.title(&a.action).is_none() {
                registry.register_owned(a.action.clone(), a.title.clone());
            }
            if let Some(k) = &a.keys
                && k.contains('+')
            {
                keymap.bind(k, a.action.clone());
            }
        }
        for (action, title, keys) in self.registered.iter().chain(&self.profile_actions) {
            if let Some(k) = keys
                && keymap
                    .lookup(&oxide_ui::kit::Keystroke::parse(k).unwrap())
                    .is_empty()
            {
                keymap.bind(k, action.clone());
            }
            if registry.title(action).is_none() {
                registry.register_owned(action.clone(), title.clone());
            }
        }
        for r in &self.server_requests {
            if let Some(k) = r.keys
                && keymap
                    .lookup(&oxide_ui::kit::Keystroke::parse(k).unwrap())
                    .is_empty()
            {
                keymap.bind(k, r.action.clone());
            }
            if registry.title(&r.action).is_none() {
                registry.register_owned(r.action.clone(), r.title.to_string());
            }
        }
        if let Some(bar) = menu {
            // A Build menu, after Refactor (D-614), as IntelliJ's.
            if !bar.menus.iter().any(|m| m.title == "Build") {
                let at = bar
                    .menus
                    .iter()
                    .position(|m| m.title == "Refactor")
                    .map_or(bar.menus.len(), |i| i + 1);
                bar.menus.insert(
                    at,
                    oxide_ui::kit::Menu::new(
                        "Build",
                        vec![
                            MenuItem::Action(builds::BUILD_PROJECT),
                            MenuItem::Action(builds::BUILD_CONFIGURATION),
                            MenuItem::Separator,
                            MenuItem::Action(builds::STOP_BUILD),
                        ],
                    ),
                );
            }
            // A Run menu, after Build (D-142).
            if !bar.menus.iter().any(|m| m.title == "Run") {
                let at = bar
                    .menus
                    .iter()
                    .position(|m| m.title == "Build" || m.title == "Refactor")
                    .map_or(bar.menus.len(), |i| i + 1);
                bar.menus.insert(
                    at,
                    oxide_ui::kit::Menu::new(
                        "Run",
                        vec![
                            MenuItem::Action(run::RUN),
                            MenuItem::Action(run::RUN_CONTEXT),
                            MenuItem::Action(debug::DEBUG),
                            MenuItem::Action(debug::DEBUG_CONTEXT),
                            MenuItem::Action(run::CHOOSE_RUN),
                            MenuItem::Action(run::CHOOSE_DEBUG),
                            MenuItem::Action(run::EDIT_CONFIGS),
                            MenuItem::Separator,
                            MenuItem::Action(run::STOP),
                            MenuItem::Separator,
                            MenuItem::Action(debug::STEP_OVER),
                            MenuItem::Action(debug::STEP_INTO),
                            MenuItem::Action(debug::STEP_OUT),
                            MenuItem::Action(debug::RESUME),
                            MenuItem::Action(debug::PAUSE),
                            MenuItem::Separator,
                            MenuItem::Action(debug::RUN_TO_CURSOR),
                            MenuItem::Action(debug::EVALUATE),
                            MenuItem::Action(debug::RELOAD_CLASSES),
                            MenuItem::Separator,
                            MenuItem::Action(debug::TOGGLE_BREAKPOINT),
                            MenuItem::Action(debug::VIEW_BREAKPOINTS),
                        ],
                    ),
                );
            }
            // OxIDE ▸ Settings… after About (ADR 0008).
            if let Some(app) = bar.menus.first_mut()
                && !app
                    .items
                    .iter()
                    .any(|i| matches!(i, MenuItem::Action(a) if *a == SETTINGS))
            {
                let at = app.items.len().min(1);
                app.items.insert(at, MenuItem::Separator);
                app.items.insert(at + 1, MenuItem::Action(SETTINGS));
            }
            // Help ▸ OxIDE Documentation, first (D-431).
            if let Some(help) = bar.menus.iter_mut().find(|m| m.title == "Help")
                && !help
                    .items
                    .iter()
                    .any(|i| matches!(i, MenuItem::Action(a) if *a == DOCUMENTATION))
            {
                help.items.insert(0, MenuItem::Action(DOCUMENTATION));
            }
            // A Git menu, after Tools (D-152, D-629).
            // File › Open… first (D-375).
            if let Some(file) = bar.menus.iter_mut().find(|m| m.title == "File")
                && !file
                    .items
                    .iter()
                    .any(|i| matches!(i, MenuItem::Action(a) if *a == OPEN_PROJECT))
            {
                // And New Project…, Clone Repository…, Close Project (D-376).
                // And Welcome Screen (D-568).
                for (i, a) in [
                    NEW_PROJECT,
                    OPEN_PROJECT,
                    CLONE_REPOSITORY,
                    SHOW_WELCOME,
                    CLOSE_PROJECT,
                ]
                .into_iter()
                .enumerate()
                {
                    file.items.insert(i, MenuItem::Action(a));
                }
                file.items.insert(5, MenuItem::Separator);
            }
            // Plugins' actions in the Edit or Code menu (D-380).
            for a in &self.extensions.actions {
                let title = match a.menu {
                    extensions::MenuPlace::Edit => "Edit",
                    extensions::MenuPlace::Code => "Code",
                    extensions::MenuPlace::None => continue,
                };
                if let Some(m) = bar.menus.iter_mut().find(|m| m.title == title)
                    && !m
                        .items
                        .iter()
                        .any(|i| matches!(i, MenuItem::Action(x) if *x == a.action))
                {
                    if !m.items.iter().any(
                        |i| matches!(i, MenuItem::Action(x) if x.as_str().starts_with("plugin.")),
                    ) {
                        m.items.push(MenuItem::Separator);
                    }
                    m.items.push(MenuItem::Action(a.action.clone()));
                }
            }
            // File › Local History (D-219).
            if let Some(file) = bar.menus.iter_mut().find(|m| m.title == "File")
                && !file
                    .items
                    .iter()
                    .any(|i| matches!(i, MenuItem::Submenu(m) if m.title == "Local History"))
            {
                file.items.push(MenuItem::Separator);
                file.items.push(MenuItem::Submenu(oxide_ui::kit::Menu::new(
                    "Local History",
                    vec![
                        MenuItem::Action(LOCAL_HISTORY),
                        MenuItem::Action(LOCAL_HISTORY_REVERT),
                    ],
                )));
            }
            // A Tools menu, after Run (D-629), as IntelliJ's: Save as
            // Live Template is where RustRover has it.
            if !bar.menus.iter().any(|m| m.title == "Tools") {
                let at = bar
                    .menus
                    .iter()
                    .position(|m| m.title == "Run")
                    .map_or(bar.menus.len(), |i| i + 1);
                bar.menus.insert(
                    at,
                    oxide_ui::kit::Menu::new(
                        "Tools",
                        vec![MenuItem::Action(actions::SAVE_AS_LIVE_TEMPLATE)],
                    ),
                );
            }
            if !bar.menus.iter().any(|m| m.title == "Git") {
                let at = ["Tools", "Run"]
                    .iter()
                    .find_map(|t| bar.menus.iter().position(|m| m.title == *t))
                    .map_or(bar.menus.len(), |i| i + 1);
                bar.menus.insert(
                    at,
                    oxide_ui::kit::Menu::new(
                        "Git",
                        vec![
                            MenuItem::Action(GIT_COMMIT),
                            MenuItem::Action(GIT_SHOW_DIFF),
                            MenuItem::Action(GIT_ANNOTATE),
                            MenuItem::Action(GIT_RESOLVE),
                            MenuItem::Action(GIT_BRANCHES),
                            MenuItem::Separator,
                            MenuItem::Action(GIT_FETCH),
                            MenuItem::Action(GIT_PULL),
                            MenuItem::Action(GIT_PUSH),
                            MenuItem::Separator,
                            MenuItem::Action(GIT_INIT),
                        ],
                    ),
                );
            }
            // View › Minimap, after Tool Windows.
            for m in &mut bar.menus {
                if m.title == "View"
                    && !m
                        .items
                        .iter()
                        .any(|i| matches!(i, MenuItem::Action(a) if *a == TOGGLE_MINIMAP))
                {
                    let at = m
                        .items
                        .iter()
                        .position(
                            |i| matches!(i, MenuItem::Submenu(s) if s.title == "Tool Windows"),
                        )
                        .map_or(m.items.len(), |i| i + 1);
                    m.items.insert(at, MenuItem::Action(TOGGLE_MINIMAP));
                }
            }
            // View › Appearance › Compact Mode, after the Minimap.
            for m in &mut bar.menus {
                if m.title == "View"
                    && !m
                        .items
                        .iter()
                        .any(|i| matches!(i, MenuItem::Submenu(s) if s.title == "Appearance"))
                {
                    let at = m
                        .items
                        .iter()
                        .position(|i| matches!(i, MenuItem::Action(a) if *a == TOGGLE_MINIMAP))
                        .map_or(m.items.len(), |i| i + 1);
                    m.items.insert(
                        at,
                        MenuItem::Submenu(oxide_ui::kit::Menu::new(
                            "Appearance",
                            vec![MenuItem::Action(TOGGLE_COMPACT)],
                        )),
                    );
                }
            }
            // Navigate › Line/Column…, after the Go to items.
            for m in &mut bar.menus {
                if m.title == "Navigate"
                    && !m
                        .items
                        .iter()
                        .any(|i| matches!(i, MenuItem::Action(a) if *a == GOTO_LINE))
                {
                    let at = m
                        .items
                        .iter()
                        .position(
                            |i| matches!(i, MenuItem::Action(a) if *a == actions::GOTO_SYMBOL),
                        )
                        .map_or(m.items.len(), |i| i + 1);
                    m.items.insert(at, MenuItem::Action(GOTO_LINE));
                }
            }
            // Languages' server requests, in View after Type Info (D-595).
            if let Some(m) = bar.menus.iter_mut().find(|m| m.title == "View") {
                let mut at = m
                    .items
                    .iter()
                    .position(|i| matches!(i, MenuItem::Action(a) if *a == actions::TYPE_INFO))
                    .map_or(m.items.len(), |i| i + 1);
                for r in &self.server_requests {
                    if !m
                        .items
                        .iter()
                        .any(|i| matches!(i, MenuItem::Action(a) if *a == r.action))
                    {
                        m.items.insert(at, MenuItem::Action(r.action.clone()));
                        at += 1;
                    }
                }
            }
            // View › Tool Windows lists every tool window.
            for m in &mut bar.menus {
                if m.title != "View" {
                    continue;
                }
                for item in &mut m.items {
                    if let MenuItem::Submenu(sub) = item
                        && sub.title == "Tool Windows"
                    {
                        sub.items = self
                            .registered
                            .iter()
                            .map(|(a, _, _)| MenuItem::Action(a.clone()))
                            .collect();
                    }
                }
            }
        }
    }

    fn find_tool_window(&self, action: &Action) -> Option<(usize, usize)> {
        self.areas.iter().enumerate().find_map(|(a, area)| {
            area.windows
                .iter()
                .position(|(act, _, _)| act == action)
                .map(|w| (a, w))
        })
    }

    /// The first focusable widget in `id`'s subtree.
    fn first_focusable(tree: &mut WidgetTree, id: WidgetId) -> Option<WidgetId> {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if tree.widget_mut(n).is_some_and(|w| w.accepts_focus()) {
                return Some(n);
            }
            stack.extend(tree.children(n).iter().rev());
        }
        None
    }

    fn set_button_selected(tree: &mut WidgetTree, button: WidgetId, selected: bool) {
        if let Some(b) = tree.get_mut_quiet::<StripeButton>(button)
            && b.selected != selected
        {
            b.selected = selected;
            let f = tree.frame(button);
            tree.invalidate(f);
        }
    }

    fn show_tool_window(&mut self, tree: &mut WidgetTree, action: &Action, focus: bool) {
        let Some((a, w)) = self.find_tool_window(action) else {
            return;
        };
        let area = &mut self.areas[a];
        for (i, (_, content, button)) in area.windows.iter().enumerate() {
            tree.set_hidden(*content, i != w);
            Self::set_button_selected(tree, *button, i == w);
        }
        area.shown = Some(w);
        let content = area.windows[w].1;
        if !self.area_visible(tree, a) {
            self.set_area_visible(tree, a, true, true);
        }
        if focus && let Some(f) = Self::first_focusable(tree, content) {
            tree.set_focus(Some(f));
        }
    }

    fn hide_area(&mut self, tree: &mut WidgetTree, a: usize) {
        let area = &mut self.areas[a];
        if let Some(w) = area.shown.take() {
            Self::set_button_selected(tree, area.windows[w].2, false);
        }
        self.set_area_visible(tree, a, false, true);
        self.focus_editor(tree);
    }

    /// Keep each pair's second area at its share of their place (D-221,
    /// D-222, D-394): half at first; a drag of its divider sets a new
    /// share, and when the place's size changes both keep theirs. The
    /// columns divide their height, the bottom row its width.
    fn sync_pairs(&mut self, tree: &mut WidgetTree) {
        for (p, (_, second)) in PAIRS.into_iter().enumerate() {
            let split = self.areas[second].split;
            let Some(now) = oxide_ui::kit::widgets::pane_size(tree, split) else {
                continue;
            };
            if let Some((set, avail)) = self.pair_set[p]
                && now != set
                && avail > 0.0
            {
                // Dragged: its share of the room it had then.
                self.pair_fraction[p] = (now / avail).clamp(0.05, 0.95);
            }
            let f = tree.frame(split);
            let room = if second == Anchor::BottomRight.index() {
                f.w
            } else {
                f.h
            };
            let avail = room - theme::metrics().island_gap;
            if avail <= 0.0 {
                continue;
            }
            let target = (self.pair_fraction[p] * avail).round();
            if target != now {
                oxide_ui::kit::widgets::set_pane_size(tree, split, target);
            }
            self.pair_set[p] = Some((target, avail));
        }
    }

    /// Whether an area shows (or is sliding in). A pair's two (D-220,
    /// D-394) show when their place does and their part of it does.
    fn area_visible(&self, tree: &mut WidgetTree, a: usize) -> bool {
        let (p, second) = pair_of(a);
        let (x, y) = PAIRS[p];
        let place = self.areas[x].split;
        let divide = self.areas[y].split;
        is_pane_visible(tree, place)
            && if second {
                is_pane_visible(tree, divide)
            } else {
                oxide_ui::kit::widgets::is_flex_visible(tree, divide)
            }
    }

    /// Show or hide an area. A pair's place (the left or right column,
    /// the bottom row; D-220, D-394) slides in or out when the first of
    /// its two opens or the last closes; while it shows, the other one
    /// slides in beside it, or out (the one left growing to fill it).
    fn set_area_visible(&mut self, tree: &mut WidgetTree, a: usize, visible: bool, animated: bool) {
        use oxide_ui::kit::widgets::{is_flex_visible, set_flex_visible};
        self.sync_pairs(tree);
        let (p, second) = pair_of(a);
        let (x, y) = PAIRS[p];
        let place = self.areas[x].split;
        let divide = self.areas[y].split;
        let mut want = [self.area_visible(tree, x), self.area_visible(tree, y)];
        want[usize::from(second)] = visible;
        let [first, other] = want;
        if !first && !other {
            set_pane_visible(tree, place, false, animated);
            return;
        }
        if !is_pane_visible(tree, place) {
            // The place slides in already holding what it'll show.
            if other {
                set_pane_visible(tree, divide, true, false);
                set_flex_visible(tree, divide, first, false);
            } else {
                set_flex_visible(tree, divide, true, false);
                set_pane_visible(tree, divide, false, false);
            }
            set_pane_visible(tree, place, true, animated);
            return;
        }
        match (first, other) {
            (true, false) => {
                if !is_flex_visible(tree, divide) {
                    set_flex_visible(tree, divide, true, false);
                }
                set_pane_visible(tree, divide, false, animated);
            }
            (false, true) => {
                if !is_pane_visible(tree, divide) {
                    set_pane_visible(tree, divide, true, false);
                }
                set_flex_visible(tree, divide, false, animated);
            }
            _ => {
                if !is_flex_visible(tree, divide) {
                    set_flex_visible(tree, divide, true, animated);
                }
                if !is_pane_visible(tree, divide) {
                    set_pane_visible(tree, divide, true, animated);
                }
            }
        }
    }

    fn focus_editor(&self, tree: &mut WidgetTree) {
        if let Some(d) = self.editors.active() {
            tree.set_focus(Some(d.editor));
        }
    }

    /// IntelliJ's tool-window toggle: show and focus it; if it's already
    /// focused, hide it and go back to the editor. A shown tool window
    /// also hides when its stripe button is clicked, or when nothing in
    /// it can take focus (e.g. Cargo's list), else it could never close.
    pub fn toggle_tool_window(&mut self, tree: &mut WidgetTree, action: &Action) {
        let clicked = self.stripe_clicked.take();
        let Some((a, w)) = self.find_tool_window(action) else {
            return;
        };
        let content = self.areas[a].windows[w].1;
        let showing = self.areas[a].shown == Some(w) && self.area_visible(tree, a);
        let focused_inside = tree
            .focused()
            .is_some_and(|f| tree.is_descendant_or_self(f, content));
        if showing && (focused_inside || clicked || Self::first_focusable(tree, content).is_none())
        {
            self.hide_area(tree, a);
        } else {
            self.show_tool_window(tree, action, true);
        }
    }

    /// Open a file in a tab (or select its tab).
    /// Show `path` in the preview tab (D-587), keeping the focus where it
    /// is (the Project view). Files that open in viewers, or are open in
    /// another group, open as usual.
    pub fn preview(&mut self, tree: &mut WidgetTree, path: &Path) {
        let focus = tree.focused();
        let plain = viewers::kind_by_name(path).is_some()
            || viewers::is_binary(path)
            || self
                .other_groups
                .iter()
                .any(|g| g.docs.iter().any(|d| d.path == path));
        let known = self.editors.position(path).is_some();
        let opened = if plain || known {
            self.open(tree, path)
        } else {
            let h = (self.highlighter_for)(path);
            self.editors
                .open_preview(tree, path, h)
                .inspect(|&i| self.set_up_editor(tree, i, path))
        };
        if let Err(e) = opened {
            set_label(
                tree,
                self.status_left,
                format!("Can't open {}: {e}", path.display()),
            );
        }
        if focus.is_some() {
            tree.set_focus(focus);
        }
    }

    pub fn open(&mut self, tree: &mut WidgetTree, path: &Path) -> std::io::Result<usize> {
        // An image, a font, an archive or bytes that aren't text: a viewer
        // (D-532), not a text editor.
        let viewer = viewers::kind_by_name(path)
            .or_else(|| viewers::is_binary(path).then_some(viewers::Kind::Binary));
        if let Some(kind) = viewer {
            if let Some(i) = self.editors.position(path) {
                self.editors.select(tree, i);
                return Ok(i);
            }
            let tab = viewers::open(tree, path, kind).map_err(std::io::Error::other)?;
            return Ok(self.editors.add_widget(tree, path, tab));
        }
        // A file without an extension: its `#!` line may say its language
        // (D-396), before anything asks.
        if path.extension().is_none()
            && let Ok(mut f) = std::fs::File::open(path)
        {
            use std::io::Read;
            let mut head = [0u8; 256];
            let n = f.read(&mut head).unwrap_or(0);
            language::note_first_line(path, &String::from_utf8_lossy(&head[..n]));
        }
        let h = (self.highlighter_for)(path);
        // Open in another group but not this one: another view of the
        // same document (never a second copy of the text).
        if self.editors.position(path).is_none()
            && let Some(other) = self
                .other_groups
                .iter()
                .flat_map(|g| &g.docs)
                .find(|d| d.path == path)
                .map(|d| d.editor)
            && let Some(view) = tree.get_mut_quiet::<EditorView>(other).map(|e| e.share(h))
        {
            return Ok(self.editors.add_view(tree, path, view));
        }
        let h = (self.highlighter_for)(path);
        let known = self.editors.position(path).is_some();
        let i = self.editors.open(tree, path, h)?;
        if !known {
            self.set_up_editor(tree, i, path);
        }
        Ok(i)
    }

    /// How saving `path` strips trailing spaces (D-593), from the
    /// settings: `(all lines, keep the caret's)`, or not at all.
    fn strip_for(&self, path: &Path) -> Option<(bool, bool)> {
        let s = &self.settings;
        let mode = s.text("editor.strip_trailing");
        if mode == "none" || name_matches(path, &s.text("editor.strip_skip")) {
            return None;
        }
        Some((mode == "all", s.bool("editor.strip_keep_caret")))
    }

    /// A file just opened in tab `i`: its indent, comments, pairs and
    /// statements from settings and its language.
    fn set_up_editor(&mut self, tree: &mut WidgetTree, i: usize, path: &Path) {
        {
            let editor = self.editors.docs[i].editor;
            let strip = self.strip_for(path);
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                e.set_strip_on_save(strip);
                // ⌘S is Save All, the workbench's (D-593).
                e.set_owner_saves(true);
            }
            self.indent_from_settings(tree, editor);
            let tokens = language::comment_tokens(&self.comments, path);
            let pairs = self.pairs_for(path);
            let hook = language::typed_hook_for(&self.pairs, path, &self.settings);
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                e.set_comment_tokens(tokens);
                e.buffer.set_pairs(pairs);
                e.buffer.set_typed_hook(hook);
                e.buffer
                    .set_statements(language::statements_for(&self.statements, path));
            }
        }
    }

    /// The breadcrumbs for the active editor (D-143): the project and the
    /// path to the file (with icons), then the symbols around the caret.
    fn crumbs_now(&self, tree: &mut WidgetTree) -> Vec<breadcrumbs::Crumb> {
        use breadcrumbs::{Crumb, Target};
        let name_of = |p: &Path| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        let Some(d) = self.editors.active() else {
            let mut c = self.path_crumb(&self.root_dir, true);
            c.icon = Some(oxide_ui::icons::module().clone());
            return vec![c];
        };
        // The project, then each folder down to the file; outside the
        // project, the last few.
        let mut dirs: Vec<&Path> = d.path.ancestors().skip(1).collect();
        dirs.reverse();
        let mut out: Vec<Crumb> = match dirs.iter().position(|p| *p == self.root_dir) {
            Some(r) => dirs[r..].iter().map(|p| self.path_crumb(p, true)).collect(),
            None => dirs[dirs.len().saturating_sub(2)..]
                .iter()
                .map(|p| self.path_crumb(p, true))
                .collect(),
        };
        if out.first().is_some_and(|c| c.text.is_empty()) {
            out[0].text = name_of(&self.root_dir);
        }
        // As RustRover's: the project with the module icon, folders bare
        // (their popups keep the folder icons; D-148).
        for (i, c) in out.iter_mut().enumerate() {
            c.icon = (i == 0 && matches!(&c.target, Target::Folder(p) if *p == self.root_dir))
                .then(|| oxide_ui::icons::module().clone());
        }
        out.push(self.path_crumb(&d.path, false));
        // Symbols from the document's syntax (its primary view's).
        let primary = self.primaries.get(&d.path).copied().unwrap_or(d.editor);
        if let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) {
            let rope = e.buffer.rope().clone();
            let at = rope.char_to_byte(e.buffer.caret().min(rope.len_chars()));
            let grammar = self.syntax.grammar_name(primary).unwrap_or("");
            for sym in self.syntax.symbols_at(primary, &rope, at) {
                out.push(Crumb {
                    icon: language::symbol_icon(
                        &self.symbol_icons,
                        grammar,
                        sym.kind,
                        sym.parent_kind,
                    ),
                    text: sym.label,
                    target: Target::Symbol {
                        line: sym.line,
                        start: sym.start,
                    },
                });
            }
        }
        out
    }

    /// A crumb for a folder or file, with its icon.
    fn path_crumb(&self, path: &Path, folder: bool) -> breadcrumbs::Crumb {
        use breadcrumbs::{Crumb, Target};
        let text = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if folder {
            Crumb {
                text,
                icon: Some(oxide_ui::icons::folder().clone()),
                target: Target::Folder(path.to_path_buf()),
            }
        } else {
            let icon = language::icon_for_path(&self.editors.icons, path);
            Crumb {
                text,
                icon: Some(icon),
                target: Target::File(path.to_path_buf()),
            }
        }
    }

    /// What's inside a crumb, for its popup: a folder's folders then files
    /// (excluded folders left out), or a file's or symbol's symbols.
    fn crumb_children(
        &self,
        tree: &mut WidgetTree,
        target: &breadcrumbs::Target,
    ) -> Vec<(breadcrumbs::Crumb, breadcrumbs::Target)> {
        use breadcrumbs::{Crumb, Target};
        match target {
            Target::Folder(dir) => {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    return Vec::new();
                };
                let mut rows: Vec<(bool, String, PathBuf)> = entries
                    .flatten()
                    .map(|e| {
                        let p = e.path();
                        (!p.is_dir(), e.file_name().to_string_lossy().into_owned(), p)
                    })
                    .filter(|(file, _, p)| {
                        *file
                            || !oxide_index::is_excluded(
                                &p.strip_prefix(&self.root_dir)
                                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                                    .unwrap_or_default(),
                                &self.excluded,
                            )
                    })
                    .collect();
                rows.sort_by_key(|(file, name, _)| (*file, name.to_lowercase()));
                rows.into_iter()
                    .map(|(file, _, p)| {
                        let c = self.path_crumb(&p, !file);
                        let t = c.target.clone();
                        (c, t)
                    })
                    .collect()
            }
            Target::File(_) | Target::Symbol { .. } => {
                let parent = match target {
                    Target::Symbol { start, .. } => Some(*start),
                    _ => None,
                };
                let Some(d) = self.editors.active() else {
                    return Vec::new();
                };
                let primary = self.primaries.get(&d.path).copied().unwrap_or(d.editor);
                let Some(rope) = tree
                    .get_mut_quiet::<EditorView>(d.editor)
                    .map(|e| e.buffer.rope().clone())
                else {
                    return Vec::new();
                };
                let grammar = self.syntax.grammar_name(primary).unwrap_or("");
                self.syntax
                    .symbol_children(primary, &rope, parent)
                    .into_iter()
                    .map(|sym| {
                        let t = Target::Symbol {
                            line: sym.line,
                            start: sym.start,
                        };
                        (
                            Crumb {
                                icon: language::symbol_icon(
                                    &self.symbol_icons,
                                    grammar,
                                    sym.kind,
                                    sym.parent_kind,
                                ),
                                text: sym.label,
                                target: t.clone(),
                            },
                            t,
                        )
                    })
                    .collect()
            }
        }
    }

    /// Breadcrumbs (D-145): a click lists what's inside the crumb in a
    /// popup above it, the next crumb along selected (a symbol with
    /// nothing inside goes to its line). Choosing a folder lists it in
    /// turn; a file opens; a symbol is gone to.
    fn run_crumbs(&mut self, tree: &mut WidgetTree) {
        use breadcrumbs::Target;
        let clicks: Vec<usize> = self.crumb_clicks.borrow_mut().drain(..).collect();
        for i in clicks {
            let Some((crumbs, rect)) = tree
                .get_mut_quiet::<breadcrumbs::Breadcrumbs>(self.crumbs)
                .and_then(|b| Some((b.crumbs().to_vec(), b.crumb_rect(i)?)))
            else {
                continue;
            };
            let target = crumbs[i].target.clone();
            let rows = self.crumb_children(tree, &target);
            if rows.is_empty() {
                if let Target::Symbol { line, .. } = target {
                    self.crumb_popup.close(tree);
                    self.go_to_line(tree, line);
                }
                continue;
            }
            let next = crumbs.get(i + 1).map(|c| &c.target);
            let selected = next.and_then(|n| rows.iter().position(|(_, t)| t == n));
            self.crumb_popup.show(tree, rect, rows, selected);
        }
        if let Some((target, anchor)) = self.crumb_popup.chosen(tree) {
            match target {
                Target::Folder(_) => {
                    let rows = self.crumb_children(tree, &target);
                    self.crumb_popup.show(tree, anchor, rows, None);
                }
                Target::File(path) => {
                    if let Err(e) = self.open(tree, &path) {
                        self.notice = Some(format!("Can't open {}: {e}", path.display()));
                    }
                }
                Target::Symbol { line, .. } => self.go_to_line(tree, line),
            }
        }
    }

    /// Hints over declarations (D-481): brought up to date for the editors
    /// shown, and their clicks acted on (usages found, the file
    /// annotated).
    fn run_code_vision(&mut self, tree: &mut WidgetTree) {
        let shown: Vec<(WidgetId, WidgetId, PathBuf)> = std::iter::once(&self.editors)
            .chain(self.other_groups.iter())
            .filter_map(|g| g.active())
            .map(|d| {
                let primary = self.primaries.get(&d.path).copied().unwrap_or(d.editor);
                (d.editor, primary, d.path.clone())
            })
            .filter(|(e, ..)| tree.get_mut_quiet::<EditorView>(*e).is_some())
            .collect();
        let shows = (
            self.settings.bool("editor.code_vision.usages"),
            self.settings.bool("editor.code_vision.authors"),
        );
        let (blames, hunks, blame_gen) = (&self.blames, &self.git.hunks, self.blame_gen);
        // What a file's authors depend on: its blame and its hunks
        // against HEAD (lines changed since have none).
        let blame_of = |editor: WidgetId, _: &PathBuf| {
            let h = hunks.get(&editor);
            let sig = h.map_or(0, |h| {
                h.iter().fold(h.len() as u64, |a, x| {
                    a.wrapping_mul(31)
                        .wrapping_add(x.marker.lines.start as u64 * 7 + x.marker.lines.end as u64)
                })
            });
            blame_gen.wrapping_mul(1_000_003).wrapping_add(sig)
        };
        let authors =
            |editor: WidgetId, path: &PathBuf, n: usize| -> Vec<Option<(String, usize)>> {
                let Some((lines, commits)) = blames.get(path) else {
                    return Vec::new();
                };
                let h = hunks.get(&editor).cloned().unwrap_or_default();
                git::head_lines(&h, n)
                    .into_iter()
                    .map(|h| {
                        let c = *lines.get(h?)?;
                        Some((commits.get(c)?.author.clone(), c))
                    })
                    .collect()
            };
        let (next, ask) = self.code_vision.sync(
            tree,
            &self.syntax,
            &mut self.analysis,
            &shown,
            shows,
            &blame_of,
            &authors,
        );
        for path in ask {
            if !self.git.blame(&path) {
                self.code_vision.blame_not_asked(&path);
            }
        }
        if let Some(at) = next {
            tree.invalidate_at(code_vision::wake_rect(), at);
        }
        for click in self.code_vision.clicks(tree, &shown) {
            match click {
                code_vision::Click::Usages(editor, at) => {
                    if let Some(e) = tree.get_mut::<EditorView>(editor) {
                        e.buffer.set_caret(at, false);
                    }
                    tree.set_focus(Some(editor));
                    self.perform_action_without_cx(tree, &actions::FIND_USAGES);
                }
                // The author again closes it (D-484), in the editor clicked.
                code_vision::Click::Annotate(editor) => {
                    tree.set_focus(Some(editor));
                    if let Some(path) = self.path_of(editor) {
                        self.toggle_annotate_of(tree, editor, path);
                    }
                }
            }
        }
    }

    /// The status bar's buttons and popups (D-146), and Go to Line.
    fn run_status(&mut self, tree: &mut WidgetTree) {
        use oxide_text::{Indent, LineEnding};
        use status::Button;
        let clicks: Vec<Button> = self.status_clicks.borrow_mut().drain(..).collect();
        let format = self
            .editors
            .active()
            .and_then(|d| tree.get_mut_quiet::<EditorView>(d.editor))
            .map(|e| e.buffer.format());
        for b in clicks {
            let Some(anchor) = tree
                .get_mut_quiet::<status::Segments>(self.status_right)
                .and_then(|s| s.button_rect(b))
            else {
                continue;
            };
            // A profile's choice (D-602), with or without a file.
            if let Button::Choice(i) = b {
                if let Some(c) = self.status_choices.get(i) {
                    let (rows, at) = (c.choices)(&self.settings);
                    let rows = rows.into_iter().map(|(v, l)| (l, v)).collect();
                    self.choice_open = Some(i);
                    self.choice_popup.show(tree, anchor, rows, at);
                }
                continue;
            }
            let Some(f) = format else { continue };
            match b {
                Button::Choice(_) => {}
                Button::Position => self.show_goto_line(tree),
                Button::LineEnding => {
                    let rows = vec![
                        ("LF - Unix and macOS (\\n)".to_string(), LineEnding::Lf),
                        ("CRLF - Windows (\\r\\n)".to_string(), LineEnding::CrLf),
                        ("CR - Classic Mac OS (\\r)".to_string(), LineEnding::Cr),
                    ];
                    let at = rows.iter().position(|(_, e)| *e == f.line_ending);
                    self.line_endings.show(tree, anchor, rows, at);
                }
                Button::Encoding => {
                    let rows: Vec<(String, oxide_text::Encoding)> = oxide_text::Encoding::ALL
                        .into_iter()
                        .map(|e| (e.label().to_string(), e))
                        .collect();
                    let at = rows.iter().position(|(_, e)| *e == f.encoding);
                    self.encodings.show(tree, anchor, rows, at);
                }
                Button::Indent => {
                    let mut rows: Vec<(String, Indent)> = [2, 4, 8]
                        .map(|width| Indent { tabs: false, width })
                        .into_iter()
                        .map(|i| (i.label(), i))
                        .collect();
                    rows.push((
                        "Tab".into(),
                        Indent {
                            tabs: true,
                            width: f.indent.width,
                        },
                    ));
                    let at = rows.iter().position(|(_, i)| *i == f.indent);
                    self.indents.show(tree, anchor, rows, at);
                }
            }
        }
        let change =
            |tree: &mut WidgetTree, wb: &Self, edit: &dyn Fn(&mut oxide_text::FileFormat)| {
                if let Some(e) = wb
                    .editors
                    .active()
                    .and_then(|d| tree.get_mut_quiet::<EditorView>(d.editor))
                {
                    let mut f = e.buffer.format();
                    edit(&mut f);
                    e.buffer.set_format(f);
                }
            };
        if let Some(e) = self.line_endings.chosen(tree) {
            change(tree, self, &|f| f.line_ending = e);
        }
        if let Some(e) = self.encodings.chosen(tree) {
            change(tree, self, &|f| f.encoding = e);
        }
        if let Some(i) = self.indents.chosen(tree) {
            change(tree, self, &|f| f.indent = i);
        }
        if let Some(v) = self.choice_popup.chosen(tree)
            && let Some(c) = self
                .choice_open
                .and_then(|i| self.status_choices.get(i))
                .cloned()
        {
            (c.choose)(&mut self.settings, &v);
            self.apply_settings(tree);
        }
        if let Some((line, col)) = self.goto_line.take(tree)
            && let Some(d) = self.editors.active()
        {
            let editor = d.editor;
            // Back returns here, as after any navigation.
            let here = self.here(tree);
            self.nav.leaving(here);
            if let Some(e) = tree.get_mut::<EditorView>(editor) {
                let line = line.min(e.buffer.line_count().saturating_sub(1));
                e.go_to(line as u32, col as u32);
            }
            tree.set_focus(Some(editor));
        }
    }

    /// Git (D-152): results from the reader, each open file's change
    /// markers, status colours, clicks on markers and their popups.
    fn run_git(&mut self, tree: &mut WidgetTree) {
        for done in self.git.poll(self.waker.as_ref()) {
            match done {
                git::Done::Status(Ok(files), _) => {
                    // Fetch when the project opens, if asked (D-160).
                    if !self.fetched_on_start {
                        self.fetched_on_start = true;
                        if self.settings.bool("git.fetch_on_start") {
                            self.git.run("Fetch", oxide_git::cli::fetch);
                        }
                    }
                    self.apply_git_colors(tree);
                    self.commit.set_status(tree, &files);
                    // The Git window's branches (D-428).
                    self.git_log
                        .set_branches(tree, &self.git.branches, &self.branch_memory);
                    // Commits and branch switches change the log too.
                    if self.git_log.built() {
                        self.git.log();
                    }
                }
                git::Done::Log(Ok((commits, refs))) => {
                    let head = self.git.branches.current.clone();
                    self.git_log.set_log(tree, commits, refs, head);
                }
                git::Done::Log(Err(e)) => self.notice = Some(format!("Git log: {e}")),
                git::Done::LogQuery(q, found) => match found {
                    Ok(commits) => self.git_log.set_found(tree, &q, commits),
                    Err(e) => self.notice = Some(format!("Git log: {e}")),
                },
                git::Done::CommitFiles(id, files) => self.git_log.set_details(tree, &id, files),
                git::Done::Worktrees(l) => self.git_log.set_worktrees(tree, l),
                // Blame worked out at the old HEAD is out of date: the hints'
                // authors ask again (D-488).
                git::Done::HeadMoved => self.code_vision.head_moved(),
                git::Done::Blame { path, result } => match result {
                    Ok(b) => {
                        self.blames.insert(path.clone(), b);
                        self.blame_gen += 1;
                        let editors: Vec<WidgetId> = self
                            .annotate
                            .iter()
                            .filter(|(_, p)| **p == path)
                            .map(|(e, _)| *e)
                            .collect();
                        for e in editors {
                            self.apply_annotations(tree, e);
                        }
                    }
                    Err(e) => {
                        self.notice = Some(format!("Can't annotate: {e}"));
                        self.annotate.retain(|_, p| *p != path);
                    }
                },
                git::Done::Pair {
                    path,
                    new_rev,
                    old,
                    new,
                } => {
                    let short = &new_rev[..new_rev.len().min(8)];
                    self.open_diff_texts(
                        tree,
                        &path,
                        old,
                        new,
                        "Before",
                        &format!("Commit {short}"),
                    );
                }
                git::Done::Status(Err(e), _) => self.notice = Some(format!("Git: {e}")),
                git::Done::Diff {
                    editor,
                    version,
                    hunks,
                } => {
                    if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                        && e.buffer.version() == version
                    {
                        let rects =
                            e.set_change_markers(hunks.iter().map(|h| h.marker.clone()).collect());
                        for r in rects {
                            tree.invalidate(r);
                        }
                        self.git.hunks.insert(editor, hunks);
                        if self.annotate.contains_key(&editor) {
                            self.apply_annotations(tree, editor);
                        }
                    }
                }
                git::Done::Checkout { req, result } => self.checkout_done(tree, req, result),
                git::Done::List { kind, result } => self.list_done(tree, kind, result),
                git::Done::Deleted { name, result } => {
                    self.notice = Some(match result {
                        Ok((true, _)) => {
                            format!("Deleted branch {name}: unmerged commits were discarded")
                        }
                        Ok((false, _)) => format!("Deleted branch {name}"),
                        Err(e) => format!("Delete {name} failed: {}", first_line(&e)),
                    });
                    self.git.refresh();
                }
                git::Done::Merge { path, conflict } => match conflict {
                    Ok(oxide_git::merge::Conflict::Text(sides)) => {
                        self.open_merge(tree, path, sides)
                    }
                    Ok(other) => self.ask_resolution(tree, path, &other),
                    Err(e) => {
                        self.notice = Some(format!(
                            "Can't merge {}: {}",
                            path.display(),
                            e.lines().next().unwrap_or("")
                        ));
                    }
                },
                git::Done::Text { path, rev, text } => {
                    if let Some(i) = self
                        .diff_wanted
                        .iter()
                        .position(|(p, r, _)| *p == path && *r == rev)
                    {
                        let (_, _, title) = self.diff_wanted.remove(i);
                        self.open_diff(tree, &path, text.unwrap_or_default(), &title);
                    }
                }
                git::Done::Op(title, result) => {
                    if title.starts_with("Commit") && result.is_ok() {
                        self.commit.committed(tree);
                    }
                    // The Worktrees page's list after its own operations.
                    if title.ends_with("Worktree") {
                        self.git.worktrees();
                    }
                    self.notice = Some(match result {
                        Ok(out) => {
                            let last = out.lines().last().unwrap_or("").trim().to_string();
                            if last.is_empty() {
                                format!("{title}: done")
                            } else {
                                format!("{title}: {last}")
                            }
                        }
                        Err(e) => format!(
                            "{title} failed: {}",
                            e.lines()
                                .find(|l| !l.trim().is_empty())
                                .unwrap_or("")
                                .trim()
                        ),
                    });
                }
            }
        }
        // Without a repository the Git windows offer to create one; one
        // created (here or in a terminal) switches them on (D-158).
        let has = self.git.repo.is_some();
        self.commit.set_repository(tree, has);
        self.git_log.set_repository(tree, has);
        self.run_commit(tree);
        // The Log asks once it's built (the window opened).
        if self.git_log.built() && !self.log_asked {
            self.log_asked = true;
            self.git.log();
        }
        for r in self.git_log.take() {
            match r {
                log::Request::Select(id) => self.git.commit_files(&id),
                log::Request::Init => self.git.init(),
                log::Request::Query(q) => self.git.log_query(q),
                log::Request::Refresh => self.git.log(),
                log::Request::Branch(o) => {
                    self.branch_outcome(tree, o);
                    self.git_log
                        .set_branches(tree, &self.git.branches, &self.branch_memory);
                }
                log::Request::Worktree(w) => self.run_worktree_request(tree, w),
                log::Request::Diff {
                    commit,
                    parent,
                    path,
                } => self.git.pair(&path, parent, &commit),
            }
        }
        // Open diffs: re-diff after edits, keep their sides level; forget
        // closed ones.
        let open: Vec<WidgetId> = self.all_docs().into_iter().map(|(e, _)| e).collect();
        self.diffs.retain(|d| open.contains(&d.container));
        self.merges.retain(|m| open.contains(&m.container));
        self.git.retain(&open);
        for d in &mut self.diffs {
            d.sync(tree);
        }
        self.git_log.sync(tree);
        self.run_resolution(tree);
        let mut applied = Vec::new();
        for m in &mut self.merges {
            if let Some(e) = m.sync(tree) {
                applied.push((m.container, e));
            }
        }
        for (container, merge::MergeEffect::Apply { path, text }) in applied {
            self.apply_merge(tree, container, path, text);
        }
        if self.git.repo.is_none() {
            return;
        }
        self.annotate.retain(|e, _| open.contains(e));
        // A click on an annotation: its commit in the Log.
        for (editor, _) in self.annotate.clone() {
            let clicks = tree
                .get_mut_quiet::<EditorView>(editor)
                .map(|e| e.take_annotation_clicks())
                .unwrap_or_default();
            if let Some(&line) = clicks.last()
                && let Some(id) = self.blame_commit(tree, editor, line)
            {
                let tw = Action::new("toolwindow.git");
                self.show_tool_window(tree, &tw, false);
                self.git_log.select(tree, &id);
            }
        }
        // The branches popup and new branch prompt.
        if let Some(name) = self.branch_prompt.take_text(tree) {
            let name = name.trim().to_string();
            if !name.is_empty() {
                self.git.run(&format!("New branch {name}"), move |root| {
                    oxide_git::cli::new_branch(root, &name)
                });
            }
        }
        for (editor, path) in self.all_docs() {
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            if self.git_markers {
                let version = e.buffer.version();
                let rope = e.buffer.rope().clone();
                self.git.diff(editor, &path, version, &rope);
            }
            // A change marker clicked: its popup.
            let clicks = e.take_change_clicks();
            if let Some(&i) = clicks.last()
                && let Some(hunk) = self.git.hunks.get(&editor).and_then(|h| {
                    h.iter()
                        .find(|h| Some(&h.marker) == e.change_markers().get(i))
                        .cloned()
                })
            {
                let r = e.change_rect(&hunk.marker);
                let anchor = oxide_render::Rect::new(r.x + 8.0, r.y, 0.0, r.h.max(1.0));
                self.hunk_popup.show(tree, editor, hunk, anchor);
            }
        }
        if let Some((editor, hunk, action)) = self.hunk_popup.take(tree) {
            match action {
                git::HunkAction::Rollback => {
                    if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
                        let rope = e.buffer.rope().clone();
                        let at = |l: usize| rope.line_to_char(l.min(rope.len_lines()));
                        let range = at(hunk.marker.lines.start)..at(hunk.marker.lines.end);
                        let rects = e.apply_edits_keeping_caret(vec![(range, hunk.old_text)]);
                        for r in rects {
                            tree.invalidate(r);
                        }
                    }
                }
                git::HunkAction::ShowDiff => {
                    if let Some(path) = self.path_of(editor) {
                        self.show_diff(tree, &path);
                    }
                }
            }
        }
    }

    /// Show Diff (D-153): `path` against `HEAD`, in a tab, once its text
    /// at `HEAD` arrives.
    pub fn show_diff(&mut self, tree: &mut WidgetTree, path: &Path) {
        let _ = tree;
        if self.git.repo.is_none() {
            self.notice = Some("Not in a Git repository".into());
            return;
        }
        self.diff_wanted
            .push((path.to_path_buf(), None, "HEAD (Read-only)".into()));
        self.git.text(path, None);
    }

    /// Resolve a conflicted file in the merge view (D-308): its versions
    /// are read off the UI thread, then the tab opens (or the open one
    /// comes forward).
    pub fn show_merge(&mut self, tree: &mut WidgetTree, path: &Path) {
        if let Some(m) = self.merges.iter().find(|m| m.path == path) {
            let c = m.container;
            self.select_tab(tree, c);
            return;
        }
        self.git.merge_sides(path);
    }

    /// A conflict with no lines to merge (D-310): one side deleted the
    /// file the other changed, or it's binary. Ask which to keep.
    fn ask_resolution(
        &mut self,
        tree: &mut WidgetTree,
        path: PathBuf,
        conflict: &oxide_git::merge::Conflict,
    ) {
        use oxide_git::merge::{Conflict, Resolution as R};
        if self.resolution.is_some() {
            return;
        }
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let (message, buttons, how): (String, [&str; 3], [Option<R>; 3]) = match conflict {
            Conflict::DeletedByUs { .. } => (
                format!("'{name}' was deleted on your branch and changed on theirs."),
                ["Keep Modified", "Delete", "Cancel"],
                [Some(R::Theirs), Some(R::Delete), None],
            ),
            Conflict::DeletedByThem { .. } => (
                format!("'{name}' was changed on your branch and deleted on theirs."),
                ["Keep Modified", "Delete", "Cancel"],
                [Some(R::Ours), Some(R::Delete), None],
            ),
            _ => (
                format!("'{name}' is binary: its lines can't be merged."),
                ["Accept Yours", "Accept Theirs", "Cancel"],
                [Some(R::Ours), Some(R::Theirs), None],
            ),
        };
        let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
            tree,
            "Resolve Conflict",
            &[&message],
            &buttons,
            0,
            2,
        );
        self.resolution = Some(Resolution {
            path,
            overlay,
            choice,
            how,
        });
    }

    /// The resolution dialog answered: settle the file (off the UI
    /// thread).
    fn run_resolution(&mut self, tree: &mut WidgetTree) {
        let Some(r) = &self.resolution else { return };
        let Some(c) = r.choice.take() else { return };
        let r = self.resolution.take().unwrap();
        tree.close_overlay(r.overlay);
        if let Some(Some(how)) = r.how.get(c).copied() {
            // What's open of it goes with it (kept: reloaded from disk).
            self.save_everything(tree);
            let path = r.path;
            self.git.run("Resolve Conflict", move |root| {
                oxide_git::merge::resolve(root, &path, how).map(|_| String::new())
            });
        }
        self.focus_editor(tree);
    }

    fn open_merge(&mut self, tree: &mut WidgetTree, path: PathBuf, sides: oxide_git::merge::Sides) {
        if self.merges.iter().any(|m| m.path == path) {
            return;
        }
        let rel = path
            .strip_prefix(&self.root_dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        let hl = &self.highlighter_for;
        let p = path.clone();
        let tab = merge::MergeTab::new(tree, path.clone(), &rel, sides, &|| hl(&p));
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let title = path.with_file_name(format!("Merge: {name}"));
        let container = tab.container;
        self.editors.add_widget(tree, &title, container);
        self.merges.push(tab);
    }

    /// A merge applied (D-308): the result written (into the open
    /// document, else the file), the file marked resolved, the tab closed.
    fn apply_merge(
        &mut self,
        tree: &mut WidgetTree,
        container: WidgetId,
        path: PathBuf,
        text: String,
    ) {
        let open = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| *p == path)
            .map(|(e, _)| e);
        if let Some(e) = open
            && let Some(v) = tree.get_mut::<EditorView>(e)
        {
            let len = v.buffer.len_chars();
            v.buffer.apply_edits(vec![(0..len, text.clone())], 0);
        }
        self.save_everything(tree);
        if open.is_none()
            && let Err(e) = std::fs::write(&path, &text)
        {
            self.notice = Some(format!("Can't write {}: {e}", path.display()));
            return;
        }
        self.git.run("Resolve Conflict", move |root| {
            oxide_git::merge::mark_resolved(root, &path).map(|_| String::new())
        });
        self.close_tab(tree, container);
        self.merges.retain(|m| m.container != container);
    }

    /// A diff tab: `old` (titled `old_title`) against the document at
    /// `path`, opened if it isn't.
    fn open_diff(&mut self, tree: &mut WidgetTree, path: &Path, old: String, old_title: &str) {
        let primary = match self.primaries.get(path).copied() {
            Some(e) => e,
            None => {
                if let Err(e) = self.open(tree, path) {
                    self.notice = Some(format!("Can't open {}: {e}", path.display()));
                    return;
                }
                match self.primaries.get(path).copied().or_else(|| {
                    self.all_docs()
                        .into_iter()
                        .find(|(_, p)| p == path)
                        .map(|(e, _)| e)
                }) {
                    Some(e) => e,
                    None => return,
                }
            }
        };
        let highlight = (self.highlighter_for)(path);
        let Some(view) = tree
            .get_mut_quiet::<EditorView>(primary)
            .map(|e| e.share((self.highlighter_for)(path)))
        else {
            return;
        };
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_string();
        let rel = path
            .strip_prefix(&self.root_dir)
            .unwrap_or(path)
            .display()
            .to_string();
        let mut tab =
            diff::DiffTab::new(tree, old, old_title, view, "Your version", &rel, highlight);
        // The old side's colours from a parse on a worker, rows styled as
        // they're drawn (D-299): parsing it here took 118 ms for 4,800
        // lines, on the UI thread.
        tab.set_parser(self.diff_parser(&ext));
        tab.parse(tree, tab.left());
        let title = path.with_file_name(format!("Diff: {name}"));
        let container = tab.container;
        self.editors.add_widget(tree, &title, container);
        self.diffs.push(tab);
    }

    /// The Commit window's requests (D-154).
    fn run_commit(&mut self, tree: &mut WidgetTree) {
        for r in self.commit.take(tree) {
            match r {
                commit::Request::Refresh => self.git.refresh(),
                commit::Request::Init => self.git.init(),
                // A conflicted file opens in the merge view (D-308).
                commit::Request::Diff(p)
                    if self.git.status.get(&p) == Some(&oxide_git::StatusKind::Conflicted) =>
                {
                    self.show_merge(tree, &p);
                }
                commit::Request::Diff(p) => self.show_diff(tree, &p),
                commit::Request::Rollback => {
                    let files = self.commit.for_rollback(tree);
                    if files.is_empty() {
                        self.notice = Some("Nothing to roll back".into());
                        continue;
                    }
                    // Editors keep unsaved edits; save them first so the
                    // rollback isn't undone by an autosave.
                    self.save_everything(tree);
                    self.git.run("Rollback", move |root| {
                        oxide_git::cli::rollback(root, &files).map(|_| String::new())
                    });
                }
                commit::Request::Amend(on) => {
                    let empty = self
                        .commit
                        .commit_input(tree)
                        .is_some_and(|(_, m, _)| m.trim().is_empty());
                    if on
                        && empty
                        && let Some(last) = self
                            .git
                            .repo
                            .as_ref()
                            .and_then(|r| r.log(1, false).ok())
                            .and_then(|l| l.into_iter().next())
                    {
                        self.commit.set_message(tree, &last.message);
                    }
                }
                commit::Request::Commit { push } => {
                    let Some((files, message, amend)) = self.commit.commit_input(tree) else {
                        continue;
                    };
                    if message.trim().is_empty() {
                        self.notice = Some("Commit message is empty".into());
                        continue;
                    }
                    if files.is_empty() && !amend {
                        self.notice = Some("No files selected to commit".into());
                        continue;
                    }
                    // What's committed is what's on disk: save first.
                    self.save_everything(tree);
                    let title = if push { "Commit and Push" } else { "Commit" };
                    let signoff = self.settings.bool("git.signoff");
                    self.git.run(title, move |root| {
                        let out = oxide_git::cli::commit(root, &files, &message, amend, signoff)?;
                        if push {
                            oxide_git::cli::push(root)
                        } else {
                            Ok(out.lines().next().unwrap_or("").to_string())
                        }
                    });
                }
            }
        }
    }

    /// Save every modified document, in every group.
    fn save_everything(&mut self, tree: &mut WidgetTree) {
        self.editors.save_all(tree);
        for g in &mut self.other_groups {
            g.save_all(tree);
        }
    }

    /// Parses a diff's texts (its fixed sides, its unified view) as files
    /// with extension `ext`, on workers (D-299).
    fn diff_parser(&self, ext: &str) -> diff::Parser {
        let (syntax, ext, waker) = (self.syntax.parser(), ext.to_string(), self.waker.clone());
        Box::new(move |rope| {
            let waker = waker.clone()?;
            syntax(&ext, rope, Box::new(move || waker.wake()))
        })
    }

    /// A diff tab of two fixed texts of `path` (a commit's change), both
    /// read-only.
    fn open_diff_texts(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        old: String,
        new: String,
        old_title: &str,
        new_title: &str,
    ) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_string();
        let mut right = EditorView::new(&new, None, (self.highlighter_for)(path));
        right.buffer.set_read_only(true);
        let rel = path
            .strip_prefix(&self.root_dir)
            .unwrap_or(path)
            .display()
            .to_string();
        let mut tab = diff::DiffTab::new(
            tree,
            old,
            old_title,
            right,
            new_title,
            &rel,
            (self.highlighter_for)(path),
        );
        // Both sides' colours from parses on workers (D-299).
        tab.set_parser(self.diff_parser(&ext));
        for pane in tab.panes() {
            tab.parse(tree, pane);
        }
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        // The file's name last, so the tab finds its icon; a comparison
        // of values (D-623) by its own name.
        let title = if self.diff_tab_as_path {
            path.to_path_buf()
        } else {
            path.with_file_name(format!("{new_title}: {name}"))
        };
        let container = tab.container;
        self.editors.add_widget(tree, &title, container);
        self.diffs.push(tab);
    }

    /// Annotate with Git Blame (D-156): toggle the active editor's.
    fn toggle_annotate(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.editors.active() else {
            return;
        };
        let (editor, path) = (d.editor, d.path.clone());
        self.toggle_annotate_of(tree, editor, path);
    }

    /// Blame on or off in `editor` (showing `path`), whichever group it's
    /// in (a hint's author clicked, D-484).
    fn toggle_annotate_of(&mut self, tree: &mut WidgetTree, editor: WidgetId, path: PathBuf) {
        if self.annotate.remove(&editor).is_some() {
            // The column slides closed (D-475).
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                && e.set_annotations(None)
            {
                let f = tree.frame(editor);
                tree.invalidate(f);
                tree.start_animation(editor);
            }
            return;
        }
        self.annotate.insert(editor, path.clone());
        if self.blames.contains_key(&path) {
            self.apply_annotations(tree, editor);
        }
        // Fresh blame each time: HEAD may have moved.
        self.git.blame(&path);
    }

    /// Blame on `editor`'s lines as they are now: through its hunks
    /// against `HEAD`, so changed lines show none.
    fn apply_annotations(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        let Some(path) = self.annotate.get(&editor) else {
            return;
        };
        let Some((lines, commits)) = self.blames.get(path) else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let hunks = self.git.hunks.get(&editor).cloned().unwrap_or_default();
        let labels: Vec<Option<String>> = git::head_lines(&hunks, e.buffer.line_count())
            .into_iter()
            .map(|h| {
                let c = &commits[*lines.get(h?)?];
                Some(git::blame_label(c))
            })
            .collect();
        if e.set_annotations(Some(labels)) {
            let f = tree.frame(editor);
            tree.invalidate(f);
            // It slides open (D-475).
            tree.start_animation(editor);
        }
    }

    /// The commit blamed for `line` in `editor`, if any.
    fn blame_commit(&self, tree: &mut WidgetTree, editor: WidgetId, line: usize) -> Option<String> {
        let path = self.annotate.get(&editor)?;
        let (lines, commits) = self.blames.get(path)?;
        let count = tree
            .get_mut_quiet::<EditorView>(editor)?
            .buffer
            .line_count();
        let hunks = self.git.hunks.get(&editor).cloned().unwrap_or_default();
        let head = git::head_lines(&hunks, count).get(line).copied()??;
        Some(commits[*lines.get(head)?].id.clone())
    }

    /// The branches popup (D-156): New Branch…, then local and remote
    /// branches; choosing one switches to it.
    fn show_branches(&mut self, tree: &mut WidgetTree, anchor: oxide_render::Rect) {
        // OpenIDEA's popup (D-318): a click while it's open closes it.
        if let Some(mut p) = self.branches_popup.take()
            && p.is_open(tree)
        {
            p.close(tree);
            return;
        }
        self.branches_popup = Some(branches::popup::BranchesPopup::open(
            tree,
            anchor,
            &self.branch_memory,
        ));
    }

    /// The title bar's gear (D-327): its menu under it, OpenIDEA's (with
    /// what OxIDE has), and what's chosen done.
    fn run_gear(&mut self, tree: &mut WidgetTree) {
        use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
        let open = self
            .gear_menu
            .as_ref()
            .is_some_and(|(o, _)| tree.contains(*o));
        let chosen = self.gear_menu.as_ref().and_then(|(_, c)| c.take());
        if let Some(c) = chosen {
            if let Some((o, _)) = self.gear_menu.take() {
                tree.close_overlay(o);
            }
            match c {
                gear::SETTINGS => self.settings_dialog.show(tree, &self.settings, true),
                gear::APPEARANCE | gear::CONFIGURE_KEYMAP => {
                    self.settings_dialog.show(tree, &self.settings, true);
                    let page = if c == gear::APPEARANCE {
                        "Appearance & Behavior/Appearance"
                    } else {
                        settings_dialog::KEYMAP_PAGE
                    };
                    self.settings_dialog.select_page(tree, page);
                }
                gear::FULL_SCREEN => {
                    if let Some(w) = tree.native_window() {
                        let on = w.fullscreen().is_none();
                        w.set_fullscreen(on.then_some(winit::window::Fullscreen::Borderless(None)));
                    }
                }
                c if c >= gear::THEME => {
                    if let Some(t) = themes::all().get(c - gear::THEME) {
                        self.settings.set(
                            "appearance.theme",
                            Some(serde_json::Value::from(t.name.clone())),
                            settings::Scope::Global,
                        );
                        self.save_settings();
                        self.run_settings(tree);
                    }
                }
                _ => {}
            }
        } else if !open {
            self.gear_menu = None;
        }
        let open = self.gear_menu.is_some();
        if tree
            .get_mut_quiet::<gear::Gear>(self.gear)
            .is_some_and(|g| g.open != open)
            && let Some(g) = tree.get_mut::<gear::Gear>(self.gear)
        {
            g.open = open;
        }
        let Some(r) = self.gear_clicked.take() else {
            return;
        };
        // A click while it's open closes it.
        if let Some((o, _)) = self.gear_menu.take() {
            tree.close_overlay(o);
            return;
        }
        let checked = || oxide_ui::icons::actions_checked();
        // Every theme, the one in use checked (D-339).
        let mut theme_rows: Vec<MenuEntry> = themes::all()
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let row = MenuRow::new(&t.name, gear::THEME + i);
                if t.name == self.theme_name {
                    row.icon(checked()).into()
                } else {
                    row.into()
                }
            })
            .collect();
        theme_rows.push(MenuEntry::Separator);
        theme_rows.push(MenuRow::new("Appearance…", gear::APPEARANCE).into());
        let entries = vec![
            MenuEntry::from(MenuRow::new("Settings…", gear::SETTINGS).keys("⌘,")),
            MenuEntry::Separator,
            MenuRow::submenu("Theme", theme_rows).into(),
            MenuRow::submenu(
                "Keymap",
                vec![
                    MenuRow::new("macOS", gear::KEYMAP_MACOS)
                        .icon(checked())
                        .into(),
                    MenuEntry::Separator,
                    MenuRow::new("Configure Keymap…", gear::CONFIGURE_KEYMAP).into(),
                ],
            )
            .into(),
            MenuRow::submenu(
                "View Mode",
                vec![
                    MenuRow::new("Full Screen", gear::FULL_SCREEN)
                        .keys("⌃⌘F")
                        .into(),
                ],
            )
            .into(),
        ];
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        // Under it, its right edge with the gear's (kept in the window).
        let o = ContextMenu::show(
            tree,
            entries,
            (r.x + r.w - 220.0, r.y + r.h + 4.0),
            chosen.clone(),
        );
        self.gear_menu = Some((o, chosen));
        if let Some(g) = tree.get_mut::<gear::Gear>(self.gear) {
            g.open = true;
        }
    }

    /// The Notifications tool window each frame (D-326): the status bar's
    /// new notice kept, the list redrawn, all read while it shows, the
    /// stripe button badged with the unread.
    fn run_notifications(&mut self, tree: &mut WidgetTree) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.notifications.observe(self.notice.as_deref(), now);
        let toggle = Action(format!("toolwindow.{}", notifications::ID).into());
        let (mut shown, mut button) = (false, None);
        for a in &self.areas {
            if let Some(i) = a.windows.iter().position(|w| w.0 == toggle) {
                shown = a.shown == Some(i);
                button = Some(a.windows[i].2);
            }
        }
        let unread = self.notifications.sync(tree, shown);
        if let Some(b) = button
            && tree
                .get_mut_quiet::<StripeButton>(b)
                .is_some_and(|x| x.set_badge(unread))
        {
            let f = tree.frame(b);
            tree.invalidate(f);
        }
    }

    /// The Branches popup each frame (D-318): what it asks, done.
    fn run_branches_popup(&mut self, tree: &mut WidgetTree) {
        let open = self
            .branches_popup
            .as_ref()
            .is_some_and(|p| p.is_open(tree));
        if tree
            .get_mut_quiet::<branch_widget::BranchWidget>(self.branch_widget)
            .is_some_and(|w| w.set_open(open))
        {
            let f = tree.frame(self.branch_widget);
            tree.invalidate(f);
        }
        let Some(p) = self.branches_popup.as_mut() else {
            return;
        };
        if !open {
            self.branches_popup = None;
            return;
        }
        let conflicts = self
            .git
            .status
            .values()
            .any(|k| *k == oxide_git::StatusKind::Conflicted);
        let branches = self.git.branches.clone();
        let outcomes = p.sync(tree, &branches, &mut self.branch_memory, conflicts);
        for o in outcomes {
            self.branch_outcome(tree, o);
        }
    }

    /// The Git window's Worktrees (D-428): refresh the list, make one (a
    /// branch's name asked first), remove one, open one in a window.
    fn run_worktree_request(&mut self, tree: &mut WidgetTree, r: git_worktrees::Request) {
        use git_worktrees::Request as W;
        match r {
            W::Refresh => self.git.worktrees(),
            W::New => {
                let f = tree.frame(self.editors.container);
                let at = oxide_render::Rect::new(f.x + f.w / 2.0 - 130.0, f.y + 8.0, 1.0, 1.0);
                self.file_prompt
                    .show_titled(tree, at, "New Worktree", "Branch name");
                self.file_prompt_for = Some(FilePrompt::NewWorktree);
            }
            W::Remove(path) => {
                let p = path.to_string_lossy().into_owned();
                self.git.run("Remove Worktree", move |root| {
                    oxide_git::cli::git(root, &["worktree", "remove", &p])
                });
            }
            W::Open(path) => self.open_project(&path),
        }
    }

    fn branch_outcome(&mut self, tree: &mut WidgetTree, o: branches::popup::Outcome) {
        use branches::dialogs::{NameDialog, NameKind};
        use branches::model::{Act, Op};
        use branches::popup::Outcome;
        use oxide_git::branch_ops as ops;
        let b = self.git.branches.clone();
        let cur = b.current.clone();
        let is_remote = |n: &str| b.refs.iter().any(|r| r.remote && r.name == n);
        match o {
            Outcome::Remember => {}
            Outcome::Fetch => {
                self.perform_action_without_cx(tree, &GIT_FETCH);
            }
            Outcome::Run(act) => match act {
                Act::UpdateProject => {
                    self.perform_action_without_cx(tree, &GIT_PULL);
                }
                Act::Commit => {
                    self.perform_action_without_cx(tree, &GIT_COMMIT);
                }
                Act::Push => {
                    self.perform_action_without_cx(tree, &GIT_PUSH);
                }
                Act::ResolveConflicts => {
                    self.perform_action_without_cx(tree, &GIT_RESOLVE);
                }
                Act::NewBranch => {
                    self.name_dialog = Some(NameDialog::show(
                        tree,
                        NameKind::New {
                            from: None,
                            remote: false,
                        },
                        &b,
                    ));
                }
                Act::CheckoutRevision => {
                    self.name_dialog = Some(NameDialog::show(tree, NameKind::Revision, &b));
                }
                Act::Continue(op) => {
                    let title = format!("Continue {}", op.word());
                    self.git.run(&title, move |root| ops::continue_op(root, op));
                }
                Act::SkipCommit => self.git.run("Skip Commit", ops::skip_commit),
                Act::Abort(op) => {
                    let title = format!("Abort {}", op.word());
                    self.git.run(&title, move |root| ops::abort_op(root, op));
                }
                Act::IncomingOutgoing => self.show_sync_commits(tree),
            },
            Outcome::Op(op) => match op {
                Op::Checkout { name, remote, tag } => {
                    self.save_everything(tree);
                    self.start_checkout(git::CheckoutReq {
                        name,
                        remote,
                        detach: tag,
                        smart: false,
                        force: false,
                        from: cur,
                    });
                }
                Op::NewBranchFrom(from) => {
                    let remote = is_remote(&from);
                    self.name_dialog = Some(NameDialog::show(
                        tree,
                        NameKind::New {
                            from: Some(from),
                            remote,
                        },
                        &b,
                    ));
                }
                Op::CheckoutAndRebase { name, remote } => {
                    let Some(onto) = cur else { return };
                    self.save_everything(tree);
                    self.branch_memory.push_recent(&onto);
                    self.branch_memory.push_recent(ops::local_name(&name));
                    self.git.run(
                        &format!("Checkout {name} and rebase onto {onto}"),
                        move |root| ops::checkout_and_rebase(root, &name, remote, &onto),
                    );
                }
                Op::RebaseOnto(onto) => {
                    let remote = is_remote(&onto);
                    self.save_everything(tree);
                    let c = cur.unwrap_or_else(|| "HEAD".into());
                    self.git
                        .run(&format!("Rebase {c} onto {onto}"), move |root| {
                            ops::rebase_onto(root, &onto, remote)
                        });
                }
                Op::Merge(from) => {
                    let remote = is_remote(&from);
                    self.save_everything(tree);
                    let c = cur.unwrap_or_else(|| "HEAD".into());
                    self.git
                        .run(&format!("Merge {from} into {c}"), move |root| {
                            ops::merge(root, &from, remote)
                        });
                }
                Op::Pull { name, rebase } => {
                    self.save_everything(tree);
                    let c = cur.unwrap_or_else(|| "HEAD".into());
                    self.git.run(&format!("{c} \u{2190} {name}"), move |root| {
                        ops::pull_from(root, &name, rebase)
                    });
                }
                Op::Update { current: true, .. } => {
                    self.perform_action_without_cx(tree, &GIT_PULL);
                }
                Op::Update { name, .. } => {
                    self.git.run(&format!("Update {name}"), move |root| {
                        ops::update_branch(root, &name)
                    });
                }
                Op::Push(name) if cur.as_deref() == Some(name.as_str()) => {
                    self.perform_action_without_cx(tree, &GIT_PUSH);
                }
                Op::Push(name) => {
                    let remote = branches::model::remotes(&b)
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| "origin".into());
                    self.git.run(&format!("Push {name}"), move |root| {
                        ops::push_branch(root, &name, &remote)
                    });
                }
                Op::Rename(from) => {
                    let upstream = b
                        .refs
                        .iter()
                        .any(|r| !r.remote && r.name == from && r.upstream.is_some());
                    self.name_dialog = Some(NameDialog::show(
                        tree,
                        NameKind::Rename { from, upstream },
                        &b,
                    ));
                }
                Op::Favorite { name } => self.branch_memory.toggle_favorite(&name, &b),
                Op::Delete {
                    name,
                    remote: false,
                } => {
                    self.git.spawn(move |root| {
                        let result = ops::delete(root, &name);
                        git::Done::Deleted { name, result }
                    });
                }
                Op::Delete { name, remote: true } => {
                    let local = ops::local_name(&name).to_string();
                    self.ask_branch(
                        tree,
                        "Delete Remote Branch",
                        &format!(
                            "Delete branch '{local}' on the remote? The remote-tracking branch '{name}' is removed as well."
                        ),
                        &["Delete", "Cancel"],
                        vec![BranchAnswer::DeleteRemote(name), BranchAnswer::Nothing],
                    );
                }
                Op::PushTag { tag, remote } => {
                    self.git
                        .run(&format!("Push {tag} to {remote}"), move |root| {
                            ops::push_tag(root, &tag, &remote)
                        });
                }
                Op::DeleteTag(tag) => {
                    self.git.run(&format!("Delete tag {tag}"), move |root| {
                        ops::delete_tag(root, &tag)
                    });
                }
                Op::ShowHistory(name) => {
                    self.git_log.show_branch(tree, &name);
                    self.show_tool_window(
                        tree,
                        &Action(String::from("toolwindow.git").into()),
                        false,
                    );
                }
                Op::Compare(name) => self.compare_branch(tree, &name),
                Op::DiffWorkingTree(name) => {
                    self.git.spawn(move |root| {
                        let commit = oxide_git::cli::git(
                            root,
                            &["rev-parse", &format!("{name}^{{commit}}")],
                        )
                        .map(|c| c.trim().to_string());
                        let result = commit.clone().and_then(|_| {
                            oxide_git::cli::diff_files(root, &name).map(|f| {
                                f.into_iter()
                                    .map(|(status, path)| branches::commits::Item::File {
                                        status,
                                        path,
                                    })
                                    .collect()
                            })
                        });
                        git::Done::List {
                            kind: git::ListKind::WorkingTree {
                                rev: name,
                                commit: commit.unwrap_or_default(),
                            },
                            result,
                        }
                    });
                }
            },
        }
    }

    /// Check out as asked, off the UI thread; what's in the way comes back
    /// as a question (`checkout_done`).
    fn start_checkout(&mut self, req: git::CheckoutReq) {
        self.git.spawn(move |root| {
            let ops = oxide_git::branch_ops::checkout;
            let result = if req.smart {
                oxide_git::branch_ops::smart_checkout(root, &req.name, req.remote, req.detach)
            } else {
                ops(root, &req.name, req.remote, req.detach, req.force)
            };
            git::Done::Checkout { req, result }
        });
    }

    fn checkout_done(
        &mut self,
        tree: &mut WidgetTree,
        req: git::CheckoutReq,
        result: Result<oxide_git::branch_ops::Checkout, String>,
    ) {
        use oxide_git::branch_ops::Checkout;
        match result {
            Ok(Checkout::Done) => {
                let to = if req.remote {
                    oxide_git::branch_ops::local_name(&req.name).to_string()
                } else {
                    req.name.clone()
                };
                if !req.detach {
                    if let Some(f) = &req.from {
                        self.branch_memory.push_recent(f);
                    }
                    self.branch_memory.push_recent(&to);
                }
                self.notice = Some(if req.detach {
                    format!("Checked out {} (detached HEAD)", req.name)
                } else {
                    format!("Checked out {to}")
                });
                self.git.refresh();
            }
            Ok(Checkout::WouldOverwrite(files)) => {
                let mut list: Vec<String> = files.iter().take(20).cloned().collect();
                if files.len() > 20 {
                    list.push("…".into());
                }
                let message = format!(
                    "Your local changes to the following files would be overwritten by checkout:\n{}\n\nSmart Checkout can stash the changes, checkout and unstash them after that.",
                    list.join("\n")
                );
                let smart = git::CheckoutReq {
                    smart: true,
                    ..req.clone()
                };
                let force = git::CheckoutReq { force: true, ..req };
                self.ask_branch(
                    tree,
                    "Git Checkout Problem",
                    &message,
                    &["Smart Checkout", "Force Checkout", "Don't Checkout"],
                    vec![
                        BranchAnswer::Checkout(smart),
                        BranchAnswer::Checkout(force),
                        BranchAnswer::Nothing,
                    ],
                );
            }
            Ok(Checkout::LocalAhead { local }) => {
                let message = format!(
                    "Local branch '{local}' has commits that do not exist in '{}'. Rebase '{local}' onto '{}', or drop local commits?",
                    req.name, req.name
                );
                self.ask_branch(
                    tree,
                    &format!("Checkout {}", req.name),
                    &message,
                    &["Rebase onto Remote", "Drop Local Commits", "Cancel"],
                    vec![
                        BranchAnswer::RebaseOntoRemote {
                            local,
                            remote: req.name.clone(),
                        },
                        BranchAnswer::DropLocal {
                            remote: req.name.clone(),
                        },
                        BranchAnswer::Nothing,
                    ],
                );
            }
            Ok(Checkout::TracksOther { .. }) => {
                let b = self.git.branches.clone();
                self.name_dialog = Some(branches::dialogs::NameDialog::show(
                    tree,
                    branches::dialogs::NameKind::New {
                        from: Some(req.name),
                        remote: true,
                    },
                    &b,
                ));
            }
            Err(e) => {
                self.notice = Some(format!("Checkout {} failed: {}", req.name, first_line(&e)));
            }
        }
    }

    /// A question from the Branches popup's operations: `answers` by
    /// button.
    fn ask_branch(
        &mut self,
        tree: &mut WidgetTree,
        title: &str,
        message: &str,
        buttons: &[&str],
        answers: Vec<BranchAnswer>,
    ) {
        if let Some((o, ..)) = self.branch_ask.take() {
            tree.close_overlay(o);
        }
        let lines: Vec<&str> = message.lines().collect();
        let cancel = buttons.len() - 1;
        let (overlay, choice) =
            oxide_ui::kit::widgets::Dialog::show(tree, title, &lines, buttons, 0, cancel);
        self.branch_ask = Some((overlay, choice, answers));
    }

    /// The Branches popup's dialogs each frame (D-319).
    fn run_branch_dialogs(&mut self, tree: &mut WidgetTree) {
        use branches::dialogs::NameKind;
        use oxide_git::branch_ops as ops;
        if let Some(d) = self.name_dialog.as_mut()
            && let Some(answer) = d.sync(tree)
        {
            self.name_dialog = None;
            if let Some(a) = answer {
                let name = a.name.clone();
                match a.kind {
                    NameKind::New { from, .. } => {
                        if a.checkout {
                            if let Some(c) = self.git.branches.current.clone() {
                                self.branch_memory.push_recent(&c);
                            }
                            self.branch_memory.push_recent(&name);
                        }
                        let from = from.unwrap_or_default();
                        let (checkout, overwrite) = (a.checkout, a.overwrite);
                        let title = if checkout {
                            format!("Created and checked out {name}")
                        } else {
                            format!("Created branch {name}")
                        };
                        self.git.run(&title, move |root| {
                            ops::new_branch(root, &name, &from, checkout, overwrite)
                        });
                    }
                    NameKind::Rename { from, .. } => {
                        for r in &mut self.branch_memory.recent {
                            if *r == from {
                                r.clone_from(&name);
                            }
                        }
                        let unset = a.unset_upstream;
                        self.git
                            .run(&format!("Renamed branch {from} to {name}"), move |root| {
                                ops::rename(root, &from, &name, unset)
                            });
                    }
                    NameKind::Revision => {
                        self.save_everything(tree);
                        self.start_checkout(git::CheckoutReq {
                            name,
                            remote: false,
                            detach: true,
                            smart: false,
                            force: false,
                            from: None,
                        });
                    }
                }
            }
        }
        if let Some((overlay, choice, _)) = &self.branch_ask
            && let Some(c) = choice.take()
        {
            let overlay = *overlay;
            let (_, _, answers) = self.branch_ask.take().unwrap();
            tree.close_overlay(overlay);
            match answers.get(c).cloned().unwrap_or(BranchAnswer::Nothing) {
                BranchAnswer::Nothing => {}
                BranchAnswer::Checkout(mut req) => {
                    req.from = self.git.branches.current.clone();
                    self.start_checkout(req);
                }
                BranchAnswer::DropLocal { remote } => {
                    let local = ops::local_name(&remote).to_string();
                    self.git.run(&format!("Checkout {remote}"), move |root| {
                        oxide_git::cli::git(root, &["switch", "-C", &local, "--track", &remote])
                    });
                }
                BranchAnswer::RebaseOntoRemote { local, remote } => {
                    self.git
                        .run(&format!("Rebase {local} onto {remote}"), move |root| {
                            oxide_git::cli::git(root, &["switch", &local])?;
                            ops::rebase_onto(root, &remote, true)
                        });
                }
                BranchAnswer::DeleteRemote(name) => {
                    self.git
                        .run(&format!("Delete remote branch {name}"), move |root| {
                            ops::delete_remote(root, &name)
                        });
                }
            }
        }
    }

    /// Compare with the current branch (D-320): the commits each has that
    /// the other hasn't, read off the UI thread.
    fn compare_branch(&mut self, _tree: &mut WidgetTree, name: &str) {
        let current = self
            .git
            .branches
            .current
            .clone()
            .unwrap_or_else(|| "HEAD".into());
        let name = name.to_string();
        self.git.spawn(move |root| {
            let get = |range: String| oxide_git::cli::log_range(root, &range, 2000);
            let result = get(format!("HEAD..{name}")).and_then(|ins| {
                let outs = get(format!("{name}..HEAD"))?;
                use branches::commits::Item;
                let mut items = vec![Item::Section {
                    incoming: Some(true),
                    title: format!("In {name}, not in {current}"),
                    count: ins.len(),
                }];
                items.extend(ins.into_iter().map(Item::Commit));
                items.push(Item::Section {
                    incoming: Some(false),
                    title: format!("In {current}, not in {name}"),
                    count: outs.len(),
                });
                items.extend(outs.into_iter().map(Item::Commit));
                Ok(items)
            });
            git::Done::List {
                kind: git::ListKind::Compare {
                    name,
                    current: current.clone(),
                },
                result,
            }
        });
    }

    /// Incoming and outgoing commits (D-320, OpenIDEA's Sync Commits): the
    /// current branch against its upstream, read off the UI thread.
    fn show_sync_commits(&mut self, tree: &mut WidgetTree) {
        let b = self.git.branches.clone();
        let Some(c) = b.current_ref().cloned() else {
            self.notice = Some("Not on a branch".into());
            return;
        };
        let Some(up) = c.upstream.clone() else {
            self.list_done(
                tree,
                git::ListKind::Sync {
                    upstream: String::new(),
                },
                Ok(Vec::new()),
            );
            return;
        };
        let name = c.name.clone();
        self.git.spawn(move |root| {
            use branches::commits::Item;
            let get = |range: String| oxide_git::cli::log_range(root, &range, 2000);
            let result = get(format!("{name}..{up}")).and_then(|ins| {
                let outs = get(format!("{up}..{name}"))?;
                let both = !ins.is_empty() && !outs.is_empty();
                let mut items = Vec::new();
                for (incoming, list) in [(true, ins), (false, outs)] {
                    if list.is_empty() {
                        continue;
                    }
                    if both {
                        items.push(Item::Section {
                            incoming: Some(incoming),
                            title: if incoming {
                                "Incoming commits"
                            } else {
                                "Outgoing commits"
                            }
                            .into(),
                            count: list.len(),
                        });
                    }
                    items.extend(list.into_iter().map(Item::Commit));
                }
                Ok(items)
            });
            git::Done::List {
                kind: git::ListKind::Sync { upstream: up },
                result,
            }
        });
    }

    /// A list arrived: the commits popup under the branch widget.
    fn list_done(
        &mut self,
        tree: &mut WidgetTree,
        kind: git::ListKind,
        result: Result<Vec<branches::commits::Item>, String>,
    ) {
        use branches::commits::{CommitsPopup, Item};
        let items = match result {
            Ok(i) => i,
            Err(e) => {
                self.notice = Some(first_line(&e).to_string());
                return;
            }
        };
        if let Some((p, _)) = self.commits_popup.take() {
            tree.close_overlay(p.overlay);
        }
        let (title, empty, width, footer) = match &kind {
            git::ListKind::Sync { upstream } => {
                let ins = items.iter().any(|i| {
                    matches!(
                        i,
                        Item::Section {
                            incoming: Some(true),
                            ..
                        }
                    )
                });
                let outs = items.iter().any(|i| {
                    matches!(
                        i,
                        Item::Section {
                            incoming: Some(false),
                            ..
                        }
                    )
                });
                let b = &self.git.branches;
                let (behind, ahead) = b.current_ref().map_or((0, 0), |r| (r.behind, r.ahead));
                let title = match (ins || behind > 0, outs || ahead > 0) {
                    (true, false) => "Incoming commits",
                    (false, true) => "Outgoing commits",
                    _ => "Incoming and outgoing commits",
                };
                let empty = if upstream.is_empty() {
                    "This branch has no upstream. Push it to compare with a remote branch."
                        .to_string()
                } else {
                    format!("Up to date with {upstream}")
                };
                (title.to_string(), empty, 560.0, Some("Open in Git Log"))
            }
            git::ListKind::Compare { name, current } => (
                format!("Compare {current} with {name}"),
                "No commits".to_string(),
                640.0,
                Some("Open in Git Log"),
            ),
            git::ListKind::WorkingTree { rev, .. } => (
                format!("Difference between {rev} and the working tree"),
                "No differences".to_string(),
                560.0,
                None,
            ),
        };
        let f = tree.frame(self.branch_widget);
        let anchor = oxide_render::Rect::new(f.x, f.y, f.w.max(1.0), f.h);
        let p = CommitsPopup::open(tree, anchor, width, &title, items, &empty, footer);
        self.commits_popup = Some((p, kind));
    }

    /// The commits popup each frame: a commit chosen shows in the Git
    /// window; a file, its diff against the ref.
    fn run_commits_popup(&mut self, tree: &mut WidgetTree) {
        use branches::commits::{Item, Outcome};
        let Some((p, _)) = self.commits_popup.as_mut() else {
            return;
        };
        let out = p.sync(tree);
        let open = p.is_open(tree);
        let chosen = match out {
            Some(Outcome::Chosen(i)) | Some(Outcome::Footer(Some(i))) => p.item(i),
            _ => None,
        };
        let kind = self.commits_popup.as_ref().map(|(_, k)| k.clone());
        if !open {
            self.commits_popup = None;
        }
        match (chosen, kind) {
            (Some(Item::Commit(c)), _) => {
                self.git_log.select(tree, &c.id);
                self.show_tool_window(tree, &Action(String::from("toolwindow.git").into()), false);
            }
            (Some(Item::File { path, .. }), Some(git::ListKind::WorkingTree { rev, commit })) => {
                let path = self
                    .git
                    .repo
                    .as_ref()
                    .map_or_else(|| std::path::PathBuf::from(&path), |r| r.root().join(&path));
                self.diff_wanted.push((
                    path.clone(),
                    Some(commit.clone()),
                    format!("{rev} (Read-only)"),
                ));
                self.git.text(&path, Some(commit));
            }
            _ => {}
        }
    }

    /// Status colours on the Project tree's names and the editor tabs.
    fn apply_git_colors(&mut self, tree: &mut WidgetTree) {
        let on = self.git_colors;
        *self.editors.colors.borrow_mut() = self
            .git
            .status
            .iter()
            .filter(|_| on)
            .map(|(p, k)| (p.clone(), git::status_color(*k).into()))
            .collect();
        let colors = if on {
            self.git.tree_colors(&self.root_dir)
        } else {
            Default::default()
        };
        let bodies: Vec<WidgetId> = self
            .areas
            .iter()
            .flat_map(|a| a.windows.iter().map(|w| w.1))
            .flat_map(|content| tree.children(content).to_vec())
            .collect();
        for body in bodies {
            if let Some(view) = tree.get_mut_quiet::<oxide_ui::tree::TreeView>(body)
                && view.tree.root == self.root_dir
                && view.set_colors(colors.clone())
            {
                let f = tree.frame(body);
                tree.invalidate(f);
            }
        }
    }

    /// Every editor shows the minimap, or none (D-147).
    fn sync_minimap(&mut self, tree: &mut WidgetTree) {
        // And the editor's other settings (D-160).
        let sticky = if self.settings.bool("editor.sticky_lines") {
            self.settings.int("editor.sticky_lines_max").max(0) as usize
        } else {
            0
        };
        let blink = self.settings.bool("editor.caret_blink");
        self.apply_font_zoom();
        let look = self.look.clone();
        let (font, line) = look.size(self.font_zoom.get());
        let zoom = self.font_zoom.clone();
        let apply = move |e: &mut EditorView| {
            e.set_font_zoom(zoom.clone());
            e.set_typeface(&look.family, look.ligatures) | e.set_visuals(look.visuals.clone())
        };
        let panes: Vec<WidgetId> = self
            .diffs
            .iter()
            .flat_map(|d| d.panes())
            .chain(self.merges.iter().flat_map(|m| m.panes()))
            .collect();
        for editor in panes {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                && (e.set_behaviour(0, blink) | e.set_font(font, line) | apply(e))
            {
                let f = tree.frame(editor);
                tree.invalidate(f);
            }
        }
        for (editor, _) in self.all_docs() {
            if tree
                .get_mut_quiet::<EditorView>(editor)
                .is_some_and(|e| e.minimap() != self.minimap)
                && let Some(e) = tree.get_mut::<EditorView>(editor)
            {
                e.set_minimap(self.minimap);
            }
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                && (e.set_behaviour(sticky, blink) | e.set_font(font, line) | apply(e))
            {
                let f = tree.frame(editor);
                tree.invalidate(f);
            }
        }
    }

    /// The font zoom changed (⌘-wheel, pinch, the zoom actions; D-589):
    /// kept within the sizes zooming reaches, and the size shown in the
    /// status bar.
    fn apply_font_zoom(&mut self) {
        let z = self.font_zoom.get();
        if z == self.zoom_applied {
            return;
        }
        let lo = ZOOM_SIZES.0 - self.look.size;
        let hi = ZOOM_SIZES.1 - self.look.size;
        let z = z.clamp(lo, hi);
        self.font_zoom.set(z);
        let (size, _) = self.look.size(z);
        if size != self.look.size(self.zoom_applied).0 {
            self.notice = Some(if z.round() == 0.0 {
                format!("Editor font size: {size} pt")
            } else {
                format!(
                    "Editor font size: {size} pt (View ▸ Reset Font Size for {} pt)",
                    self.look.size
                )
            });
        }
        self.zoom_applied = z;
    }

    /// Method separators (D-589): each editor's functions' lines, from its
    /// syntax tree, worked out again when a parse lands or the documents
    /// change; none with the setting off.
    fn sync_method_separators(&mut self, tree: &mut WidgetTree) {
        let docs = self.all_docs();
        let key = (self.syntax.parses, docs.len());
        if self.separators_seen == Some(key) {
            return;
        }
        self.separators_seen = Some(key);
        for (editor, _) in docs {
            let lines = match tree.get_mut_quiet::<EditorView>(editor) {
                Some(e) if self.look.separators => {
                    let rope = e.buffer.rope().clone();
                    self.syntax.method_head_lines(editor, &rope)
                }
                _ => Vec::new(),
            };
            if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                && e.set_separators(lines)
            {
                let f = tree.frame(editor);
                tree.invalidate(f);
            }
        }
    }

    /// Go to Line:Column (⌘L) over the top of the active editor.
    fn show_goto_line(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.editors.active() else {
            return;
        };
        let editor = d.editor;
        let frame = tree.frame(editor);
        let hint = tree
            .get_mut_quiet::<EditorView>(editor)
            .map(|e| {
                let (l, c) = e.buffer.char_to_line_col(e.buffer.caret());
                format!("{}:{}", l + 1, c + 1)
            })
            .unwrap_or_default();
        let anchor =
            oxide_render::Rect::new(frame.x + (frame.w - 264.0) / 2.0, frame.y + 8.0, 0.0, 0.0);
        self.goto_line.show(tree, anchor, &hint);
    }

    /// Put the active editor's caret at the start of `line`, focused.
    fn go_to_line(&mut self, tree: &mut WidgetTree, line: usize) {
        if let Some(d) = self.editors.active() {
            let editor = d.editor;
            if let Some(e) = tree.get_mut::<EditorView>(editor) {
                e.go_to(line as u32, 0);
            }
            tree.set_focus(Some(editor));
        }
    }

    fn update_status(&mut self, tree: &mut WidgetTree) {
        // Left: a message if there is one, else the breadcrumbs (D-143).
        let mut position = None;
        let message = match self.editors.active() {
            Some(d) => match tree.get_mut_quiet::<EditorView>(d.editor) {
                Some(e) => {
                    let (l, c) = e.buffer.char_to_line_col(e.buffer.caret());
                    let ro = if e.buffer.read_only() {
                        "  ·  read-only"
                    } else {
                        ""
                    };
                    position = Some(format!("{}:{}{ro}", l + 1, c + 1));
                    e.status.clone().or_else(|| self.notice.clone())
                }
                None => None,
            },
            None => self.notice.clone(),
        };
        let crumbs = self.crumbs_now(tree);
        if let Some(b) = tree.get_mut_quiet::<breadcrumbs::Breadcrumbs>(self.crumbs)
            && b.crumbs() != crumbs.as_slice()
            && let Some(b) = tree.get_mut::<breadcrumbs::Breadcrumbs>(self.crumbs)
        {
            b.set_crumbs(crumbs);
        }
        let show_message = message.is_some();
        let hide_crumbs = show_message || !self.show_crumbs;
        if tree.is_hidden(self.crumbs) != hide_crumbs {
            tree.set_hidden(self.crumbs, hide_crumbs);
        }
        if tree.is_hidden(self.status_left) == show_message {
            tree.set_hidden(self.status_left, !show_message);
        }
        set_label(tree, self.status_left, message.unwrap_or_default());
        // IntelliJ's widgets: work and problems, then the file's position,
        // line separator, encoding and indent (D-146), then the profiles.
        use status::{Button, Segment};
        let mut segments: Vec<Segment> = Vec::new();
        segments.extend(
            self.tasks
                .iter()
                .filter_map(|(_, s)| s.clone())
                .chain(self.status_segments.iter().cloned())
                .map(Segment::text),
        );
        if let Some(d) = self.editors.active() {
            let n = Analysis::problems(tree, d.editor);
            if n > 0 {
                segments.push(Segment::text(format!(
                    "{n} problem{}",
                    if n == 1 { "" } else { "s" }
                )));
            }
            if let Some(p) = position {
                segments.push(Segment::button(p, Button::Position));
            }
            if let Some(f) = tree
                .get_mut_quiet::<EditorView>(d.editor)
                .map(|e| e.buffer.format())
            {
                segments.push(Segment::button(f.line_ending.label(), Button::LineEnding));
                segments.push(Segment::button(f.encoding_label(), Button::Encoding));
                segments.push(Segment::button(f.indent.label(), Button::Indent));
            }
        }
        // Profiles' choices (D-602): the target analysed for.
        for (i, c) in self.status_choices.iter().enumerate() {
            segments.push(Segment::button(
                (c.label)(&self.settings),
                Button::Choice(i),
            ));
        }
        // The Git branch is the title bar's (D-257); not here too (D-560).
        if tree
            .get_mut_quiet::<status::Segments>(self.status_right)
            .is_some_and(|s| s.segments() != segments.as_slice())
            && let Some(s) = tree.get_mut::<status::Segments>(self.status_right)
        {
            s.set_segments(segments);
            tree.set_needs_layout();
        }
        // Long-running work, RustRover's background tasks.
        let mut running = Vec::new();
        if self.search.indexing() {
            running.push(profile::TaskProgress {
                title: "Indexing project files".into(),
                detail: None,
                fraction: None,
            });
        }
        running.extend(self.analysis.tasks());
        // Git operations (push, pull, commit…) while they run (D-156).
        running.extend(self.git.running.iter().map(|t| profile::TaskProgress {
            title: format!("Git: {t}"),
            detail: None,
            fraction: None,
        }));
        running.extend(self.tasks.iter().filter_map(|(t, _)| t.progress()));
        // The trigram index while it builds (ADR 0012).
        if let Some((done, total)) = self.index.as_ref().and_then(|i| i.progress()) {
            running.push(profile::TaskProgress {
                title: "Indexing files".into(),
                detail: Some(format!("{done} of {total} files")),
                fraction: (total > 0).then(|| done as f32 / total as f32),
            });
        }
        self.background.sync(tree, running);
        if let Some(i) = self.services.sync(tree, self.analysis.servers())
            && let Some(w) = &self.waker
        {
            self.analysis.restart(i, w);
        }
    }
}

/// Set a label's text, marking it dirty only if it changed.
pub fn set_label(tree: &mut WidgetTree, id: WidgetId, text: String) {
    if tree
        .get_mut_quiet::<Label>(id)
        .is_some_and(|l| l.text() != text)
        && let Some(l) = tree.get_mut::<Label>(id)
    {
        l.set_text(text);
    }
}

impl Workbench {
    /// The workbench's own actions (no host context needed).
    /// Who lists, installs and removes plugins (Settings ▸ Plugins, D-381).
    pub fn set_plugin_manager(&mut self, m: Box<dyn plugins_page::PluginManager>) {
        self.plugin_manager = Some(m);
    }

    /// Diagram languages (D-384): their code blocks drawn in previews.
    pub fn set_diagrams(&mut self, diagrams: Vec<language::DiagramContribution>) {
        self.diagrams = (!diagrams.is_empty()).then(|| language::diagram_renderer(&diagrams));
    }

    /// Inspections and actions contributed as code (plugins', D-380).
    pub fn set_extensions(&mut self, e: extensions::Extensions) {
        self.extensions = std::sync::Arc::new(e);
    }

    /// Run a contributed action on the active file (D-380).
    fn run_extension_action(&mut self, tree: &mut WidgetTree, action: &Action) -> bool {
        let Some(a) = self.extensions.actions.iter().find(|a| a.action == *action) else {
            return false;
        };
        let Some(d) = self.editors.active() else {
            return true;
        };
        if !a.applies_to(&d.path) {
            return true;
        }
        let path = d.path.clone();
        let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) else {
            return true;
        };
        let rope = e.buffer.rope().clone();
        let sel = e
            .buffer
            .selections()
            .first()
            .copied()
            .unwrap_or(oxide_text::Selection::caret(0));
        let (a0, b0) = (sel.anchor.min(sel.head), sel.anchor.max(sel.head));
        let context = extensions::ActionContext {
            path,
            text: rope.to_string(),
            selection: rope.char_to_byte(a0)..rope.char_to_byte(b0),
        };
        let version = e.buffer.version();
        let wake = self.waker.clone();
        self.runner.run_action(a, context, version, move || {
            if let Some(w) = &wake {
                w.wake();
            }
        });
        true
    }

    /// Plugins' inspections on the active file, and what inspections and
    /// actions sent back (D-380). Each frame and on wakes: cheap when
    /// nothing changed (a version compared).
    fn run_extensions(&mut self, tree: &mut WidgetTree) {
        if self.extensions.inspections.is_empty() && self.extensions.actions.is_empty() {
            return;
        }
        if !self.extensions.inspections.is_empty()
            && let Some(d) = self.editors.active()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor)
        {
            let wake = self.waker.clone();
            let version = e.buffer.version();
            let due = self.runner.maybe_inspect(
                &self.extensions,
                &d.path,
                version,
                || e.buffer.text(),
                move || {
                    if let Some(w) = &wake {
                        w.wake();
                    }
                },
            );
            if let Some(due) = due {
                // Look again when typing has paused.
                let r = tree.frame(self.status_left);
                tree.invalidate_at(r, due);
            }
        }
        let inspected: Vec<_> = self
            .runner
            .inspected
            .lock()
            .map(|mut v| v.drain(..).collect())
            .unwrap_or_default();
        for (path, (version, found)) in inspected {
            let Some(d) = self.editors.docs.iter().find(|d| d.path == path) else {
                continue;
            };
            let id = d.editor;
            let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
                continue;
            };
            if e.buffer.version() != version {
                continue;
            }
            let rope = e.buffer.rope().clone();
            let pos = |byte: usize| {
                let (line, character) = e
                    .buffer
                    .utf16_position(rope.byte_to_char(byte.min(rope.len_bytes())));
                oxide_lsp::Position { line, character }
            };
            let diags: Vec<oxide_lsp::Diagnostic> = found
                .into_iter()
                .map(|(source, p)| oxide_lsp::Diagnostic {
                    range: oxide_lsp::Range {
                        start: pos(p.bytes.start),
                        end: pos(p.bytes.end),
                    },
                    severity: match p.severity {
                        extensions::Severity::Error => oxide_lsp::Severity::Error,
                        extensions::Severity::Warning => oxide_lsp::Severity::Warning,
                        // Shown as warnings until the editor and the
                        // Problems view have a weak style (D-380).
                        extensions::Severity::WeakWarning => oxide_lsp::Severity::Warning,
                    },
                    message: p.message,
                    code: None,
                    source: Some(source),
                    data: None,
                    unnecessary: false,
                    deprecated: false,
                    href: None,
                })
                .collect();
            self.analysis.set_inspected(tree, id, diags);
        }
        let acted: Vec<_> = self
            .runner
            .acted
            .lock()
            .map(|mut v| v.drain(..).collect())
            .unwrap_or_default();
        for (path, version, outcome) in acted {
            let outcome = match outcome {
                Ok(o) => o,
                Err(e) => {
                    self.notice = Some(format!("The plugin's action failed: {e}"));
                    continue;
                }
            };
            let editor = self
                .editors
                .docs
                .iter()
                .find(|d| d.path == path)
                .map(|d| d.editor);
            let Some(e) = editor.and_then(|id| tree.get_mut_quiet::<EditorView>(id)) else {
                continue;
            };
            if !outcome.edits.is_empty() {
                if e.buffer.version() != version {
                    self.notice =
                        Some("The file changed while the action ran; nothing was changed".into());
                    continue;
                }
                let rope = e.buffer.rope().clone();
                let edits: Vec<(std::ops::Range<usize>, String)> = outcome
                    .edits
                    .into_iter()
                    .map(|(r, t)| (rope.byte_to_char(r.start)..rope.byte_to_char(r.end), t))
                    .collect();
                for r in e.apply_edits_keeping_caret(edits) {
                    tree.invalidate(r);
                }
            }
            if let Some(m) = outcome.message {
                self.notice = Some(m);
            }
        }
    }

    /// New ▸'s kinds of file (D-426), from the languages.
    pub fn set_new_file_types(&mut self, types: Vec<language::NewFileType>) {
        self.new_file_types = types;
    }

    /// New Project's templates (D-376), from the languages.
    pub fn set_project_templates(&mut self, templates: Vec<language::ProjectTemplate>) {
        self.project_templates = templates;
    }

    pub fn perform_action_without_cx(&mut self, tree: &mut WidgetTree, action: &Action) -> bool {
        if let Some(w) = &self.waker
            && self.tasks.iter_mut().any(|(t, _)| t.perform(action, w))
        {
            return true;
        }
        if self.find_tool_window(action).is_some() {
            // Find without results, Run without runs (D-232, D-238).
            if !self.tool_window_available(action) {
                return false;
            }
            self.toggle_tool_window(tree, action);
            return true;
        }
        if *action == actions::FIND || *action == actions::REPLACE {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let seed = tree
                .get_mut_quiet::<EditorView>(d.editor)
                .map(|e| e.buffer.selected_text());
            let group = self.editors.container;
            self.find
                .open(tree, group, seed, *action == actions::REPLACE);
            return true;
        }
        // Local History (D-219): the active file's revisions, to compare
        // with or go back to.
        if *action == OPEN_PROJECT {
            self.open_asked = true;
            return true;
        }
        if self.run_extension_action(tree, action) {
            return true;
        }
        // File ▸ New Project…, Clone Repository… (D-376): the welcome
        // screen's dialogs; what they make opens in another window.
        if *action == NEW_PROJECT || *action == CLONE_REPOSITORY {
            if self.project_dialog.is_none() {
                self.project_dialog = Some(if *action == NEW_PROJECT {
                    ProjectDialog::New(welcome::NewProjectDialog::show(
                        tree,
                        self.project_templates.clone(),
                    ))
                } else {
                    ProjectDialog::Clone(welcome::CloneDialog::show(tree))
                });
            }
            return true;
        }
        if *action == CLOSE_PROJECT {
            self.close_asked = true;
            return true;
        }
        if *action == SHOW_WELCOME {
            self.windows_asked.push(vec!["--welcome".into()]);
            return true;
        }
        if *action == LOCAL_HISTORY || *action == LOCAL_HISTORY_REVERT {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let revert = *action == LOCAL_HISTORY_REVERT;
            let revs = self.history.revisions(&d.path);
            if revs.is_empty() {
                self.notice = Some("No local history for this file yet".into());
                return true;
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_secs() as i64);
            let offset = oxide_ui::local_utc_offset();
            let rows = revs
                .into_iter()
                .map(|r| {
                    let item = oxide_ui::kit::widgets::PopupItem {
                        label: oxide_git::when(r.time as i64, offset, now),
                        detail: r.label.clone(),
                        ..Default::default()
                    };
                    (item, (r, revert))
                })
                .collect();
            let f = tree.frame(d.editor);
            let anchor = oxide_render::Rect::new(f.x + f.w / 2.0 - 120.0, f.y + 8.0, 240.0, 0.0);
            self.history_choices.show_items(
                tree,
                anchor,
                rows,
                Some(0),
                oxide_ui::kit::Placement::Below,
            );
            return true;
        }
        // A table's Undo and Redo are its text's (D-387): one history.
        if (*action == actions::UNDO || *action == actions::REDO)
            && let Some(view) = tree.focused()
        {
            let areas: Vec<&editors::EditorArea> = std::iter::once(&self.editors)
                .chain(&self.other_groups)
                .collect();
            if let Some((_, editor)) = editors::table_of(&areas, view) {
                if let Some(e) = tree.get_mut::<EditorView>(editor) {
                    if *action == actions::UNDO {
                        e.buffer.undo();
                    } else {
                        e.buffer.redo();
                    }
                }
                return true;
            }
        }
        // Editing essentials that need the syntax tree or the workbench
        // (D-251).
        if (*action == actions::EXTEND_SELECTION || *action == actions::SHRINK_SELECTION)
            && let Some(editor) = self.focused_editor(tree)
        {
            if self.prepare_extend(tree, editor, *action == actions::EXTEND_SELECTION) {
                tree.perform_action(action);
            }
            return true;
        }
        if (*action == actions::MOVE_STATEMENT_UP || *action == actions::MOVE_STATEMENT_DOWN)
            && let Some(editor) = self.focused_editor(tree)
        {
            let down = *action == actions::MOVE_STATEMENT_DOWN;
            match self.prepare_statement_move(tree, editor, down) {
                Some(true) => {
                    tree.perform_action(action);
                }
                // No syntax tree here: lines move instead, as IntelliJ's.
                None => {
                    let lines = if down {
                        actions::MOVE_LINE_DOWN
                    } else {
                        actions::MOVE_LINE_UP
                    };
                    tree.perform_action(&lines);
                }
                Some(false) => {}
            }
            return true;
        }
        if *action == actions::TOGGLE_BOOKMARK
            && let Some(editor) = self.focused_editor(tree)
        {
            self.toggle_bookmark(tree, editor);
            return true;
        }
        if *action == actions::RECENT_FILES {
            self.show_recent_files(tree);
            return true;
        }
        // The rest of S1 (D-587).
        if *action == actions::RECENT_LOCATIONS {
            self.show_recent_locations(tree);
            return true;
        }
        // Custom Folding… (D-590): the file's regions, to go to one.
        if *action == actions::GOTO_CUSTOM_REGION
            && let Some(d) = self.editors.active()
        {
            let (editor, path) = (d.editor, d.path.clone());
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                return false;
            };
            let regions = e.custom_regions();
            if regions.is_empty() {
                self.notice = Some("No custom folding regions in this file".into());
                return true;
            }
            let rows = regions
                .iter()
                .map(|r| list_popup::Row {
                    name: if r.name.is_empty() {
                        format!("Region at line {}", r.first + 1)
                    } else {
                        r.name.clone()
                    },
                    detail: format!("{}–{}", r.first + 1, r.last + 1),
                    icon: None,
                })
                .collect();
            let targets = regions
                .iter()
                .map(|r| (path.clone(), Some(r.first)))
                .collect();
            self.show_list(tree, "Custom Folding Regions", rows, 0, targets);
            return true;
        }
        // The editors' font size (D-589): a point at a time, or back.
        if *action == actions::INCREASE_FONT_SIZE || *action == actions::DECREASE_FONT_SIZE {
            let step = if *action == actions::INCREASE_FONT_SIZE {
                1.0
            } else {
                -1.0
            };
            self.font_zoom.set(self.font_zoom.get().round() + step);
            self.sync_minimap(tree);
            return true;
        }
        if *action == actions::RESET_FONT_SIZE {
            self.font_zoom.set(0.0);
            self.sync_minimap(tree);
            return true;
        }
        if (*action == actions::METHOD_DOWN || *action == actions::METHOD_UP)
            && let Some(editor) = self.focused_editor(tree)
        {
            return self.go_to_method(tree, editor, *action == actions::METHOD_DOWN);
        }
        if *action == actions::PASTE_FROM_HISTORY
            && let Some(editor) = self.focused_editor(tree)
        {
            return self.show_paste_history(tree, editor);
        }
        if *action == actions::REOPEN_CLOSED_TAB {
            let last = self.editors.closed.borrow_mut().pop();
            let Some((path, at)) = last else {
                return false;
            };
            self.open_and_focus(tree, &path, Some(at));
            return true;
        }
        if *action == actions::PIN_TAB
            && let Some(i) = self.editors.selected
        {
            let pinned = self.editors.docs.get(i).is_some_and(|d| d.pinned);
            self.editors.set_pinned(tree, i, !pinned);
            return true;
        }
        // Next and previous difference in the diff on screen (D-297).
        if *action == DIFF_NEXT || *action == DIFF_PREV {
            let Some(active) = self.editors.active().map(|d| d.editor) else {
                return false;
            };
            if let Some(m) = self.merges.iter_mut().find(|m| m.container == active) {
                m.go(*action == DIFF_NEXT);
                return true;
            }
            let Some(d) = self.diffs.iter_mut().find(|d| d.container == active) else {
                return false;
            };
            d.go(*action == DIFF_NEXT);
            return true;
        }
        if *action == actions::SHOW_BOOKMARKS {
            self.show_bookmarks(tree);
            return true;
        }
        // The selection (else the file) on the last chat's prompt (D-261).
        if *action == agents::ADD_TO_CHAT {
            let Some(d) = self.editors.active().filter(|d| d.path.is_file()) else {
                return false;
            };
            let (editor, path) = (d.editor, d.path.clone());
            let a = tree
                .get_mut_quiet::<EditorView>(editor)
                .and_then(|e| selection_attachment(e, &path))
                .unwrap_or(agents::Attachment::File(path));
            for e in self.agents.add_to_chat(tree, a) {
                self.agent_effect(tree, e);
            }
            return true;
        }
        // New Agent Session (ADR 0014): opened on the next frame.
        if *action == agents::NEW_SESSION {
            self.agents.request_new_session();
            let a = agents::action();
            self.show_tool_window(tree, &a, false);
            return true;
        }
        // File Structure (⌘F12, D-218): the active file's symbols.
        if *action == actions::FILE_STRUCTURE {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let (editor, path) = (d.editor, d.path.clone());
            let primary = self.primaries.get(&path).copied().unwrap_or(editor);
            let width = tree.root().map_or(1200.0, |r| tree.frame(r).w);
            let grammar = self.syntax.grammar_name(primary).unwrap_or("");
            let icons = &self.symbol_icons;
            let icon = |kind: &str, parent: Option<&str>| {
                language::symbol_icon(icons, grammar, kind, parent)
            };
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let file_icon = language::icon_for_name(&self.file_icons.borrow(), &name);
            self.structure.open_popup(
                tree,
                &self.syntax,
                (editor, primary, &path),
                width,
                &icon,
                &file_icon,
            );
            return true;
        }
        // Escape closes it, back to the editor.
        if *action == actions::CANCEL && self.structure.popup_open() {
            self.structure.close_popup(tree);
            if let Some(d) = self.editors.active() {
                tree.set_focus(Some(d.editor));
            }
            return true;
        }
        if *action == actions::SHOW_LANGUAGE_SERVICES {
            self.services.toggle();
            return true;
        }
        if *action == actions::RESTART_LANGUAGE_SERVERS {
            if let Some(w) = &self.waker {
                for i in 0..self.analysis.servers().len() {
                    self.analysis.restart(i, w);
                }
            }
            return true;
        }
        if *action == actions::SHOW_BACKGROUND_TASKS {
            self.background.toggle();
            return true;
        }
        if *action == actions::FIND_IN_FILES || *action == actions::REPLACE_IN_FILES {
            let seed = self.editors.active().and_then(|d| {
                tree.get_mut_quiet::<EditorView>(d.editor)
                    .map(|e| e.buffer.selected_text())
            });
            let window = tree.root().map_or((1000.0, 700.0), |r| {
                let f = tree.frame(r);
                (f.w, f.h)
            });
            let replacing = *action == actions::REPLACE_IN_FILES;
            self.find_in_files.open(tree, window, seed, replacing);
            return true;
        }
        if *action == actions::FIND_NEXT || *action == actions::FIND_PREVIOUS {
            if !self.find.is_open() {
                return false;
            }
            self.find.step(*action == actions::FIND_NEXT);
            return true;
        }
        if *action == actions::SPLIT_RIGHT || *action == actions::SPLIT_DOWN {
            let dir = if *action == actions::SPLIT_RIGHT {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            };
            return self.split_editor(tree, dir);
        } else if *action == actions::UNSPLIT {
            return self.unsplit(tree);
        } else if *action == actions::NEXT_SPLITTER {
            return self.next_splitter(tree);
        } else if *action == CLOSE_TAB
            && tree
                .focused()
                .is_some_and(|f| self.terminal.contains(tree, f))
        {
            // ⌘W in the terminal closes its session.
            self.terminal.close_current();
        } else if *action == actions::REPLACE
            && tree.focused().is_some_and(|f| self.run.contains(tree, f))
        {
            // ⌘R in the Run window: run it again (IntelliJ's Rerun).
            self.run.rerun_current();
        } else if *action == run::RUN || *action == run::RUN_CONTEXT {
            self.run_or_debug(tree, false, *action == run::RUN_CONTEXT);
        } else if *action == actions::RUN_ANYTHING {
            self.show_run_anything(tree, "");
        } else if let Some(word) = self
            .run_anything
            .iter()
            .find(|r| r.action.as_ref() == Some(action))
            .map(|r| r.word)
        {
            // A tool's Execute … Command: Run Anything with its name typed.
            self.show_run_anything(tree, &format!("{word} "));
        } else if *action == builds::BUILD_PROJECT {
            self.build_project();
        } else if *action == builds::BUILD_CONFIGURATION {
            self.build_selected_configuration();
        } else if *action == builds::BUILD_AGAIN {
            if let Some(b) = self.builder.last.clone() {
                self.start_build(b, builds::Purpose::Asked);
            }
        } else if *action == builds::STOP_BUILD {
            return self.builder.stop();
        } else if *action == run::EDIT_CONFIGS {
            self.edit_run_configs(tree);
        } else if *action == run::CHOOSE_RUN || *action == run::CHOOSE_DEBUG {
            self.show_run_popup(tree, *action == run::CHOOSE_DEBUG);
        } else if [
            actions::ZOOM_IDE_IN,
            actions::ZOOM_IDE_OUT,
            actions::ZOOM_IDE_RESET,
        ]
        .contains(action)
        {
            // Zoom IDE (D-591): the next step, as a setting.
            let now = self.settings.text("appearance.zoom");
            let i = settings::ZOOMS
                .iter()
                .position(|(v, _)| *v == now)
                .unwrap_or(2);
            let to = if *action == actions::ZOOM_IDE_IN {
                (i + 1).min(settings::ZOOMS.len() - 1)
            } else if *action == actions::ZOOM_IDE_OUT {
                i.saturating_sub(1)
            } else {
                2
            };
            self.settings.set(
                "appearance.zoom",
                Some(serde_json::Value::from(settings::ZOOMS[to].0)),
                settings::Scope::Global,
            );
            self.save_settings();
            self.run_settings(tree);
            self.notice = Some(format!("IDE zoom: {}", settings::ZOOMS[to].1));
        } else if *action == TOGGLE_COMPACT {
            // A setting (the dialog shows it too), as IntelliJ's.
            self.settings.set(
                "appearance.compact",
                Some(serde_json::Value::Bool(!theme::compact())),
                settings::Scope::Global,
            );
            self.save_settings();
            self.run_settings(tree);
        } else if *action == TOGGLE_MINIMAP {
            // A setting now (D-160): the dialog and the file show it too.
            self.settings.set(
                "editor.minimap",
                Some(serde_json::Value::Bool(!self.minimap)),
                settings::Scope::Global,
            );
            self.save_settings();
            self.run_settings(tree);
        } else if *action == GIT_SHOW_DIFF {
            match self.editors.active().map(|d| d.path.clone()) {
                Some(p) => self.show_diff(tree, &p),
                None => self.notice = Some("No file to compare".into()),
            }
        } else if *action == GIT_COMMIT {
            let tw = Action::new("toolwindow.commit");
            self.show_tool_window(tree, &tw, true);
            if let Some(m) = self.commit.message() {
                tree.set_focus(Some(m));
            }
        } else if *action == SETTINGS {
            self.settings_dialog.show(tree, &self.settings, true);
        } else if *action == DOCUMENTATION {
            self.show_docs(tree, None);
        } else if *action == GIT_INIT {
            self.git.init();
        } else if *action == GIT_ANNOTATE {
            self.toggle_annotate(tree);
        } else if *action == GIT_RESOLVE {
            let active = self.editors.active().map(|d| d.path.clone());
            let mut conflicted: Vec<PathBuf> = self
                .git
                .status
                .iter()
                .filter(|(_, k)| **k == oxide_git::StatusKind::Conflicted)
                .map(|(p, _)| p.clone())
                .collect();
            conflicted.sort();
            match active
                .filter(|p| conflicted.contains(p))
                .or_else(|| conflicted.first().cloned())
            {
                Some(p) => self.show_merge(tree, &p),
                None => self.notice = Some("No conflicts to resolve".into()),
            }
        } else if *action == notifications::CLEAR_ALL {
            self.notifications.store.borrow_mut().clear();
        } else if *action == GIT_BRANCHES {
            // Under the title bar's branch (D-560).
            let anchor = tree.frame(self.branch_widget);
            self.show_branches(tree, anchor);
        } else if *action == GIT_FETCH {
            self.git.run("Fetch", oxide_git::cli::fetch);
        } else if *action == GIT_PULL {
            self.git.run("Pull", oxide_git::cli::pull);
        } else if *action == GIT_PUSH {
            self.git.run("Push", oxide_git::cli::push);
        } else if *action == GOTO_LINE {
            self.show_goto_line(tree);
        } else if *action == debug::DEBUG || *action == debug::DEBUG_CONTEXT {
            self.run_or_debug(tree, true, *action == debug::DEBUG_CONTEXT);
        } else if let Some(r) = [
            (debug::RESUME, debug::Request::Resume),
            (debug::PAUSE, debug::Request::Pause),
            (debug::STEP_OVER, debug::Request::StepOver),
            (debug::STEP_INTO, debug::Request::StepInto),
            (debug::STEP_OUT, debug::Request::StepOut),
        ]
        .iter()
        .find(|(a, _)| a == action)
        .map(|(_, r)| r.clone())
        {
            self.debug.push_request(r);
        } else if *action == debug::EVALUATE {
            self.show_evaluate(tree);
        } else if *action == debug::RELOAD_CLASSES {
            if let Some(w) = self.waker.clone() {
                self.debug.reload_classes(&w);
            }
        } else if *action == debug::RUN_TO_CURSOR {
            self.run_to_cursor(tree);
        } else if *action == debug::VIEW_BREAKPOINTS {
            self.show_breakpoints(tree);
        } else if *action == debug::TOGGLE_BREAKPOINT {
            if let Some(doc) = self.editors.active() {
                let (editor, path) = (doc.editor, doc.path.clone());
                if let Some(line) = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .map(|e| e.buffer.char_to_line_col(e.buffer.caret()).0)
                {
                    self.toggle_breakpoint(&path, line);
                }
            }
        } else if *action == run::STOP && self.debug.running() {
            self.debug.push_request(debug::Request::Stop);
        } else if *action == run::STOP {
            if !self.run.stop(tree) {
                self.notice = Some("Nothing is running".into());
            }
        } else if *action == terminal::NEW_SESSION {
            self.terminal.request_new();
            let tw = Action(format!("toolwindow.{}", "terminal").into());
            self.show_tool_window(tree, &tw, true);
        } else if *action == CLOSE_TAB {
            if let Some(i) = self.editors.selected {
                self.editors.close(tree, i);
                if self.editors.docs.is_empty() {
                    self.remove_current_group(tree);
                }
            }
        } else if *action == NEXT_TAB {
            self.editors.cycle(tree, true);
        } else if *action == PREVIOUS_TAB {
            self.editors.cycle(tree, false);
        } else if *action == HIDE_ACTIVE_TOOL_WINDOW {
            return self.hide_active_tool_window(tree);
        } else if *action == SELECT_OPENED_FILE {
            return self.select_opened_file(tree);
        } else if *action == GIT_SHOW_CONSOLE || *action == GIT_SHOW_WORKTREES {
            let page = if *action == GIT_SHOW_CONSOLE {
                log::Page::Console
            } else {
                log::Page::Worktrees
            };
            self.git_log.show_page(page);
            self.show_tool_window(tree, &Action::new("toolwindow.git"), false);
            return true;
        } else if *action == PROJECT_NEW {
            return self.show_project_new(tree);
        } else if *action == HIDE_ALL_TOOL_WINDOWS {
            // Each place slides out as it is, both of a pair's areas in it
            // (D-220, D-394).
            for (x, y) in PAIRS {
                let both = self.areas[x].shown.is_some() && self.areas[y].shown.is_some();
                if both {
                    for a in [x, y] {
                        if let Some(w) = self.areas[a].shown.take() {
                            Self::set_button_selected(tree, self.areas[a].windows[w].2, false);
                        }
                    }
                    set_pane_visible(tree, self.areas[x].split, false, true);
                    continue;
                }
                for a in [x, y] {
                    if self.areas[a].shown.is_some() {
                        self.hide_area(tree, a);
                    }
                }
            }
            self.focus_editor(tree);
        } else if *action == actions::SAVE_ALL {
            // Actions on Save (D-593): changed files reformatted and their
            // imports optimized first, as the settings say; else saved.
            let reformat = self.settings.bool("save.reformat");
            let imports = self.settings.bool("save.optimize_imports");
            if reformat || imports {
                let (docs, _) = self.primaries();
                let dirty: Vec<WidgetId> = docs
                    .into_iter()
                    .map(|(editor, _)| editor)
                    .filter(|&e| {
                        tree.get_mut_quiet::<EditorView>(e)
                            .is_some_and(|e| e.is_dirty())
                    })
                    .collect();
                // The run saves each file once it's done.
                self.start_format_run(tree, dirty, FormatRun::saving(reformat, imports));
            } else {
                self.save_all(tree);
            }
        } else if [
            actions::TYPE_INFO,
            actions::QUICK_DEFINITION,
            actions::CALL_HIERARCHY,
        ]
        .contains(action)
        {
            // Type Info and Quick Definition (D-595): hover's and
            // definition's whole answers, shown in a popup; Call Hierarchy
            // (D-596): the function at the caret, in its tool window.
            let Some(editor) = self.editors.active().map(|d| d.editor) else {
                return false;
            };
            let (method, asked) = if *action == actions::TYPE_INFO {
                ("textDocument/hover", analysis::Asked::TypeInfo)
            } else if *action == actions::CALL_HIERARCHY {
                (
                    "textDocument/prepareCallHierarchy",
                    analysis::Asked::CallHierarchy,
                )
            } else {
                ("textDocument/definition", analysis::Asked::QuickDefinition)
            };
            if !self.analysis.request_at_caret(
                tree,
                editor,
                method,
                language::position_params,
                asked,
            ) {
                self.notice = Some("No language server for this file".into());
            }
        } else if let Some(i) = self
            .editors
            .active()
            .and_then(|d| self.server_request_for(action, &d.path))
        {
            // A language's own request (D-595).
            let editor = self.editors.active().expect("there").editor;
            let r = self.server_requests[i].clone();
            if !self.analysis.request_at_caret(
                tree,
                editor,
                r.method,
                r.params,
                analysis::Asked::Contributed(i),
            ) {
                self.notice = Some("No language server for this file".into());
            }
        } else if *action == actions::OPTIMIZE_IMPORTS {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let editor = d.editor;
            self.start_format_run(tree, vec![editor], FormatRun::asked(false, true, false));
        } else if *action == actions::REFORMAT_FILE {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let (editor, name) = (
                d.editor,
                d.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            let selected = tree
                .get_mut_quiet::<EditorView>(editor)
                .is_some_and(|e| !e.buffer.selected_range().is_empty());
            self.reformat_dialog = Some(reformat_dialog::ReformatDialog::show(
                tree,
                editor,
                &name,
                selected,
                self.reformat_choice,
            ));
        } else if *action == actions::PARAMETER_INFO {
            let Some(d) = self.editors.active() else {
                return false;
            };
            self.params.show_for(d.editor);
        } else if [
            actions::RENAME,
            actions::DELETE_BACKWARD,
            actions::CUT,
            actions::COPY,
            actions::PASTE,
            actions::MOVE,
        ]
        .contains(action)
            && let Some((path, all)) = self.project_tree_selection(tree)
        {
            // In the project tree: the selected file's Rename… or Delete…
            // (⇧F6, ⌫; D-244), Cut, Copy, Paste (D-248), Move… (F6,
            // D-612), not the editor's; Delete, Cut, Copy and Move take
            // every selected file (D-251).
            let root = path == self.root_dir;
            let all: Vec<PathBuf> = all.into_iter().filter(|p| *p != self.root_dir).collect();
            let act = if *action == actions::PASTE {
                let dir = if path.is_dir() {
                    path
                } else {
                    path.parent()
                        .map_or_else(|| self.root_dir.clone(), Path::to_path_buf)
                };
                Some(CtxAct::PasteInto(dir))
            } else if root {
                None
            } else if *action == actions::RENAME {
                Some(CtxAct::Rename(path))
            } else if *action == actions::MOVE {
                Some(CtxAct::MoveFiles(all))
            } else if *action == actions::DELETE_BACKWARD {
                Some(CtxAct::Delete(all))
            } else if *action == actions::CUT {
                Some(CtxAct::CutFile(all))
            } else {
                Some(CtxAct::CopyFile(all))
            };
            if let Some(act) = act {
                self.run_ctx_act(tree, act);
            }
            return true;
        } else if *action == actions::RENAME {
            let Some(d) = self.editors.active() else {
                return false;
            };
            // Asked after this frame's edits reach the server.
            self.pending_rename = Some(d.editor);
        } else if *action == actions::REFORMAT_CODE {
            let Some(d) = self.editors.active() else {
                return false;
            };
            if tree
                .get_mut_quiet::<EditorView>(d.editor)
                .is_some_and(|e| e.buffer.read_only())
            {
                self.notice = Some("The file is read-only".into());
                return true;
            }
            self.pending_format = Some(d.editor);
        } else if *action == actions::MOVE {
            // Move (D-611): the items at the carets or in the selection,
            // then RustRover's dialog with them ticked.
            let Some(d) = self.editors.active() else {
                return false;
            };
            let (editor, path) = (d.editor, d.path.clone());
            let Some(mover) = language::move_for(&self.moves, &path) else {
                self.notice = Some("Move isn't available for this file".into());
                return true;
            };
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                return false;
            };
            let text = e.buffer.text();
            let rope = e.buffer.rope().clone();
            let byte = |c: usize| rope.char_to_byte(c.min(rope.len_chars()));
            let ranges: Vec<std::ops::Range<usize>> = e
                .buffer
                .selections()
                .into_iter()
                .map(|s| byte(s.anchor.min(s.head))..byte(s.anchor.max(s.head)))
                .collect();
            let items = (mover.items_at)(&text, &ranges);
            let Some(first) = items.first() else {
                self.sig_hint(tree, "Cannot perform refactoring.\nThe caret should be positioned at an item to move");
                return true;
            };
            let nodes = (mover.items_in)(&text, *first);
            let dialog =
                move_dialog::MoveDialog::show(tree, &path.display().to_string(), &nodes, items);
            self.move_flow = Some(MoveFlow::Open {
                dialog,
                source: path,
            });
        } else if *action == actions::CHANGE_SIGNATURE {
            // Change Signature (D-610): what the caret's on first.
            let Some(d) = self.editors.active() else {
                return false;
            };
            let (editor, path) = (d.editor, d.path.clone());
            let Some(sig) = language::signature_for(&self.signatures, &path) else {
                self.notice = Some("Change Signature isn't available for this file".into());
                return true;
            };
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                return false;
            };
            let text = e.buffer.text();
            let byte = {
                let rope = e.buffer.rope();
                rope.char_to_byte(e.buffer.caret().min(rope.len_chars()))
            };
            match (sig.target)(&text, byte) {
                None => self.sig_hint(tree, SIG_CARET),
                Some(language::SigTarget::Function(at)) => {
                    self.start_signature(tree, path, at, true)
                }
                Some(language::SigTarget::Call(at)) => {
                    match self.sig_ask(tree, &path, at, "textDocument/definition", None) {
                        Some((server, id)) => {
                            self.sig_flow = Some(SigFlow::Locating { server, id })
                        }
                        None => self.notice = Some("No language server for this file".into()),
                    }
                }
            }
        } else if *action == actions::ERROR_DESCRIPTION {
            let Some(editor) = self.editors.active().map(|d| d.editor) else {
                return false;
            };
            self.show_error_description(tree, editor);
        } else if let Some(r) = refactoring_for(action) {
            // Refactor This, Generate and the dedicated refactorings
            // (D-597): asked after this frame's edits reach the server.
            let Some(d) = self.editors.active() else {
                return false;
            };
            if tree
                .get_mut_quiet::<EditorView>(d.editor)
                .is_some_and(|e| e.buffer.read_only())
            {
                self.notice = Some("The file is read-only".into());
                return true;
            }
            self.pending_refactor = Some((d.editor, r));
        } else if *action == actions::EXPAND_LIVE_TEMPLATE {
            // Tab after an abbreviation (D-627); else Tab goes on to the
            // editor. With the lookup up, only while its first item is
            // chosen (the template is what was typed, IntelliJ's).
            let Some(d) = self.editors.active() else {
                return false;
            };
            if tree.focused() != Some(d.editor)
                || self.live_templates.is_open()
                || self
                    .analysis
                    .completion
                    .selected(tree)
                    .is_some_and(|i| i > 0)
            {
                return false;
            }
            if self.expand_live_template(tree, live_templates::ExpandWith::Tab)
                == live_templates::Expanded::No
            {
                return false;
            }
        } else if *action == actions::EXPAND_LIVE_TEMPLATE_ENTER {
            // Enter after an abbreviation that expands with it (D-643);
            // with the lookup up, Enter is the lookup's.
            let Some(d) = self.editors.active() else {
                return false;
            };
            if tree.focused() != Some(d.editor)
                || self.live_templates.is_open()
                || self.analysis.completion.selected(tree).is_some()
                || self.expand_live_template(tree, live_templates::ExpandWith::Enter)
                    == live_templates::Expanded::No
            {
                return false;
            }
        } else if *action == actions::SAVE_AS_LIVE_TEMPLATE {
            // The selection as a new template in Settings (D-628).
            let Some(d) = self.editors.active() else {
                return false;
            };
            let path = d.path.clone();
            let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) else {
                return false;
            };
            let selected = e.buffer.selected_text();
            if selected.trim().is_empty() {
                self.notice = Some("Select the code to save as a live template".into());
                return true;
            }
            let at = e.buffer.selected_range().start;
            let text = e.buffer.text();
            let byte = text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
            self.live_template_to_add = Some(
                self.live_templates
                    .template_from(&path, &text, byte, &selected),
            );
            self.settings_dialog.show(tree, &self.settings, true);
            self.settings_dialog
                .select_page(tree, settings_dialog::LIVE_TEMPLATES_PAGE);
        } else if *action == actions::INSERT_LIVE_TEMPLATE
            || *action == actions::SURROUND_WITH_LIVE_TEMPLATE
        {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let (editor, path) = (d.editor, d.path.clone());
            // What was typed so far isn't asked about: this list replaces
            // the lookup.
            self.analysis.cancel_completion(tree);
            self.analysis.completion.edited_for_user(tree, editor);
            let surround = *action == actions::SURROUND_WITH_LIVE_TEMPLATE;
            if let Some(n) = self
                .live_templates
                .show_popup(tree, editor, &path, surround)
            {
                self.notice = Some(n.into());
            }
        } else if *action == actions::SURROUND_WITH || *action == actions::UNWRAP {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let what = if *action == actions::UNWRAP {
                Ask::Unwrap
            } else {
                Ask::Surround
            };
            self.ask_intentions(tree, d.editor, what);
        } else if *action == actions::SHOW_INTENTION_ACTIONS {
            let Some(d) = self.editors.active() else {
                return false;
            };
            // Sent after this frame's edits reach the server.
            self.pending_actions = Some(d.editor);
        } else if *action == actions::QUICK_DOCUMENTATION {
            let Some(d) = self.editors.active() else {
                return false;
            };
            self.hover.quick_doc(d.editor);
        } else if *action == actions::CODE_COMPLETION {
            if self.editors.active().is_none() {
                return false;
            }
            self.analysis.complete_now = true;
        } else if *action == actions::FIND_USAGES {
            let Some(d) = self.editors.active() else {
                return false;
            };
            let editor = d.editor;
            let name = tree.get_mut_quiet::<EditorView>(editor).and_then(|e| {
                let (line, col) = e.buffer.char_to_line_col(e.buffer.caret());
                let text = e.buffer.line(line);
                let byte = text.char_indices().nth(col).map_or(text.len(), |(b, _)| b);
                usages::word_at(&text, byte)
            });
            self.usages_for = Some(name.unwrap_or_else(|| "symbol".into()));
            self.pending_goto = Some((oxide_lsp::Goto::References, editor));
        } else if *action == actions::GOTO_SUPER_METHOD
            && let Some(d) = self.editors.active()
            && let Some((line, rect)) = tree.get_mut_quiet::<EditorView>(d.editor).and_then(|e| {
                let caret = e.buffer.char_to_line_col(e.buffer.caret()).0;
                let line = self.hierarchy.super_at(d.editor, caret)?;
                Some((line, e.caret_rect))
            })
        {
            // Inside an implementing member: what its marker goes to
            // (D-482).
            // Its up comes first on its line.
            self.hierarchy_clicks.push((d.editor, line, 0, rect));
        } else if let Some(kind) = goto_kind(action) {
            let Some(d) = self.editors.active() else {
                return false;
            };
            self.usages_for = None;
            // Sent after this frame's edits reach the server.
            self.pending_goto = Some((kind, d.editor));
        } else if *action == actions::LAST_EDIT_LOCATION || *action == actions::NEXT_EDIT_LOCATION {
            let here = self.here(tree);
            let to = if *action == actions::LAST_EDIT_LOCATION {
                self.nav.last_edit(here.as_ref())
            } else {
                self.nav.next_edit()
            };
            let Some(p) = to else { return false };
            self.jump(tree, &p.path, Some((p.line, p.column)));
        } else if *action == actions::NAVIGATE_BACK || *action == actions::NAVIGATE_FORWARD {
            let here = self.here(tree);
            let to = if *action == actions::NAVIGATE_BACK {
                self.nav.back(here)
            } else {
                self.nav.forward(here)
            };
            let Some(p) = to else { return false };
            self.open_and_focus(tree, &p.path, Some((p.line, p.column)));
        } else {
            return false;
        }
        true
    }
}

impl WindowDelegate for Workbench {
    /// A tool window's controls show while it's hovered (D-241).
    fn hover_changed(&mut self, tree: &mut WidgetTree) {
        self.sync_tool_controls(tree);
    }

    /// Keymap overrides from settings (D-162): the defaults with them
    /// applied, whenever they change; the actions for the Keymap page.
    fn keymap(&mut self, keymap: &mut Keymap, registry: &ActionRegistry) -> bool {
        let changed = self.apply_keymap(keymap, registry);
        // The docs' keys are the ones in effect (D-431): built again when
        // the actions, the overrides or the pages change.
        let key = (
            registry.entries.len(),
            self.doc_pages_version,
            serde_json::to_value(self.settings.keymap()).unwrap_or_default(),
        );
        if self.docs_built.as_ref() != Some(&key) {
            self.docs_built = Some(key);
            self.build_docs(keymap, registry);
        }
        changed
    }

    fn perform_action(&mut self, tree: &mut WidgetTree, cx: &mut Cx, action: &Action) -> bool {
        // A notice lasts until the next action.
        self.notice = None;
        let handled = self.perform_action_without_cx(tree, action);
        // A window asked for, closed or restarted: handed to the host when
        // next drawn, so draw (ADR 0022).
        if !self.windows_asked.is_empty()
            || !self.projects_to_open.is_empty()
            || self.close_asked
            || self.restart_asked
        {
            cx.request_redraw();
        }
        handled
    }

    fn validate_action(&self, action: &Action) -> bool {
        // A plugin's action, for the active file (D-380).
        if let Some(a) = self.extensions.actions.iter().find(|a| a.action == *action) {
            return self.editors.active().is_some_and(|d| a.applies_to(&d.path));
        }
        ((*action == DIFF_NEXT || *action == DIFF_PREV)
            && self.editors.active().is_some_and(|a| {
                self.diffs.iter().any(|d| d.container == a.editor)
                    || self.merges.iter().any(|m| m.container == a.editor)
            }))
            || *action == terminal::NEW_SESSION
            || [
                run::RUN,
                run::RUN_CONTEXT,
                run::CHOOSE_RUN,
                run::CHOOSE_DEBUG,
                run::EDIT_CONFIGS,
            ]
            .contains(action)
            || *action == actions::RUN_ANYTHING
            || self
                .run_anything
                .iter()
                .any(|r| r.action.as_ref() == Some(action))
            || (*action == builds::BUILD_PROJECT && !self.project_builds.is_empty())
            || (*action == builds::BUILD_CONFIGURATION
                && self
                    .run_configs
                    .current()
                    .and_then(|c| self.run_configs.kind(&c.kind))
                    .is_some_and(|t| t.build.is_some()))
            || (*action == builds::BUILD_AGAIN && self.builder.last.is_some())
            || (*action == builds::STOP_BUILD && self.builder.running())
            || (*action == GOTO_LINE && self.editors.active().is_some())
            || ([
                actions::EXTEND_SELECTION,
                actions::SHRINK_SELECTION,
                actions::MOVE_STATEMENT_UP,
                actions::MOVE_STATEMENT_DOWN,
                actions::TOGGLE_BOOKMARK,
            ]
            .contains(action)
                && self.editors.active().is_some())
            || (*action == actions::RECENT_FILES && !self.recent_files.is_empty())
            || ([
                actions::TYPE_INFO,
                actions::QUICK_DEFINITION,
                actions::CALL_HIERARCHY,
            ]
            .contains(action)
                && self.editors.active().is_some())
            || self
                .editors
                .active()
                .is_some_and(|d| self.server_request_for(action, &d.path).is_some())
            || ((*action == actions::OPTIMIZE_IMPORTS || *action == actions::REFORMAT_FILE)
                && self.editors.active().is_some())
            || (*action == actions::GOTO_CUSTOM_REGION && self.editors.active().is_some())
            || ([actions::INCREASE_FONT_SIZE, actions::DECREASE_FONT_SIZE].contains(action)
                && self.editors.active().is_some())
            || (*action == actions::RESET_FONT_SIZE && self.font_zoom.get() != 0.0)
            || (*action == actions::RECENT_LOCATIONS
                && !self.nav.recent_places(false).is_empty())
            || ([
                actions::METHOD_DOWN,
                actions::METHOD_UP,
                actions::PASTE_FROM_HISTORY,
            ]
            .contains(action)
                && self.editors.active().is_some())
            || (*action == actions::REOPEN_CLOSED_TAB && !self.editors.closed.borrow().is_empty())
            || (*action == actions::PIN_TAB && self.editors.selected.is_some())
            || (*action == agents::NEW_SESSION && self.agents.has_agents())
            || (*action == agents::ADD_TO_CHAT
                && self.agents.has_agents()
                && self.editors.active().is_some_and(|d| d.path.is_file()))
            || (*action == actions::SHOW_BOOKMARKS && !self.bookmarks.is_empty())
            || *action == TOGGLE_MINIMAP
            || *action == TOGGLE_COMPACT
            || [actions::ZOOM_IDE_IN, actions::ZOOM_IDE_OUT, actions::ZOOM_IDE_RESET].contains(action)
            || *action == SETTINGS
            || *action == DOCUMENTATION
            // The File menu's projects (D-376, D-568): always (they were
            // never enabled in the menu bar before ADR 0022).
            || [
                NEW_PROJECT,
                OPEN_PROJECT,
                CLONE_REPOSITORY,
                SHOW_WELCOME,
                CLOSE_PROJECT,
            ]
            .contains(action)
            || (*action == GIT_INIT && self.git.repo.is_none())
            || (self.git.repo.is_some()
                && [GIT_FETCH, GIT_PULL, GIT_PUSH, GIT_COMMIT, GIT_BRANCHES].contains(action))
            || (*action == GIT_RESOLVE && self.git.repo.is_some())
            || (*action == GIT_ANNOTATE
                && self.git.repo.is_some()
                && self.editors.active().is_some())
            || (*action == GIT_SHOW_DIFF
                && self.git.repo.is_some()
                && self.editors.active().is_some())
            || (*action == run::STOP && (self.run.running() || self.debug.running()))
            || [debug::DEBUG, debug::DEBUG_CONTEXT].contains(action)
            || *action == debug::VIEW_BREAKPOINTS
            || ([debug::EVALUATE, debug::RUN_TO_CURSOR].contains(action) && self.debug.stopped())
            || (*action == debug::RELOAD_CLASSES && self.debug.can_reload())
            || (*action == debug::TOGGLE_BREAKPOINT
                && self
                    .editors
                    .active()
                    .is_some_and(|d| self.debuggable(&d.path)))
            || ([
                debug::RESUME,
                debug::STEP_OVER,
                debug::STEP_INTO,
                debug::STEP_OUT,
            ]
            .contains(action)
                && self.debug.stopped())
            || (*action == debug::PAUSE
                && self
                    .debug
                    .session
                    .as_ref()
                    .is_some_and(|s| s.phase == debug::Phase::Running))
            || (self.find_tool_window(action).is_some() && self.tool_window_available(action))
            || (*action == actions::FILE_STRUCTURE && self.editors.active().is_some())
            || (*action == SELECT_OPENED_FILE && self.editors.active().is_some())
            || *action == PROJECT_NEW
            || ((*action == GIT_SHOW_CONSOLE || *action == GIT_SHOW_WORKTREES)
                && self.git.repo.is_some())
            || *action == HIDE_ACTIVE_TOOL_WINDOW
            || ((*action == LOCAL_HISTORY || *action == LOCAL_HISTORY_REVERT)
                && self.editors.active().is_some())
            || (*action == actions::CANCEL && self.structure.popup_open())
            || self.profile_actions.iter().any(|(a, _, _)| a == action)
            || [
                HIDE_ALL_TOOL_WINDOWS,
                actions::SAVE_ALL,
                actions::SEARCH_EVERYWHERE,
                actions::GOTO_FILE,
                actions::GOTO_CLASS,
                actions::GOTO_SYMBOL,
                actions::FIND_IN_FILES,
                actions::REPLACE_IN_FILES,
            ]
            .contains(action)
            || ((goto_kind(action).is_some()
                || *action == actions::CODE_COMPLETION
                || *action == actions::QUICK_DOCUMENTATION
                || *action == actions::PARAMETER_INFO
                || *action == actions::SHOW_INTENTION_ACTIONS
                || *action == actions::INSERT_LIVE_TEMPLATE
                || *action == actions::SURROUND_WITH_LIVE_TEMPLATE
                || *action == actions::SAVE_AS_LIVE_TEMPLATE
                || refactoring_for(action).is_some()
                || *action == actions::ERROR_DESCRIPTION
                || *action == actions::CHANGE_SIGNATURE
                || *action == actions::MOVE
                || *action == actions::RENAME
                || *action == actions::REFORMAT_CODE
                || *action == actions::FIND_USAGES)
                && self.editors.active().is_some())
            || (*action == actions::NAVIGATE_BACK && self.nav.can_go_back())
            || (*action == actions::LAST_EDIT_LOCATION && self.nav.has_edits())
            || (*action == actions::NEXT_EDIT_LOCATION && self.nav.can_go_to_next_edit())
            || (*action == actions::NAVIGATE_FORWARD && self.nav.can_go_forward())
            || ([CLOSE_TAB, NEXT_TAB, PREVIOUS_TAB].contains(action)
                && !self.editors.docs.is_empty())
            || ((*action == actions::SPLIT_RIGHT || *action == actions::SPLIT_DOWN)
                && self.editors.active().is_some())
            || (*action == actions::SHOW_BACKGROUND_TASKS && self.background.has_tasks())
            || ((*action == actions::SHOW_LANGUAGE_SERVICES
                || *action == actions::RESTART_LANGUAGE_SERVERS)
                && self.services.has_servers())
            || ((*action == actions::UNSPLIT || *action == actions::NEXT_SPLITTER)
                && !self.other_groups.is_empty())
            || ((*action == actions::FIND || *action == actions::REPLACE)
                && self.editors.active().is_some())
            || ((*action == actions::FIND_NEXT || *action == actions::FIND_PREVIOUS)
                && self.find.is_open())
    }

    fn will_draw(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        // `OXIDE_TRACE_STALLS`: name any step that's slow;
        // `OXIDE_TRACE_STEPS`: what each costs.
        let mut step = Step::new();
        // Header controls faded out: hidden, their room back (D-426).
        if !self.controls_fading.is_empty() {
            self.hide_faded_controls(tree);
        }
        // Plugins' inspections and actions (D-380).
        self.run_extensions(tree);
        // Where you edit, for Last Edit Location (D-585).
        self.track_edits(tree);
        // The system's appearance changed, followed (D-591): a load of what
        // the host last heard, not a question to the OS.
        let dark = theme::system_dark();
        if dark != self.system_dark_seen {
            self.system_dark_seen = dark;
            self.apply_theme(tree, false);
        }
        // Stripe buttons dragged (D-383).
        if !self.stripe_drags.borrow().is_empty() {
            self.run_stripe_drags(tree);
        }
        // Events' sounds (D-377), and a sound chosen in Settings.
        self.sounds
            .play_pending(&self.settings, tree.is_window_focused());
        match self.settings_dialog.draft() {
            Some(d) => self.sounds.preview(&d.borrow()),
            None => self.sounds.forget_draft(),
        }
        // + ▸ Files…: the picker as a sheet; what's chosen comes back
        // through `chosen` and a wake (D-285).
        // The title bar's projects popup (D-568), before Open… below.
        self.run_project_widget(tree);
        // File ▸ Open… (D-375): a folder, then another window on it.
        if std::mem::take(&mut self.open_asked) {
            let (chosen, waker) = (self.open_chosen.clone(), cx.waker());
            oxide_ui::choose_folder(&cx.window, "Open", move |folder| {
                *chosen.borrow_mut() = Some(folder);
                waker.wake();
            });
        }
        let chosen = self.open_chosen.borrow_mut().take();
        if let Some(Some(folder)) = chosen {
            self.open_project(&folder);
        }
        // New Project, Clone Repository (D-376).
        let made = match &mut self.project_dialog {
            Some(ProjectDialog::New(d)) => {
                let r = d.sync(tree, cx);
                if let Some(e) = d.take_error() {
                    self.notice = Some(e);
                }
                r
            }
            Some(ProjectDialog::Clone(d)) => d.sync(tree, cx),
            None => None,
        };
        if let Some(made) = made {
            self.project_dialog = None;
            if let Some(folder) = made {
                self.open_project(&folder);
            }
        }
        // A plugin's language server, asked about before it first runs
        // (D-379).
        if self.consent_dialog.is_none()
            && let Some((spec, ask)) = self.analysis.consent_ask()
            && let Some(d) = &ask.download
        {
            // A server to download (D-463).
            let lines = [
                format!(
                    "{}'s language server runs on {}. OxIDE downloads it ({}) from {}, checks it, and keeps it in its own folder for next time.",
                    d.language,
                    d.what,
                    analysis::size_text(d.bytes),
                    d.host
                ),
                "Nothing is installed elsewhere. OxIDE remembers your answer until a newer version is needed."
                    .to_string(),
            ];
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                tree,
                &format!("Download {}?", d.what),
                &refs,
                &["Not Now", "Download"],
                1,
                0,
            );
            self.consent_dialog = Some((spec, overlay, choice));
        }
        if self.consent_dialog.is_none()
            && let Some((spec, ask)) = self.analysis.consent_ask()
        {
            let mut lines = vec![format!(
                "{} wants to start its language server: {}",
                ask.consent.who, ask.command
            )];
            if let Some(r) = &ask.resolved {
                lines.push(format!("Found at {r}."));
            }
            lines.push(
                "It runs with your permissions, as programs you start do. OxIDE remembers your answer until the plugin's version or the command changes."
                    .into(),
            );
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                tree,
                &format!("Allow {} to run a program?", {
                    // "The Zig plugin" → "the Zig plugin".
                    let mut w = ask.consent.who.clone();
                    if let Some(c) = w.get(..1) {
                        let lower = c.to_lowercase();
                        w.replace_range(..1, &lower);
                    }
                    w
                }),
                &refs,
                &["Don't Allow", "Allow"],
                1,
                0,
            );
            self.consent_dialog = Some((spec, overlay, choice));
        }
        if let Some((spec, overlay, choice)) = &self.consent_dialog
            && let Some(c) = choice.take()
        {
            let (spec, overlay) = (*spec, *overlay);
            tree.close_overlay(overlay);
            self.consent_dialog = None;
            self.analysis.consent_answered(spec, c == 1);
        }
        self.debugger_download(tree);
        // Restart OxIDE (Settings ▸ Plugins, D-381): the app quits (every
        // window saved, the open projects remembered) and starts again
        // with them all (ADR 0022).
        if std::mem::take(&mut self.restart_asked) {
            cx.relaunch(vec!["--reopen".into()]);
        }
        // File ▸ Close Project (D-376, ADR 0022): this window closes,
        // saved as on quitting; the welcome screen shows if it was the
        // last.
        if std::mem::take(&mut self.close_asked) {
            cx.close_window();
        }
        // Windows asked for: the app makes them (ADR 0022).
        for args in self.windows_asked.drain(..) {
            cx.open_window(args);
        }
        self.run_open_project(tree, cx);
        if let Some(chat) = self.choose_files.take() {
            let (chosen, waker) = (self.chosen.clone(), cx.waker());
            oxide_ui::choose_files(&cx.window, "Attach", IMAGE_TYPES, move |paths| {
                chosen.borrow_mut().push((chat, paths));
                waker.wake();
            });
        }
        // The files open in editors, the active one first, for the `@`
        // lookup (D-287).
        // Worked out when the tabs or the active one change, not every
        // frame: it asks the disk about each (D-367).
        let active = self.editors.active().map(|d| &d.path);
        let same = self.open_files_for.0.as_ref() == active
            && self.open_files_for.1.len() == self.editors.docs.len()
            && self
                .editors
                .docs
                .iter()
                .zip(&self.open_files_for.1)
                .all(|(d, p)| d.path == *p);
        if !same {
            let active = active.cloned();
            let all: Vec<PathBuf> = self.editors.docs.iter().map(|d| d.path.clone()).collect();
            let mut open: Vec<PathBuf> = active.iter().cloned().collect();
            open.extend(
                all.iter()
                    .filter(|p| p.is_file() && Some(*p) != active.as_ref())
                    .cloned(),
            );
            self.agents.set_open_files(open);
            self.open_files_for = (active, all);
        }
        let picked: Vec<Chosen> = self.chosen.borrow_mut().drain(..).collect();
        for (chat, paths) in picked {
            for p in paths {
                self.agents.attach(chat, agents::Attachment::File(p));
            }
        }
        // Keep clear of the title bar (its height comes from the window).
        if cx.titlebar_height != self.title_height {
            self.title_height = cx.titlebar_height;
            self.apply_density(tree);
        }
        self.run_settings_dialog(tree);
        if std::mem::take(&mut self.docs_fresh) && self.docs_window.is_open() {
            let docs = self.docs.clone();
            self.docs_window.set_docs(tree, &docs);
        }
        for a in self.docs_window.poll(tree) {
            self.perform_action_without_cx(tree, &a);
        }
        self.run_settings(tree);
        self.run_tasks(tree, Some(cx.waker()));
        let gotos: Vec<Goto> = self.handle.goto_queue.borrow_mut().drain(..).collect();
        for (path, at) in gotos {
            self.jump(tree, &path, Some(at));
        }
        self.run_open_queues(tree);
        // Groups that have slid out leave their splits (D-340).
        if !self.closing_splits.is_empty() {
            self.settle_splits(tree, None);
        }
        if let Some((menu, chosen, path, actions)) = self.tab_menu.take() {
            match chosen.get() {
                Some(id) => {
                    tree.close_overlay(menu);
                    if let Some(&choice) = actions.get(id) {
                        self.run_tab_menu(tree, choice, &path);
                    }
                }
                None if tree.is_overlay(menu) => {
                    self.tab_menu = Some((menu, chosen, path, actions));
                }
                None => {}
            }
        }
        self.run_preview_waits(tree);
        step.done("requests, tabs, menus");
        self.run_analysis(tree);
        step.done("run_analysis");
        self.run_search(tree);
        step.done("run_search");
        self.run_find_in_files(tree);
        step.done("run_find_in_files");
        self.run_notifications(tree);
        step.done("run_notifications");
        self.run_gear(tree);
        step.done("run_gear");
        // The Find window's tabs (D-199).
        self.usages.sync(tree);
        self.run_find_window(tree);
        step.done("usages.sync");
        self.run_conflicts(tree);
        step.done("run_conflicts");
        self.run_terminal(tree);
        step.done("run_terminal");
        self.run_runs(tree);
        step.done("run_runs");
        self.run_debug(tree);
        step.done("run_debug");
        self.run_title_widget(tree);
        self.run_branch_widget(tree);
        self.run_profiles(tree);
        self.run_branches_popup(tree);
        self.run_branch_dialogs(tree);
        self.run_reformat_dialog(tree);
        self.run_commits_popup(tree);
        step.done("run_title_widget");
        self.run_crumbs(tree);
        step.done("run_crumbs");
        self.run_code_vision(tree);
        step.done("run_code_vision");
        self.run_status(tree);
        step.done("run_status");
        self.sync_minimap(tree);
        self.sync_method_separators(tree);
        step.done("sync_minimap");
        self.run_git(tree);
        step.done("run_git");
        // The find bar searches the shown editor of the group it's in.
        if self.find.is_open() {
            let editor = self.editors.active().map(|d| d.editor);
            if self.find.sync(tree, editor)
                && let Some(e) = editor
            {
                tree.set_focus(Some(e));
            }
        }
        // Previews follow their texts and view menus (D-316).
        let wake: Option<live_preview::Wake> = self.waker.clone().map(|w| {
            let wake: live_preview::Wake = std::sync::Arc::new(move || w.wake());
            wake
        });
        // A group's last tab, closed: gone now if the group stayed (one
        // that went keeps it while it slides out, D-344).
        self.editors.finish_leaving(tree);
        step.done("editors.finish_leaving");
        for g in &mut self.other_groups {
            g.finish_leaving(tree);
        }
        // Each split's close-all button, while there are several (D-344).
        let several = !self.other_groups.is_empty();
        self.editors.show_close_all(tree, several);
        step.done("editors.show_close_all");
        for g in &self.other_groups {
            g.show_close_all(tree, several);
        }
        // Code blocks coloured by their language (D-384); a cheap handle.
        let styler = self.syntax.code_styler();
        let diagrams = self.diagrams.clone();
        let mut shader_errors =
            self.editors
                .sync_previews(tree, &styler, diagrams.as_ref(), wake.as_ref(), cx.scale);
        step.done("editors.sync_previews");
        for g in &mut self.other_groups {
            shader_errors.extend(g.sync_previews(
                tree,
                &styler,
                diagrams.as_ref(),
                wake.as_ref(),
                cx.scale,
            ));
        }
        // A shader preview's compile errors, in the editor and Problems
        // (D-555).
        for (editor, errors) in shader_errors {
            let found = errors
                .into_iter()
                .map(|e| {
                    let at = |c: usize| oxide_lsp::Position {
                        line: e.line as u32,
                        character: c as u32,
                    };
                    oxide_lsp::Diagnostic {
                        range: oxide_lsp::Range {
                            start: at(e.column),
                            end: at(e.column + e.length.max(1)),
                        },
                        severity: oxide_lsp::Severity::Error,
                        message: e.message,
                        code: None,
                        source: Some("shader preview".into()),
                        data: None,
                        unnecessary: false,
                        deprecated: false,
                        href: None,
                    }
                })
                .collect();
            self.analysis
                .set_local(tree, editor, "shader preview", found);
        }
        // The Preview tool window (D-352): its file's editor if it's open,
        // its session running while it shows.
        if let Some(file) = self.preview_panel.file().map(Path::to_path_buf) {
            let editor = std::iter::once(&self.editors)
                .chain(self.other_groups.iter())
                .find_map(|g| g.position(&file).map(|i| g.docs[i].editor));
            let shown = self
                .find_tool_window(&Self::preview_action())
                .is_some_and(|(a, w)| self.areas[a].shown == Some(w) && self.area_visible(tree, a));
            self.preview_panel.sync(tree, editor, shown, wake.as_ref());
        }
        self.editors.sync_modified(tree);
        step.done("editors.sync_modified");
        for g in &mut self.other_groups {
            g.sync_modified(tree);
        }
        self.remember_folds(tree);
        step.done("remember_folds");
        self.run_history(tree);
        step.done("run_history");
        self.sync_pairs(tree);
        step.done("sync_left_split");
        self.run_tool_controls(tree);
        step.done("run_tool_controls");
        self.run_context_menus(tree);
        step.done("run_context_menus");
        self.track_recent();
        step.done("track_recent");
        self.sync_bookmarks(tree);
        step.done("sync_bookmarks");
        self.run_list_popup(tree);
        self.run_paste_popup(tree);
        step.done("run_list_popup");
        // File structure (D-218): the tool window follows the active file;
        // a symbol chosen in the popup is gone to.
        {
            let active = self.editors.active().map(|d| {
                let primary = self.primaries.get(&d.path).copied().unwrap_or(d.editor);
                (d.editor, primary, d.path.clone())
            });
            let grammar = active
                .as_ref()
                .and_then(|a| self.syntax.grammar_name(a.1))
                .unwrap_or("");
            let icons = &self.symbol_icons;
            let icon = |kind: &str, parent: Option<&str>| {
                language::symbol_icon(icons, grammar, kind, parent)
            };
            let file_icons = self.file_icons.borrow().clone();
            let file_icon = |name: &str| language::icon_for_name(&file_icons, name);
            self.structure
                .sync(tree, &self.syntax, active, &icon, &file_icon);
            if let Some((path, at)) = self.structure.take_chosen(tree) {
                self.jump(tree, &path, Some(at));
            }
        }
        // Links clicked in rendered doc comments (D-215): web ones open.
        for (editor, _) in self.all_docs() {
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            for url in e.take_doc_link_clicks() {
                if url.starts_with("http://") || url.starts_with("https://") {
                    oxide_ui::open_url(&url);
                } else {
                    self.notice = Some(format!("Can't follow {url}"));
                }
            }
        }
        // The selected tab is blue in the group with the focus (D-131).
        let focus = tree.focused();
        let bars: Vec<(WidgetId, WidgetId)> = std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .map(|g| (g.container, g.tab_bar))
            .collect();
        for (container, bar) in bars {
            let f = focus.is_some_and(|f| tree.is_descendant_or_self(f, container));
            if let Some(b) = tree.get_mut_quiet::<oxide_ui::kit::widgets::TabBar>(bar) {
                for r in b.set_focused(f) {
                    tree.invalidate(r);
                }
            }
        }
        // Tool windows' header tabs: blue while the window has the focus
        // (D-451); only when the focus moves.
        if self.tool_tabs_focus != Some(focus) {
            self.tool_tabs_focus = Some(focus);
            for &(window, bar) in &self.tool_tab_bars {
                let f = focus.is_some_and(|f| tree.is_descendant_or_self(f, window));
                if let Some(b) = tree.get_mut_quiet::<oxide_ui::kit::widgets::TabBar>(bar) {
                    for r in b.set_focused(f) {
                        tree.invalidate(r);
                    }
                }
            }
        }
        step.done("find and tabs");
        self.sync_problems(tree);
        step.done("sync_problems");
        step.done("sync_problems");
        self.update_status(tree);
        step.done("update_status");
        step.done("update_status");
        step.done("the rest");
    }

    fn search_everywhere(
        &mut self,
        tree: &mut WidgetTree,
        cx: &mut Cx,
        scope: SearchScope,
        actions: Vec<FindActionEntry>,
        restore_focus: Option<WidgetId>,
    ) -> bool {
        // The open editors, the active one last (it's where you are).
        let mut recent: Vec<PathBuf> = self.editors.docs.iter().map(|d| d.path.clone()).collect();
        if let Some(a) = self.editors.selected
            && a < recent.len()
        {
            let active = recent.remove(a);
            recent.push(active);
        }
        recent.reverse();
        self.search
            .open(tree, scope, actions, recent, cx.size.0, restore_focus);
        true
    }

    /// IntelliJ saves when you switch to another app ("Save files when
    /// switching to a different application", on by default).
    fn window_focus_changed(&mut self, tree: &mut WidgetTree, focused: bool) {
        // The stripes' buttons dim in the background (D-249).
        for stripe in self.stripes {
            let f = tree.frame(stripe);
            tree.invalidate(f);
        }
        if !focused {
            self.save_all(tree);
            // Tell the servers now (the next frame may be a while).
            self.analysis.send_saves(tree);
            self.save_state(tree);
        }
    }

    /// ...and never loses edits on quit.
    /// Dropped on a chat: attached to its prompt (D-277).
    fn file_dropped(
        &mut self,
        tree: &mut WidgetTree,
        path: std::path::PathBuf,
        pos: Option<(f32, f32)>,
    ) -> bool {
        self.agents.drop_file(tree, path, pos)
    }

    fn will_exit(&mut self, tree: &mut WidgetTree) {
        self.save_all(tree);
        self.save_state(tree);
        // Programs on pipes don't end with the IDE by themselves (D-178).
        self.run.terminate_all(tree);
        self.debug.stop();
    }

    fn wake(&mut self, tree: &mut WidgetTree, _cx: &mut Cx) {
        let mut step = Step::new();
        // Shader previews' frames (D-558).
        self.editors.wake_previews(tree);
        for g in &self.other_groups {
            g.wake_previews(tree);
        }
        self.run_tasks(tree, None);
        step.done("wake: run_tasks");
        self.run_terminal(tree);
        self.run_runs(tree);
        self.run_debug(tree);
        // Plugins' inspections and actions finished (D-380).
        self.run_extensions(tree);
        // Runs, tests and the debugger may have ended or stopped: their
        // sounds now, even if no frame comes soon (D-377).
        self.sounds
            .play_pending(&self.settings, tree.is_window_focused());
        self.run_watch(tree);
        self.apply_preview_parse(tree);
        step.done("wake: terminal, runs, debug, watch");
        self.analysis.poll(tree);
        // A server that can't start says why (D-408), in the status bar
        // and the Notifications window.
        let notices = std::mem::take(&mut self.analysis.notices);
        self.notify_all(notices);
        self.poll_move(tree);
        // An answer for a format run (D-593): a frame to go on in.
        if self.format_run.is_some()
            && (self.analysis.imports_result.is_some()
                || self.analysis.save_format_result.is_some()
                || !self.analysis.resolving_busy())
        {
            tree.invalidate_at(
                oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                std::time::Instant::now(),
            );
        }
        step.done("wake: analysis.poll");
        self.apply_semantic(tree);
        step.done("wake: apply_semantic");
        self.syntax.poll(tree);
        step.done("wake: syntax.poll");
        self.run_search(tree);
        self.run_navigation(tree);
        // The servers' answers just polled (D-482).
        self.run_hierarchy(tree);
        self.run_intentions(tree);
        self.run_hover(tree, false);
        self.update_status(tree);
        step.done("wake: search, navigation, intentions, hover, status");
    }
}

/// An ⌥Enter request being answered (D-506): the text it was asked for,
/// and the server's and the language's own answers once they've come
/// (`Some(vec![])` for one that won't).
struct CtxActions {
    editor: WidgetId,
    version: u64,
    text: String,
    path: PathBuf,
    server: Option<Vec<oxide_lsp::CodeAction>>,
    native: Option<Vec<language::Intention>>,
    /// Type hints on the caret's line the server can write in (D-533),
    /// listed first.
    hints: Vec<language::Intention>,
    /// The workbench's own quick fixes (D-631), first of all.
    commands: Vec<intentions::Command>,
    /// Rows after the others (Surround With's live templates, D-646).
    after: Vec<intentions::Command>,
    hide: Vec<&'static str>,
    hide_titles: Vec<&'static str>,
    /// What to say when nothing's found.
    empty: &'static str,
    /// Only a refactoring's actions (D-597).
    only: Option<intentions::Refactoring>,
}

/// A failed line's quick fix (D-631): the test's ▶, and for Debug where
/// to stop first.
#[derive(Clone)]
enum CtxCommand {
    TestFix(TestFix),
    /// Surround with this live template (D-646).
    LiveTemplate(WidgetId, usize),
    /// Surround With's last row: Settings at Live Templates.
    ConfigureLiveTemplates,
}

#[derive(Clone)]
struct TestFix {
    marker: profile::RunMarker,
    debug: bool,
    top: Option<(PathBuf, usize)>,
}

/// What an editor's gutter icons were made from: the run markers' key,
/// the hierarchy's generation, the bulb's line and whether it's red.
type GutterKey = (Option<u64>, u64, Option<(usize, bool)>, u64);

/// Move's progress (D-611).
enum MoveFlow {
    Open {
        dialog: move_dialog::MoveDialog,
        source: PathBuf,
    },
    /// The items' references being found.
    Finding(MoveFind),
    /// Problems to confirm, then the change or its preview.
    Conflicts {
        overlay: WidgetId,
        choice: Rc<std::cell::Cell<Option<usize>>>,
        find: MoveFind,
        outcome: language::MoveOutcome,
    },
    /// The preview in the Find window, for Do Refactor.
    Previewing {
        find: MoveFind,
        outcome: language::MoveOutcome,
        tag: u64,
    },
}

/// Moving files and folders (D-612), RustRover's flow.
enum FilesFlow {
    /// The dialog: what was chosen, and the language moving it (its
    /// mover's index and what it moves), if one does.
    Open {
        dialog: move_dialog::MoveFilesDialog,
        paths: Vec<PathBuf>,
        mover: Option<(usize, language::MoveFilesStart)>,
    },
    /// "File 'X' already exists in directory 'Y'" (D-649): Overwrite,
    /// Skip, and for all when several move.
    Exists {
        overlay: WidgetId,
        choice: Rc<std::cell::Cell<Option<usize>>>,
        paths: Vec<PathBuf>,
        mover: Option<(usize, language::MoveFilesStart)>,
        answer: move_dialog::FilesAnswer,
        /// Those whose clash is settled (Overwrite).
        done: Vec<PathBuf>,
        clash: PathBuf,
    },
    /// The declarations' references being found.
    Finding(FilesFind),
    /// A question (OK: only the moves), or problems to confirm (Continue);
    /// then the change.
    Confirm {
        overlay: WidgetId,
        choice: Rc<std::cell::Cell<Option<usize>>>,
        find: FilesFind,
        outcome: language::MoveFilesOutcome,
        question: bool,
    },
}

/// A move of files under way: what was chosen, the mover, the folder,
/// the dialog's choices, the references asked for (declaration's file
/// and name's byte, server, id) and those found (declaration's file and
/// name's byte, file, bytes).
struct FilesFind {
    paths: Vec<PathBuf>,
    mover: usize,
    target: PathBuf,
    search: bool,
    open: bool,
    asks: Vec<(PathBuf, usize, usize, oxide_lsp::RequestId)>,
    refs: Vec<(PathBuf, usize, PathBuf, std::ops::Range<usize>)>,
}

/// A move under way: the items (first bytes in `source`), the file to
/// move to (and the texts making it, if it's new), the references asked
/// for (the item's name's byte, server, id) and those found (name's byte,
/// file, bytes), and whether to preview.
struct MoveFind {
    source: PathBuf,
    items: Vec<usize>,
    target: PathBuf,
    created: Vec<(PathBuf, String)>,
    asks: Vec<(usize, usize, oxide_lsp::RequestId)>,
    refs: Vec<(usize, PathBuf, std::ops::Range<usize>)>,
    preview: bool,
}

/// RustRover's message when the caret isn't on a function or a call.
const SIG_CARET: &str = "The caret should be positioned at a function or method";

/// Change Signature's progress (D-610).
enum SigFlow {
    /// The call's definition asked for.
    Locating {
        server: usize,
        id: oxide_lsp::RequestId,
    },
    /// "Implements base method of trait…": Yes, No or Cancel.
    Prompt {
        overlay: WidgetId,
        choice: Rc<std::cell::Cell<Option<usize>>>,
        path: PathBuf,
        at: usize,
        info: language::SignatureInfo,
    },
    /// The trait's method asked for (Yes), from the implementation at.
    Base {
        server: usize,
        id: oxide_lsp::RequestId,
        path: PathBuf,
        at: usize,
    },
    /// Its usages and implementations being found.
    Finding(SigFound),
    Open {
        dialog: change_signature::ChangeSignatureDialog,
        found: SigFound,
    },
    /// Problems to confirm, then the change or its preview.
    Conflicts {
        overlay: WidgetId,
        choice: Rc<std::cell::Cell<Option<usize>>>,
        change: language::SignatureChange,
        preview: bool,
    },
    /// Its usages in the Find window, for Do Refactor.
    Previewing {
        change: language::SignatureChange,
        tag: u64,
    },
}

/// The function and what was found of it: its file and name's byte, as
/// read; the requests still out (server, id, whether for
/// implementations); its usages (file, bytes) and implementations (file,
/// name's byte).
struct SigFound {
    path: PathBuf,
    at: usize,
    info: language::SignatureInfo,
    asks: Vec<(usize, oxide_lsp::RequestId, bool)>,
    usages: Vec<(PathBuf, std::ops::Range<usize>)>,
    impls: Vec<(PathBuf, usize)>,
}

/// The first place in a definition's or declaration's answer: its file
/// and the byte its name starts at.
fn first_location(v: &serde_json::Value) -> Option<(PathBuf, usize)> {
    let (p, start, _) = locations(Some(v)).into_iter().next()?;
    let text = oxide_text::read_text(&p).ok()?.0;
    let at = byte_at(&text, start);
    Some((p, at))
}

/// The places (locations or links) in an answer: file, start and end.
fn locations(
    v: Option<&serde_json::Value>,
) -> Vec<(PathBuf, oxide_lsp::Position, oxide_lsp::Position)> {
    let Some(v) = v else { return Vec::new() };
    let list: Vec<&serde_json::Value> = match v {
        serde_json::Value::Array(a) => a.iter().collect(),
        serde_json::Value::Null => Vec::new(),
        one => vec![one],
    };
    list.into_iter()
        .filter_map(|l| {
            let uri = l["uri"].as_str().or_else(|| l["targetUri"].as_str())?;
            let p = oxide_lsp::uri_to_path(uri)?;
            let range = if l.get("targetSelectionRange").is_some() {
                &l["targetSelectionRange"]
            } else {
                &l["range"]
            };
            let r = oxide_lsp::range_json(range);
            Some((p, r.start, r.end))
        })
        .collect()
}

/// An editor's checkboxes (D-602): what they were worked out for (text
/// version, settings and profile state), and each one's (line, item, on,
/// which contribution).
type ToggleMarks = ((u64, u64), Vec<(usize, String, bool, usize)>);

/// A gutter icon clicked (D-493, D-508).
enum GutterIcon {
    Run,
    Hierarchy(usize),
    /// A profile's checkbox (D-602): the line's nth.
    Toggle(usize),
    Bulb,
    None,
}

/// What a list of intentions is asked for (D-506, D-507).
#[derive(Clone, Copy)]
enum Ask {
    /// ⌥Enter, the server asked too or not.
    Context {
        asked: bool,
    },
    Surround,
    Unwrap,
    /// A refactoring's actions (D-597), the server asked.
    Refactor(intentions::Refactoring),
}

/// OxIDE's own intentions found on a worker: (editor, buffer version,
/// what was found).
type NativeFound = (WidgetId, u64, Vec<language::Intention>);

/// The refactoring an action asks for (D-597).
fn refactoring_for(action: &Action) -> Option<intentions::Refactoring> {
    use intentions::Refactoring::*;
    [
        (actions::REFACTOR_THIS, This),
        (actions::GENERATE, Generate),
        (actions::EXTRACT_VARIABLE, ExtractVariable),
        (actions::EXTRACT_CONSTANT, ExtractConstant),
        (actions::EXTRACT_METHOD, ExtractMethod),
        (actions::INLINE, Inline),
    ]
    .into_iter()
    .find_map(|(a, r)| (a == *action).then_some(r))
}

/// The LSP request for a go-to action.
fn goto_kind(action: &Action) -> Option<oxide_lsp::Goto> {
    use oxide_lsp::Goto;
    Some(if *action == actions::GOTO_DECLARATION {
        Goto::Definition
    } else if *action == actions::GOTO_IMPLEMENTATION {
        Goto::Implementation
    } else if *action == actions::GOTO_TYPE_DECLARATION {
        Goto::TypeDefinition
    } else if *action == actions::GOTO_SUPER_METHOD {
        Goto::Declaration
    } else if *action == actions::SHOW_USAGES {
        Goto::References
    } else {
        return None;
    })
}

/// The expression around byte `at` of `text` for the debugger: the word
/// there with the dotted path before it (`todo.tags` from `tags`), as
/// IntelliJ evaluates a hovered field. Byte range; `None` off a word.
fn expression_at(text: &str, at: usize) -> Option<std::ops::Range<usize>> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let at = at.min(text.len());
    let mut end = at;
    for (i, c) in text[at..].char_indices() {
        if !is_word(c) {
            end = at + i;
            break;
        }
        end = at + i + c.len_utf8();
    }
    let mut start = at;
    for (i, c) in text[..at].char_indices().rev() {
        if is_word(c) || (c == '.' && text[..i].chars().next_back().is_some_and(is_word)) {
            start = i;
        } else {
            break;
        }
    }
    (start < end
        && text[start..end]
            .chars()
            .next()
            .is_some_and(|c| !c.is_ascii_digit()))
    .then_some(start..end)
}

/// A worker's runnables: for which editor and text version.
type FoundRunnables = (
    WidgetId,
    u64,
    Vec<language::Runnable>,
    Vec<live_preview::PreviewMarker>,
);

/// Whether `path`'s name matches one of `patterns` (`*.md; README`,
/// separated by `;` or `,`): `*` stands for anything.
fn name_matches(path: &Path, patterns: &str) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    patterns
        .split([';', ','])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .any(|p| match p.split_once('*') {
            Some((head, tail)) => {
                name.len() >= head.len() + tail.len()
                    && name.starts_with(head)
                    && name.ends_with(tail)
            }
            None => name == p,
        })
}

/// What the Preview window shows, for an agent (D-368): its file, its
/// preview, device and appearance, and how its build went.
fn preview_report(root: &Path, s: Option<&preview_panel::PreviewStatus>) -> String {
    use preview_panel::PaneState;
    let Some(s) = s else {
        return "The Preview window shows nothing yet: show a file's preview with preview_show."
            .into();
    };
    let file = s.file.strip_prefix(root).unwrap_or(&s.file).display();
    let mut out = format!(
        "File: {file}\nPreview: {} ({} of {}: {})\n",
        s.previews.get(s.selected).map_or("?", String::as_str),
        s.selected + 1,
        s.previews.len(),
        s.previews.join(", ")
    );
    if !s.devices.is_empty() {
        let on = s
            .device
            .as_ref()
            .and_then(|d| s.devices.iter().find(|(id, _)| id == d))
            .or(s.devices.first())
            .map_or("?", |(_, n)| n.as_str());
        let all: Vec<&str> = s.devices.iter().map(|(_, n)| n.as_str()).collect();
        out.push_str(&format!("Device: {on} (devices: {})\n", all.join(", ")));
    }
    out.push_str(&format!(
        "Appearance: {}\n",
        if s.dark { "dark" } else { "light" }
    ));
    out.push_str(&match &s.state {
        PaneState::Idle => "State: not started (the Preview window isn't showing)".to_string(),
        PaneState::Working(step) => format!("State: building ({step})"),
        PaneState::Ready => "State: ready, the preview shows".to_string(),
        PaneState::Failed(why) => format!("State: failed\n{why}"),
    });
    out
}

/// Times the steps of a frame's work. `OXIDE_TRACE_STALLS`: a step over
/// 2 ms is reported by name. `OXIDE_TRACE_STEPS`: every 600 frames, each
/// step's mean and worst time over them, costliest first (D-367), for
/// finding what the per-frame housekeeping spends when nothing is slow.
struct Step(Option<std::time::Instant>, bool);

thread_local! {
    static STEP_TOTALS: RefCell<Vec<(&'static str, f64, f32, u32)>> = const { RefCell::new(Vec::new()) };
}

fn trace_steps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_TRACE_STEPS").is_some())
}

impl Step {
    fn new() -> Self {
        let totals = trace_steps();
        let on = totals || oxide_ui::host::trace_stalls();
        Self(on.then(std::time::Instant::now), totals)
    }

    fn done(&mut self, what: &'static str) {
        if let Some(t) = self.0 {
            let ms = t.elapsed().as_secs_f32() * 1000.0;
            if ms > 2.0 && oxide_ui::host::trace_stalls() {
                eprintln!("slow step: {what} took {ms:.1} ms");
            }
            if self.1 {
                STEP_TOTALS.with(|totals| {
                    let mut totals = totals.borrow_mut();
                    let i = match totals.iter().position(|t| t.0 == what) {
                        Some(i) => i,
                        None => {
                            totals.push((what, 0.0, 0.0, 0));
                            totals.len() - 1
                        }
                    };
                    let e = &mut totals[i];
                    e.1 += ms as f64;
                    e.2 = e.2.max(ms);
                    e.3 += 1;
                    if e.3 >= 600 {
                        totals.sort_by(|a, b| b.1.total_cmp(&a.1));
                        eprintln!("steps over 600 frames (mean, worst ms):");
                        for (name, sum, worst, n) in totals.iter().filter(|t| t.3 > 0) {
                            eprintln!("  {name:<40} {:.3}  {worst:.2}", sum / *n as f64);
                        }
                        totals.clear();
                    }
                });
            }
            self.0 = Some(std::time::Instant::now());
        }
    }
}

impl Workbench {
    /// Keymap overrides from settings (D-162): the defaults with them
    /// applied, whenever they change; the actions for the Keymap page.
    fn apply_keymap(&mut self, keymap: &mut Keymap, registry: &ActionRegistry) -> bool {
        let defaults = &mut self.keymap_data;
        if defaults
            .as_ref()
            .is_none_or(|d| d.actions.len() != registry.entries.len())
        {
            let mut actions: Vec<(Action, String)> = registry
                .entries
                .iter()
                .map(|e| (e.action.clone(), e.title.to_string()))
                .collect();
            actions.sort_by_key(|a| a.1.to_lowercase());
            actions.dedup_by(|a, b| a.0 == b.0);
            let km = defaults
                .as_ref()
                .map_or_else(|| keymap.clone(), |d| d.defaults.clone());
            *defaults = Some(keymap_page::KeymapData {
                defaults: km,
                actions,
            });
        }
        let overrides = self.settings.keymap();
        if self.keymap_applied.as_ref() == Some(&overrides) {
            return false;
        }
        let Some(d) = &self.keymap_data else {
            return false;
        };
        *keymap = d.defaults.clone();
        keymap_page::apply(keymap, &overrides);
        let changed = self.keymap_applied.is_some() || !overrides.is_empty();
        self.keymap_applied = Some(overrides);
        changed
    }

    /// Pages contributed beside the platform's (languages', profiles',
    /// agents', plugins' and the generated references the app makes):
    /// the docs are built again with them.
    /// `actions`: those only some projects register (profiles'), so pages
    /// can name them whichever profile is active.
    pub fn set_doc_pages(
        &mut self,
        pages: Vec<docs::DocPage>,
        actions: Vec<(Action, String, Option<String>)>,
    ) {
        self.doc_pages = pages;
        self.doc_actions = actions;
        self.doc_pages_version += 1;
    }

    /// The documentation as shown and read by agents now.
    pub fn docs(&self) -> &Rc<docs::Docs> {
        &self.docs
    }

    /// The docs from the keymap in effect (D-431), shown again if the
    /// window's open, and exported for `oxide mcp` off this thread.
    fn build_docs(&mut self, keymap: &Keymap, registry: &ActionRegistry) {
        let mut table = docs::ActionTable::new(keymap, registry);
        table.add_missing(&self.doc_actions);
        let built = docs::assemble(self.doc_pages.clone(), &table, self.settings.defs());
        for (page, what) in &built.unknown {
            eprintln!("docs: {page}: no action for {{{{{what}}}}}");
        }
        self.docs = Rc::new(built);
        self.docs_fresh = true;
        if self.persist
            && let Some(path) = docs::export_path()
        {
            let json = self.docs.to_json();
            std::thread::spawn(move || {
                if let Err(e) = docs::export(&json, &path) {
                    eprintln!("docs: can't write {}: {e}", path.display());
                }
            });
        }
    }

    /// Open the Documentation window (on `page`: `id` or `id#section`).
    pub fn show_docs(&mut self, tree: &mut WidgetTree, page: Option<&str>) {
        if self.docs_window.styler.is_none() {
            self.docs_window.styler = Some(self.syntax.code_styler());
        }
        if self.docs_window.file_icon.is_none() {
            let icons = self.file_icons.clone();
            self.docs_window.file_icon = Some(Rc::new(move |name: &str| {
                language::icon_for_name(&icons.borrow(), name)
            }));
        }
        let docs = self.docs.clone();
        self.docs_window.show(tree, &docs, page);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The debugger evaluates the hovered word with the dotted path before
    /// it (D-179).
    #[test]
    fn the_expression_at_a_word_takes_its_path() {
        let text = "let n = todo.tags.len(); x1 + 2";
        let at = |w: &str| text.find(w).unwrap() + 1;
        let expr = |w: &str| expression_at(text, at(w)).map(|r| &text[r]);
        assert_eq!(expr("tags"), Some("todo.tags"));
        assert_eq!(expr("todo"), Some("todo"));
        assert_eq!(expr("len"), Some("todo.tags.len"));
        assert_eq!(expr("x1"), Some("x1"));
        assert_eq!(
            expression_at(text, text.find('2').unwrap()),
            None,
            "a number isn't"
        );
        assert_eq!(expression_at(text, text.find('=').unwrap()), None);
    }
    use oxide_ui::kit::actions::PROJECT_TOOL_WINDOW;

    fn files() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxide-wb-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, t) in [
            ("a.txt", "alpha\n"),
            ("b.txt", "beta\n"),
            ("c.txt", "gamma\n"),
        ] {
            std::fs::write(dir.join(n), t).unwrap();
        }
        dir
    }

    fn tool(id: &str, anchor: Anchor, open: bool) -> ToolWindow {
        ToolWindow {
            controls: crate::Controls::default(),
            id: id.into(),
            title: id.into(),
            anchor,
            icon: None,
            stripe_label: id[..1].into(),
            keys: None,
            open,
            title_widget: None,
            title_accessory: None,
            content: Box::new(|tree: &mut WidgetTree, _| {
                tree.add(oxide_ui::kit::widgets::TextField::new("focusable"))
            }),
        }
    }

    /// A tool window's header goes over its tree, or over the trees a
    /// body holds when all it shows is trees (D-549: Project with a
    /// profile's views, Structure with its hidden note); not over a body
    /// with something else showing above its tree.
    #[test]
    fn headers_go_over_trees_held_in_a_body() {
        use oxide_ui::tree::{FileTree, Node, TreeView};
        let leaf = || {
            TreeView::new(FileTree {
                root: PathBuf::new(),
                nodes: vec![Node {
                    name: "".into(),
                    parent: 0,
                    children: Vec::new(),
                    is_dir: true,
                    depth: 0,
                    kind: None,
                    unloaded: false,
                }],
            })
        };
        let mut tree = WidgetTree::new();
        let alone = tree.add(leaf());
        assert_eq!(edge_trees(&mut tree, alone), [alone]);
        // Project with an Xcode view: two trees, the second hidden.
        let host = tree.add(Panel::new(Style::default()));
        let files = tree.add_child(host, leaf());
        let xcode = tree.add_child(host, leaf());
        tree.set_hidden(xcode, true);
        assert_eq!(edge_trees(&mut tree, host), [files, xcode]);
        // Structure: a tree and its note, hidden when built.
        let host = tree.add(Panel::new(Style::default()));
        let outline = tree.add_child(host, leaf());
        let note = tree.add_child(host, Panel::new(Style::default()));
        tree.set_hidden(note, true);
        assert_eq!(edge_trees(&mut tree, host), [outline]);
        // A field over a tree: the header stays in the flow.
        let host = tree.add(Panel::new(Style::default()));
        tree.add_child(host, oxide_ui::kit::widgets::TextField::new("filter"));
        tree.add_child(host, leaf());
        assert!(edge_trees(&mut tree, host).is_empty());
    }

    fn bench() -> (WidgetTree, Workbench, PathBuf) {
        let dir = files();
        let mut tree = WidgetTree::new();
        let wb = Workbench::build(
            &mut tree,
            dir.clone(),
            vec![
                tool("project", Anchor::Left, true),
                tool("problems", Anchor::Bottom, false),
            ],
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        (tree, wb, dir)
    }

    /// Run Anything (D-639): a tool's completions follow what's typed,
    /// recent projects are listed and open, Shift+Enter debugs, and the
    /// command lines run are kept with the project.
    #[test]
    fn run_anything_completes_lists_projects_and_keeps_lines() {
        let (mut tree, mut wb, dir) = bench();
        wb.run_anything = vec![profile::RunAnything {
            word: "tool",
            suggestions: Rc::new(Vec::new),
            configuration: |_| None,
            action: None,
            complete: Some(Rc::new(|typed: &str| {
                if typed.starts_with("tool go ") {
                    vec!["tool go fast".into(), "tool go slow".into()]
                } else {
                    vec!["tool go".into(), "tool stop".into()]
                }
            })),
        }];
        wb.anything_recent = vec!["ls -l".into()];
        wb.show_run_anything(&mut tree, "");
        wb.anything_projects = vec![PathBuf::from("/p/other")];
        let labels = |wb: &Workbench, t: &str| -> Vec<String> {
            wb.anything_rows(t).into_iter().map(|r| r.0.label).collect()
        };
        assert_eq!(labels(&wb, ""), ["ls -l", "other"]);
        assert_eq!(
            labels(&wb, "to"),
            ["tool go", "tool stop", "ls -l", "other"]
        );
        assert_eq!(
            labels(&wb, "tool go f"),
            ["tool go fast", "tool go slow", "ls -l", "other"]
        );
        // The popup's rows follow the typing.
        wb.anything.set_typed(&mut tree, "tool go ");
        wb.run_anything_typing(&mut tree);
        assert_eq!(wb.anything_typed, "tool go ");
        // A recent project is one to open.
        assert!(
            matches!(wb.anything_rows("").last(), Some((_, Anything::Project(p))) if p == Path::new("/p/other"))
        );
        wb.anything.close(&mut tree);
        // Kept with the project's state.
        let ws = wb.capture_state(&mut tree);
        assert_eq!(ws.run["anything"], serde_json::json!(["ls -l"]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Steps before launch (D-637): another configuration runs after its
    /// own steps (a chain), a step that would launch one of the chain
    /// again is skipped, each must end with exit code 0, and a failure
    /// ends every launch above it. Commands run in a Run tab of their own.
    /// Running a configuration that's running and doesn't allow multiple
    /// instances asks first (D-642): Cancel leaves it, Stop and Rerun runs
    /// it, "Do not show this dialog in the future" turns the question
    /// off; the title bar's Rerun never asks; one allowing several
    /// instances doesn't either.
    #[test]
    fn running_a_running_configuration_asks_first() {
        let (mut tree, mut wb, dir) = bench();
        let program = |name: &str, parallel: bool| run_configs::RunConfiguration {
            name: name.into(),
            kind: "program".into(),
            values: run_configs::Values::from([("program".to_string(), "true".to_string())]),
            options: run_configs::LaunchOptions {
                parallel,
                ..Default::default()
            },
            ..Default::default()
        };
        wb.run_configs.types = Rc::new(vec![run_configs::program_type()]);
        wb.run_configs.list = vec![program("A", false), program("P", true)];
        let pending = |wb: &Workbench| wb.run.pending_for_tests().len();
        wb.run_configuration("A");
        assert_eq!(pending(&wb), 1, "not running yet: no question");
        // Again while it runs: the question, nothing run yet.
        wb.run_configuration("A");
        wb.poll_rerun_ask(&mut tree);
        assert!(wb.rerun_ask.is_some());
        assert_eq!(pending(&wb), 1);
        // Cancel.
        wb.rerun_ask.as_ref().unwrap().choice.set(Some(1));
        wb.poll_rerun_ask(&mut tree);
        assert!(wb.rerun_ask.is_none());
        assert_eq!(pending(&wb), 1);
        assert!(wb.settings.bool("run.confirm_rerun"));
        // Stop and Rerun, not to be asked again.
        wb.run_configuration("A");
        wb.poll_rerun_ask(&mut tree);
        let a = wb.rerun_ask.as_ref().unwrap();
        a.dont_ask.set(true);
        a.choice.set(Some(0));
        wb.poll_rerun_ask(&mut tree);
        assert_eq!(pending(&wb), 2, "run again");
        assert!(!wb.settings.bool("run.confirm_rerun"));
        // Several instances allowed: never asked.
        wb.settings.set(
            "run.confirm_rerun",
            Some(serde_json::Value::Bool(true)),
            settings::Scope::Global,
        );
        wb.run_configuration("P");
        wb.run_configuration("P");
        wb.poll_rerun_ask(&mut tree);
        assert!(wb.rerun_ask.is_none());
        // The title bar's Rerun: never asked.
        wb.run_configs.selected = Some("A".into());
        wb.run_or_debug(&mut tree, false, false);
        wb.poll_rerun_ask(&mut tree);
        assert!(wb.rerun_ask.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn steps_before_launch_chain_and_fail_together() {
        use run_configs::{BeforeLaunch, RunConfiguration};
        let (mut tree, mut wb, dir) = bench();
        let program = |name: &str, before: Vec<BeforeLaunch>| RunConfiguration {
            name: name.into(),
            kind: "program".into(),
            values: run_configs::Values::from([("program".to_string(), "true".to_string())]),
            before: Some(before),
            ..Default::default()
        };
        wb.run_configs.types = Rc::new(vec![run_configs::program_type()]);
        wb.run_configs.list = vec![
            program("A", vec![BeforeLaunch::Run("B".into())]),
            program(
                "B",
                vec![
                    BeforeLaunch::Run("C".into()),
                    BeforeLaunch::Command("echo hi".into()),
                ],
            ),
            program("C", vec![BeforeLaunch::Run("A".into())]),
        ];
        let pending = |wb: &Workbench| -> Vec<String> {
            wb.run
                .pending_for_tests()
                .into_iter()
                .map(|p| p.0)
                .collect()
        };
        wb.run_configuration("A");
        wb.advance_launch(&mut tree);
        // C's step back to A is a cycle: skipped, C runs first.
        assert_eq!(pending(&wb), ["C"]);
        wb.advance_launch(&mut tree);
        assert_eq!(pending(&wb), ["C"], "B waits for C");
        wb.run.finish_for_tests("C", 0);
        wb.advance_launch(&mut tree);
        assert_eq!(pending(&wb), ["echo hi"], "then B's command, in a tab");
        wb.run.finish_for_tests("echo hi", 0);
        wb.advance_launch(&mut tree);
        assert_eq!(pending(&wb), ["B"]);
        wb.run.finish_for_tests("B", 0);
        wb.advance_launch(&mut tree);
        assert_eq!(pending(&wb), ["A"], "and A last");
        assert_eq!(wb.run_configs.selected.as_deref(), Some("A"));
        assert!(wb.launching.is_empty());
        // C failing ends B's launch and A's.
        wb.run.finish_for_tests("A", 0);
        wb.run_configuration("A");
        wb.advance_launch(&mut tree);
        wb.run.finish_for_tests("C", 1);
        wb.advance_launch(&mut tree);
        assert!(pending(&wb).is_empty());
        assert!(wb.launching.is_empty());
        assert!(
            wb.notice
                .as_deref()
                .is_some_and(|n| n.contains("\u{201c}A\u{201d} didn't launch")),
            "{:?}",
            wb.notice
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Launch options (D-637): the settings page first, then the launch
    /// on OK; the Run window's options go with the run.
    #[test]
    fn a_configuration_can_show_its_page_before_it_launches() {
        use run_configs::{LaunchOptions, RunConfiguration};
        let (mut tree, mut wb, dir) = bench();
        wb.run_configs.types = Rc::new(vec![run_configs::program_type()]);
        wb.run_configs.list = vec![RunConfiguration {
            name: "P".into(),
            kind: "program".into(),
            values: run_configs::Values::from([("program".to_string(), "true".to_string())]),
            options: LaunchOptions {
                show_page: true,
                activate: false,
                focus: true,
                parallel: true,
            },
            ..Default::default()
        }];
        wb.run_configuration("P");
        assert!(wb.run.pending_for_tests().is_empty(), "the page first");
        assert_eq!(wb.launch_editing, Some(("P".to_string(), false)));
        assert!(wb.launch_edit_open);
        // OK there launches it, as the options say.
        assert!(wb.launch_top("P", false, false), "no steps: at once");
        assert_eq!(
            wb.run.pending_for_tests(),
            [(
                "P".to_string(),
                run::StartOptions {
                    activate: false,
                    focus: true,
                    parallel: true
                }
            )]
        );
        let _ = (&mut tree, std::fs::remove_dir_all(&dir));
    }

    /// Mark Directory as (D-382): a mark reaches search's exclusions and
    /// the saved state; unmarking a profile's excluded folder keeps it in;
    /// the menu offers the other kinds and the way back.
    #[test]
    fn folders_are_marked() {
        use oxide_ui::tree::FolderKind;
        let (mut tree, mut wb, dir) = bench();
        std::fs::create_dir_all(dir.join("gen")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        wb.set_excluded(vec!["target".into()]);
        wb.mark_folder(&mut tree, &dir.join("gen"), Some(FolderKind::Excluded));
        assert!(oxide_index::is_excluded("gen", &wb.excluded));
        wb.mark_folder(&mut tree, &dir.join("target"), None);
        assert!(!oxide_index::is_excluded("target", &wb.excluded));
        let saved = wb.capture_state(&mut tree).folders;
        assert_eq!(saved["gen"], "excluded");
        assert_eq!(saved["target"], "none");
        // Marked back to what the profile says: the mark goes.
        wb.mark_folder(&mut tree, &dir.join("target"), Some(FolderKind::Excluded));
        assert!(wb.capture_state(&mut tree).folders.get("target").is_none());
        // The menu: every other kind, then the way back.
        let mut acts = Vec::new();
        let entry = Workbench::mark_rows(&dir.join("gen"), Some(FolderKind::Excluded), &mut acts);
        let oxide_ui::kit::widgets::MenuEntry::Item(row) = entry else {
            panic!("a submenu")
        };
        assert_eq!(row.title, "Mark Directory as");
        assert_eq!(acts.len(), 6, "five kinds and Cancel Exclusion");
        assert_eq!(
            acts.last(),
            Some(&CtxAct::MarkFolder(dir.join("gen"), None))
        );
    }

    /// Dragging a stripe button (D-383): a click still toggles; a drag
    /// shows the preview; dropping by the right edge moves the window
    /// there; dropping at the top of the left stripe puts it first there;
    /// the order is saved.
    #[test]
    fn stripe_buttons_drag_to_move_and_reorder() {
        use winit::event::MouseButton;
        let (mut tree, mut wb, _dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let centre = |tree: &WidgetTree, id: WidgetId| {
            let f = tree.frame(id);
            (f.x + f.w / 2.0, f.y + f.h / 2.0)
        };
        let project = wb.areas[0].windows[0].2;
        let problems = wb.areas[1].windows[0].2;
        // A click: no drag, the toggle goes out.
        let p = centre(&tree, project);
        tree.mouse_down(p, MouseButton::Left, 1);
        tree.mouse_up(p, MouseButton::Left);
        assert!(wb.stripe_clicked.take(), "a click toggles");
        assert!(wb.stripe_drags.borrow().is_empty());
        // Dragged to the right edge: the preview, then the move.
        let main = tree.frame(tree.parent(wb.stripes[0]).unwrap());
        let to = (main.x + main.w - 4.0, main.y + 40.0);
        tree.mouse_down(p, MouseButton::Left, 1);
        tree.mouse_moved((p.0 + 30.0, p.1));
        tree.mouse_moved(to);
        wb.run_stripe_drags(&mut tree);
        let preview = wb.dock_preview.expect("a preview while dragging");
        assert!(tree.is_overlay(preview));
        tree.mouse_up(to, MouseButton::Left);
        wb.run_stripe_drags(&mut tree);
        assert!(!tree.is_overlay(preview), "gone on dropping");
        assert!(!wb.stripe_clicked.take(), "a drag doesn't toggle");
        assert_eq!(
            wb.find_tool_window(&Action::new("toolwindow.project"))
                .map(|(a, _)| a),
            Some(Anchor::Right.index())
        );
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        // Problems dragged to the top of the left stripe: first there.
        let q = centre(&tree, problems);
        let lf = tree.frame(wb.stripes[0]);
        let top = (lf.x + lf.w / 2.0, lf.y + 2.0);
        tree.mouse_down(q, MouseButton::Left, 1);
        tree.mouse_moved((q.0, q.1 - 30.0));
        tree.mouse_moved(top);
        tree.mouse_up(top, MouseButton::Left);
        wb.run_stripe_drags(&mut tree);
        assert_eq!(
            wb.find_tool_window(&Action::new("toolwindow.problems")),
            Some((Anchor::Left.index(), 0))
        );
        assert_eq!(
            wb.group_buttons(&tree, Anchor::Left).first(),
            Some(&problems)
        );
        // Saved in stripe order: problems first on the left, project on
        // the right (after every left one).
        let order = wb.capture_state(&mut tree).stripes;
        assert_eq!(order.first().map(String::as_str), Some("problems"));
        assert!(order.iter().any(|o| o == "project"));
        let right: Vec<&str> = order
            .iter()
            .skip_while(|o| *o != "project")
            .map(String::as_str)
            .collect();
        assert_eq!(right.first(), Some(&"project"));
    }

    /// A dragged button's slot (D-435): the button stays out of its
    /// stripe even when its availability is checked again; moving within
    /// a group moves the slot, and the buttons slide; moving to another
    /// group leaves a slot shrinking there; dropping clears it all.
    #[test]
    fn a_dragged_buttons_slot_moves_within_a_group_and_fades_across() {
        use winit::event::MouseButton;
        let (mut tree, mut wb, _dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let project = wb.areas[0].windows[0].2;
        let f = tree.frame(project);
        let p = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let lf = tree.frame(wb.stripes[0]);
        tree.mouse_down(p, MouseButton::Left, 1);
        tree.mouse_moved((p.0, p.1 + 30.0));
        wb.run_stripe_drags(&mut tree);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(tree.is_hidden(project), "out of its stripe");
        wb.sync_available(&mut tree, &Action::new("toolwindow.project"));
        assert!(tree.is_hidden(project), "still out after a check");
        let (gap, _) = wb.drag_gap.expect("a slot");
        assert!(tree.get_mut_quiet::<stripe::StripeSlot>(gap).is_some());
        assert_eq!(tree.parent(gap), Some(wb.stripes[0]));
        assert!(wb.drag_ghosts.is_empty(), "no slot left behind yet");
        // Within the group: no slot left behind.
        tree.mouse_moved((p.0, p.1 + 2.0));
        wb.run_stripe_drags(&mut tree);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(wb.drag_ghosts.is_empty(), "the slot slides within a group");
        // To the right stripe: a slot shrinks out on the left.
        let main = tree.frame(tree.parent(wb.stripes[0]).unwrap());
        tree.mouse_moved((main.x + main.w - 4.0, lf.y + 10.0));
        wb.run_stripe_drags(&mut tree);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert_eq!(wb.drag_ghosts.len(), 1, "one slot left shrinking");
        let ghost = wb.drag_ghosts[0];
        assert_eq!(tree.parent(ghost), Some(wb.stripes[0]));
        assert_eq!(tree.parent(gap), Some(wb.stripes[1]));
        assert!(
            !wb.group_buttons(&tree, Anchor::Left).contains(&ghost),
            "not a button"
        );
        let to = (main.x + main.w - 4.0, lf.y + 10.0);
        tree.mouse_up(to, MouseButton::Left);
        wb.run_stripe_drags(&mut tree);
        assert!(wb.drag_gap.is_none() && wb.drag_ghosts.is_empty());
        assert!(tree.parent(ghost).is_none() && tree.parent(gap).is_none());
        assert!(!tree.is_hidden(project));
    }

    /// IntelliJ's Right Bottom and Bottom Right (D-394): a button dragged
    /// to the foot of the right stripe goes to Bottom Right, its window
    /// filling the bottom row alone; Right Top and Right Bottom share the
    /// right column; both are remembered.
    #[test]
    fn right_bottom_and_bottom_right_places() {
        use winit::event::MouseButton;
        let (mut tree, mut wb, _dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let mut settle = |tree: &mut WidgetTree| {
            while tree.update(1.0 / 120.0) {
                tree.layout((1200.0, 800.0), 1.0, &mut text);
            }
            tree.layout((1200.0, 800.0), 1.0, &mut text);
        };
        // (The bench registers Problems twice: Terminal is one window.)
        let terminal = Action::new("toolwindow.terminal");
        let button = wb.areas[1]
            .windows
            .iter()
            .find(|w| w.0 == terminal)
            .unwrap()
            .2;
        let f = tree.frame(button);
        let p = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let main = tree.frame(tree.parent(wb.stripes[0]).unwrap());
        let foot = (main.x + main.w - 4.0, main.y + main.h - 10.0);
        tree.mouse_down(p, MouseButton::Left, 1);
        tree.mouse_moved((p.0 + 30.0, p.1));
        tree.mouse_moved(foot);
        wb.run_stripe_drags(&mut tree);
        tree.mouse_up(foot, MouseButton::Left);
        wb.run_stripe_drags(&mut tree);
        assert_eq!(
            wb.find_tool_window(&terminal).map(|(a, _)| a),
            Some(Anchor::BottomRight.index())
        );
        assert_eq!(
            wb.group_buttons(&tree, Anchor::BottomRight),
            vec![button],
            "at the right stripe's foot"
        );
        assert!(!tree.is_hidden(wb.stripes[1]), "the right stripe shows");
        // Shown alone, it fills the bottom row.
        wb.stripe_clicked.set(true);
        perform(&mut wb, &mut tree, &terminal);
        settle(&mut tree);
        assert!(wb.area_visible(&mut tree, 5) && !wb.area_visible(&mut tree, 1));
        let row = tree.frame(wb.areas[1].split);
        let deck = tree.frame(wb.areas[5].deck);
        assert!(deck.w > row.w * 0.8, "fills the row: {deck:?} in {row:?}");
        // Project to Right Top, Structure to Right Bottom: they share the
        // right column, Project above.
        let project = Action::new("toolwindow.project");
        let structure = Action::new("toolwindow.structure");
        wb.move_tool_window(&mut tree, &project, Anchor::Right, false);
        wb.move_tool_window(&mut tree, &structure, Anchor::RightSplit, false);
        for a in [&project, &structure] {
            wb.show_tool_window(&mut tree, a, false);
        }
        settle(&mut tree);
        wb.sync_pairs(&mut tree);
        settle(&mut tree);
        let (t, b) = (tree.frame(wb.areas[2].deck), tree.frame(wb.areas[4].deck));
        assert!(b.y > t.y + t.h, "under it: {t:?} {b:?}");
        assert!((t.h - b.h).abs() <= 1.0, "half each");
        assert_eq!(t.x, b.x);
        let ws = wb.capture_state(&mut tree);
        assert_eq!(
            ws.anchors.get("terminal").map(String::as_str),
            Some("bottom_right")
        );
        assert_eq!(
            ws.anchors.get("structure").map(String::as_str),
            Some("right_split")
        );
        assert_eq!(ws.sizes[4], Some(0.5));
        assert_eq!(ws.shown[5].as_deref(), Some("terminal"));
    }

    /// Dragging a tool window by its header (D-395): over the right
    /// quarter's lower half it goes to Right Bottom; over the editors it
    /// stays; a press that doesn't move is no drag.
    #[test]
    fn tool_windows_drag_by_their_headers() {
        use winit::event::MouseButton;
        let (mut tree, mut wb, _dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let project = Action::new("toolwindow.project");
        wb.show_tool_window(&mut tree, &project, false);
        while tree.update(1.0 / 120.0) {
            tree.layout((1200.0, 800.0), 1.0, &mut text);
        }
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let (a, w) = wb.find_tool_window(&project).unwrap();
        // Its header: the top of the window (over a tree's top, D-223).
        let c = tree.frame(wb.areas[a].windows[w].1);
        let p = (c.x + 120.0, c.y + PANEL_HEADER / 2.0);
        // A press and release in place: nothing.
        tree.mouse_down(p, MouseButton::Left, 1);
        tree.mouse_up(p, MouseButton::Left);
        assert!(wb.stripe_drags.borrow().is_empty());
        // Over the editors: a preview, no place, nothing moves.
        let main = tree.frame(tree.parent(wb.stripes[0]).unwrap());
        let middle = (main.x + main.w / 2.0, main.y + main.h / 3.0);
        tree.mouse_down(p, MouseButton::Left, 1);
        tree.mouse_moved((p.0 + 20.0, p.1));
        tree.mouse_moved(middle);
        wb.run_stripe_drags(&mut tree);
        assert!(wb.dock_preview.is_some(), "the window follows");
        tree.mouse_up(middle, MouseButton::Left);
        wb.run_stripe_drags(&mut tree);
        assert_eq!(wb.find_tool_window(&project).map(|(a, _)| a), Some(a));
        // Over the right quarter, low down: Right Bottom, shown there.
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let to = (main.x + main.w * 0.85, main.y + main.h * 0.6);
        tree.mouse_down(p, MouseButton::Left, 1);
        tree.mouse_moved((p.0 + 20.0, p.1));
        tree.mouse_moved(to);
        tree.mouse_up(to, MouseButton::Left);
        wb.run_stripe_drags(&mut tree);
        assert_eq!(
            wb.find_tool_window(&project).map(|(a, _)| a),
            Some(Anchor::RightSplit.index())
        );
        assert!(
            wb.area_visible(&mut tree, Anchor::RightSplit.index()),
            "still shown"
        );
        assert_eq!(
            wb.capture_state(&mut tree)
                .anchors
                .get("project")
                .map(String::as_str),
            Some("right_split")
        );
    }

    /// Live templates through the keys (D-627): Tab after an abbreviation
    /// where its template applies expands it, its fields filled in with
    /// Tab; elsewhere (a comment) Tab is Tab; ⌘J lists those that apply
    /// and Enter inserts one; ⌥⌘J surrounds the selection; the user's
    /// own template, from the settings, expands too.
    /// The key a template expands with (D-643): its own (Enter, Space,
    /// none), else "By default expand with"; a template turned off
    /// doesn't; two by one name that apply show a list to choose from.
    /// An `enum(…)` field (D-644): reaching it shows its choices, the
    /// field's value selected; the one chosen goes in, its other
    /// occurrence following.
    /// "Reformat according to style" (D-645): a template that reformats
    /// is asked about as it goes in and again when its filling in ends
    /// (its range, moved with the text); one that doesn't, never. The
    /// reformatting's edits keep the field selected.
    /// Surround With (⌥⌘T) lists the live templates that surround there
    /// after the language's own (D-646), "abbr. description", then
    /// Configure Live Templates…; choosing one surrounds the selection.
    #[test]
    fn surround_with_lists_live_templates() {
        use live_templates::{ContextType, EVERYWHERE, LiveTemplatesContribution, parse_xml};
        let (mut tree, mut wb, dir) = bench();
        let xml = r#"<templateSet group="T">
            <template name="wrap" description="wrap it" value="w($SELECTION$)">
                <context><option name="T_CODE" value="true"/></context>
            </template>
            <template name="plain" value="p()">
                <context><option name="T_CODE" value="true"/></context>
            </template>
        </templateSet>"#;
        wb.set_live_templates(vec![LiveTemplatesContribution {
            extensions: vec!["tpl"],
            contexts: vec![ContextType {
                id: "T_CODE",
                title: "Code",
                parent: EVERYWHERE,
            }],
            context_at: Some(std::sync::Arc::new(|_: &str, _: usize| vec!["T_CODE"])),
            templates: parse_xml(xml).unwrap(),
            functions: Vec::new(),
        }]);
        std::fs::write(dir.join("a.tpl"), "x + y\n").unwrap();
        wb.open(&mut tree, &dir.join("a.tpl")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(editor));
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        e.buffer.set_caret(0, false);
        e.buffer.set_caret(5, true);
        perform(&mut wb, &mut tree, &actions::SURROUND_WITH);
        let after = &wb.ctx_actions.as_ref().expect("asked").after;
        let titles: Vec<&str> = after.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["wrap. wrap it", "Configure Live Templates…"]);
        let tag = after[0].tag;
        wb.run_ctx_command(&mut tree, tag);
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text(), "w(x + y)\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reformatting_templates_are_asked_about_twice() {
        use live_templates::{ContextType, EVERYWHERE, LiveTemplatesContribution, parse_xml};
        let (mut tree, mut wb, dir) = bench();
        let xml = r#"<templateSet group="T">
            <template name="rf" value="f($A$);" toReformat="true">
                <variable name="A" expression="" defaultValue="" alwaysStopAt="true"/>
                <context><option name="T_CODE" value="true"/></context>
            </template>
            <template name="nf" value="g($A$);" toReformat="false">
                <variable name="A" expression="" defaultValue="" alwaysStopAt="true"/>
                <context><option name="T_CODE" value="true"/></context>
            </template>
        </templateSet>"#;
        wb.set_live_templates(vec![LiveTemplatesContribution {
            extensions: vec!["tpl"],
            contexts: vec![ContextType {
                id: "T_CODE",
                title: "Code",
                parent: EVERYWHERE,
            }],
            context_at: Some(std::sync::Arc::new(|_: &str, _: usize| vec!["T_CODE"])),
            templates: parse_xml(xml).unwrap(),
            functions: Vec::new(),
        }]);
        std::fs::write(dir.join("a.tpl"), "").unwrap();
        wb.open(&mut tree, &dir.join("a.tpl")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(editor));
        let typed = |tree: &mut WidgetTree, t: &str| {
            tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
                t.into(),
            )));
        };
        typed(&mut tree, "rf");
        perform(&mut wb, &mut tree, &actions::EXPAND_LIVE_TEMPLATE);
        assert_eq!(
            wb.live_templates.take_reformats(&mut tree),
            [(editor, 0..4)]
        );
        typed(&mut tree, "xy");
        assert!(
            wb.live_templates.take_reformats(&mut tree).is_empty(),
            "still filling in"
        );
        // A reformatting's edits: the field stays selected.
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        e.buffer.set_caret(2, false);
        e.buffer.set_caret(4, true);
        e.apply_template_format(vec![(0..0, "  ".into())]);
        assert_eq!(e.buffer.text(), "  f(xy);");
        assert_eq!(e.buffer.selected_range(), 4..6);
        assert!(e.in_template());
        tree.perform_action(&actions::INSERT_TAB);
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert!(!e.in_template());
        assert_eq!(
            wb.live_templates.take_reformats(&mut tree),
            [(editor, 0..8)],
            "when it ends, with the space before it"
        );
        // Not reformatting: never.
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        let n = e.buffer.len_chars();
        e.buffer.set_caret(n, false);
        typed(&mut tree, " nf");
        perform(&mut wb, &mut tree, &actions::EXPAND_LIVE_TEMPLATE);
        assert!(wb.live_templates.take_reformats(&mut tree).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_template_choices_list_and_fill_the_field() {
        use live_templates::{ContextType, EVERYWHERE, LiveTemplatesContribution, parse_xml};
        let (mut tree, mut wb, dir) = bench();
        let xml = r#"<templateSet group="T">
            <template name="vis" value="$V$ fn f() {} // $V$" toReformat="false">
                <variable name="V" expression="enum(&quot;pub&quot;, &quot;pub(crate)&quot;)" defaultValue="" alwaysStopAt="true"/>
                <context><option name="T_CODE" value="true"/></context>
            </template>
        </templateSet>"#;
        wb.set_live_templates(vec![LiveTemplatesContribution {
            extensions: vec!["tpl"],
            contexts: vec![ContextType {
                id: "T_CODE",
                title: "Code",
                parent: EVERYWHERE,
            }],
            context_at: Some(std::sync::Arc::new(|_: &str, _: usize| vec!["T_CODE"])),
            templates: parse_xml(xml).unwrap(),
            functions: Vec::new(),
        }]);
        std::fs::write(dir.join("a.tpl"), "").unwrap();
        wb.open(&mut tree, &dir.join("a.tpl")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(editor));
        tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
            "vis".into(),
        )));
        perform(&mut wb, &mut tree, &actions::EXPAND_LIVE_TEMPLATE);
        wb.live_templates.run_choices(&mut tree, Some(editor));
        let text = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .text()
        };
        assert_eq!(text(&mut tree), "pub fn f() {} // pub");
        let candidates: Vec<WidgetId> = tree
            .overlays()
            .iter()
            .rev()
            .flat_map(|&o| tree.children(o).to_vec())
            .collect();
        let list = candidates
            .into_iter()
            .find(|&c| {
                tree.get_mut_quiet::<oxide_ui::kit::widgets::PopupList>(c)
                    .is_some()
            })
            .expect("the choices");
        let items: Vec<String> = tree
            .get_mut_quiet::<oxide_ui::kit::widgets::PopupList>(list)
            .unwrap()
            .items()
            .iter()
            .map(|i| i.label.clone())
            .collect();
        assert_eq!(items, ["pub", "pub(crate)"]);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.live_templates.run_choices(&mut tree, Some(editor));
        assert_eq!(text(&mut tree), "pub(crate) fn f() {} // pub(crate)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_templates_expand_with_their_keys() {
        use live_templates::{ContextType, EVERYWHERE, LiveTemplatesContribution, parse_xml};
        let (mut tree, mut wb, dir) = bench();
        let xml = r#"<templateSet group="T">
            <template name="en" value="ENTER();" shortcut="ENTER"><context><option name="T_CODE" value="true"/></context></template>
            <template name="sp" value="SPACE();" shortcut="SPACE"><context><option name="T_CODE" value="true"/></context></template>
            <template name="no" value="NONE();" shortcut="NONE"><context><option name="T_CODE" value="true"/></context></template>
            <template name="df" value="DEFAULT();"><context><option name="T_CODE" value="true"/></context></template>
            <template name="off" value="OFF();" deactivated="true"><context><option name="T_CODE" value="true"/></context></template>
            <template name="dup" value="ONE();"><context><option name="T_CODE" value="true"/></context></template>
        </templateSet>"#;
        let mut templates = parse_xml(xml).unwrap();
        let mut other = templates.last().unwrap().clone();
        other.group = "U".into();
        other.text = "TWO();".into();
        templates.push(other);
        wb.set_live_templates(vec![LiveTemplatesContribution {
            extensions: vec!["tpl"],
            contexts: vec![ContextType {
                id: "T_CODE",
                title: "Code",
                parent: EVERYWHERE,
            }],
            context_at: Some(std::sync::Arc::new(|_: &str, _: usize| vec!["T_CODE"])),
            templates,
            functions: Vec::new(),
        }]);
        std::fs::write(dir.join("a.tpl"), "").unwrap();
        wb.open(&mut tree, &dir.join("a.tpl")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(editor));
        let keymap = oxide_ui::kit::Keymap::default_macos();
        let press = |wb: &mut Workbench, tree: &mut WidgetTree, keys: &str| {
            let k = oxide_ui::kit::Keystroke::parse(keys).unwrap();
            for a in keymap.lookup(&k) {
                if tree.perform_action(a).is_some() || wb.perform_action_without_cx(tree, a) {
                    return;
                }
            }
        };
        let typed = |wb: &mut Workbench, tree: &mut WidgetTree, t: &str| {
            for c in t.chars() {
                tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
                    c.to_string(),
                )));
                wb.poll_space_expansion(tree);
            }
        };
        let take = |tree: &mut WidgetTree| {
            let e = tree.get_mut::<EditorView>(editor).unwrap();
            let t = e.buffer.text();
            let n = e.buffer.len_chars();
            e.buffer.set_caret(0, false);
            e.buffer.set_caret(n, true);
            e.buffer.insert("");
            t
        };
        // Enter, its own key; Tab isn't.
        typed(&mut wb, &mut tree, "en");
        press(&mut wb, &mut tree, "tab");
        assert_eq!(take(&mut tree).trim_end(), "en", "not expanded");
        typed(&mut wb, &mut tree, "en");
        press(&mut wb, &mut tree, "enter");
        assert_eq!(take(&mut tree), "ENTER();");
        // Space, its own; other words type their spaces.
        typed(&mut wb, &mut tree, "x sp");
        typed(&mut wb, &mut tree, " ");
        assert_eq!(take(&mut tree), "x SPACE();");
        // None: only from ⌘J.
        typed(&mut wb, &mut tree, "no");
        press(&mut wb, &mut tree, "tab");
        assert_eq!(take(&mut tree).trim_end(), "no", "not expanded");
        // The default: Tab, then Space when the settings say so.
        typed(&mut wb, &mut tree, "df");
        press(&mut wb, &mut tree, "tab");
        assert_eq!(take(&mut tree), "DEFAULT();");
        wb.settings.set(
            live_templates::EXPAND_WITH_KEY,
            Some(serde_json::Value::String("Space".into())),
            settings::Scope::Global,
        );
        wb.sync_space_expansion();
        typed(&mut wb, &mut tree, "df ");
        assert_eq!(take(&mut tree), "DEFAULT();");
        wb.settings.set(
            live_templates::EXPAND_WITH_KEY,
            None,
            settings::Scope::Global,
        );
        wb.sync_space_expansion();
        // Turned off.
        typed(&mut wb, &mut tree, "off");
        press(&mut wb, &mut tree, "tab");
        assert_eq!(take(&mut tree).trim_end(), "off", "not expanded");
        // Two of one name: a list, and the one chosen goes in.
        typed(&mut wb, &mut tree, "dup");
        press(&mut wb, &mut tree, "tab");
        assert!(wb.live_templates.is_open(), "a list to choose from");
        assert_eq!(take_text(&mut tree, editor), "dup");
        oxide_editor::set_space_expansion(None);
        let _ = std::fs::remove_dir_all(&dir);
        fn take_text(tree: &mut WidgetTree, editor: WidgetId) -> String {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .text()
        }
    }

    #[test]
    fn live_templates_expand_by_tab_and_from_the_popups() {
        use live_templates::{ContextType, EVERYWHERE, LiveTemplatesContribution, parse_xml};
        let (mut tree, mut wb, dir) = bench();
        let xml = r#"<templateSet group="T">
            <template name="pd" description="debug" value="dbg($COPY$ = $EXPR$);$END$">
                <variable name="EXPR" expression="" defaultValue="" alwaysStopAt="true"/>
                <variable name="COPY" expression="EXPR" defaultValue="" alwaysStopAt="true"/>
                <context><option name="T_CODE" value="true"/></context>
            </template>
            <template name="pr" description="print" value="print();">
                <context><option name="T_CODE" value="true"/></context>
            </template>
            <template name="wrap" description="wrap" value="w($SELECTION$)">
                <context><option name="T_CODE" value="true"/></context>
            </template>
        </templateSet>"#;
        wb.set_live_templates(vec![LiveTemplatesContribution {
            extensions: vec!["tpl"],
            contexts: vec![ContextType {
                id: "T_CODE",
                title: "Code",
                parent: EVERYWHERE,
            }],
            // Code, but not after `#` (a comment).
            context_at: Some(std::sync::Arc::new(|text: &str, at: usize| {
                let line = text[..at].rsplit('\n').next().unwrap_or("");
                if line.contains('#') {
                    Vec::new()
                } else {
                    vec!["T_CODE"]
                }
            })),
            templates: parse_xml(xml).unwrap(),
            functions: Vec::new(),
        }]);
        std::fs::write(dir.join("a.tpl"), "    \n# \n").unwrap();
        wb.open(&mut tree, &dir.join("a.tpl")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(editor));
        let keymap = oxide_ui::kit::Keymap::default_macos();
        let press = |wb: &mut Workbench, tree: &mut WidgetTree, keys: &str| {
            let k = oxide_ui::kit::Keystroke::parse(keys).unwrap();
            for a in keymap.lookup(&k) {
                if tree.perform_action(a).is_some() || wb.perform_action_without_cx(tree, a) {
                    return;
                }
            }
            panic!("{keys} not handled");
        };
        let typed = |tree: &mut WidgetTree, t: &str| {
            tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
                t.into(),
            )));
        };
        let text = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .text()
        };
        let caret_to = |tree: &mut WidgetTree, at: usize| {
            let e = tree.get_mut::<EditorView>(editor).unwrap();
            e.buffer.set_caret(at, false);
        };
        caret_to(&mut tree, 4);
        typed(&mut tree, "pd");
        press(&mut wb, &mut tree, "tab");
        assert_eq!(text(&mut tree), "    dbg( = );\n# \n");
        typed(&mut tree, "x");
        assert_eq!(text(&mut tree), "    dbg(x = x);\n# \n", "COPY follows");
        press(&mut wb, &mut tree, "tab");
        press(&mut wb, &mut tree, "tab");
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert!(!e.in_template());
        assert_eq!(e.buffer.caret(), 15, "$END$");
        // In a comment: Tab is Tab.
        let end = text(&mut tree).chars().count() - 1;
        caret_to(&mut tree, end);
        typed(&mut tree, "pr");
        press(&mut wb, &mut tree, "tab");
        assert!(text(&mut tree).starts_with("    dbg(x = x);\n# pr"));
        assert!(!text(&mut tree).contains("print"));
        // ⌘J after `p`: `pd` and `pr`, Enter takes the first.
        caret_to(&mut tree, 15);
        typed(&mut tree, " p");
        press(&mut wb, &mut tree, "cmd+j");
        assert!(wb.live_templates.is_open());
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.run_live_templates(&mut tree);
        assert!(text(&mut tree).starts_with("    dbg(x = x); print();\n"));
        // ⌥⌘J around a selection.
        {
            let e = tree.get_mut::<EditorView>(editor).unwrap();
            e.buffer.set_caret(8, false);
            e.buffer.set_caret(9, true);
        }
        press(&mut wb, &mut tree, "cmd+alt+j");
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.run_live_templates(&mut tree);
        assert!(text(&mut tree).starts_with("    dbg(w(x) = x); print();\n"));
        // The user's own, from the settings.
        let mine = live_templates::LiveTemplate {
            group: "User".into(),
            name: "hi".into(),
            text: "hello".into(),
            contexts: [(EVERYWHERE.to_string(), true)].into(),
            ..Default::default()
        };
        wb.settings.set_live_templates(live_templates::to_json(&[
            live_templates::UserEntry::Template(mine),
        ]));
        let user = wb.settings.live_templates();
        wb.live_templates.sync_settings(&user);
        caret_to(&mut tree, 0);
        typed(&mut tree, "hi");
        press(&mut wb, &mut tree, "tab");
        assert!(text(&mut tree).starts_with("hello    dbg"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Settings ▸ Editor ▸ Live Templates (D-628): Save as Live Template
    /// opens it with the selection as a new template; its abbreviation,
    /// text (its variables follow), Skip if defined and contexts change it
    /// in the draft; Duplicate, Remove and Restore Defaults; once applied,
    /// it expands.
    #[test]
    fn live_templates_page_edits_the_users_templates() {
        use live_templates::{ContextType, EVERYWHERE, LiveTemplatesContribution, parse_xml};
        let (mut tree, mut wb, dir) = bench();
        let xml = r#"<templateSet group="T">
            <template name="pr" description="print" value="print($END$);">
                <context><option name="T_CODE" value="true"/></context>
            </template>
        </templateSet>"#;
        wb.set_live_templates(vec![LiveTemplatesContribution {
            extensions: vec!["tpl"],
            contexts: vec![ContextType {
                id: "T_CODE",
                title: "Code",
                parent: EVERYWHERE,
            }],
            context_at: Some(std::sync::Arc::new(|_: &str, _: usize| vec!["T_CODE"])),
            templates: parse_xml(xml).unwrap(),
            functions: Vec::new(),
        }]);
        std::fs::write(dir.join("b.tpl"), "  a $ b\n").unwrap();
        wb.open(&mut tree, &dir.join("b.tpl")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        {
            let e = tree.get_mut::<EditorView>(editor).unwrap();
            e.buffer.set_caret(2, false);
            e.buffer.set_caret(7, true);
        }
        perform(&mut wb, &mut tree, &actions::SAVE_AS_LIVE_TEMPLATE);
        wb.run_settings_dialog(&mut tree);
        wb.run_settings_dialog(&mut tree);
        assert_eq!(
            wb.settings_dialog.page().as_deref(),
            Some(settings_dialog::LIVE_TEMPLATES_PAGE)
        );
        let draft = wb.settings_dialog.draft().unwrap();
        let mut p = wb.live_templates_page.take().expect("the page");
        let t = p.selected().unwrap();
        assert_eq!(
            (t.group.as_str(), t.text.as_str()),
            ("User", "a $$ b"),
            "the selection, its `$` kept"
        );
        assert_eq!(t.contexts, [("T_CODE".to_string(), true)].into());
        let win = wb.settings_dialog.tree(&mut tree).unwrap();
        p.name_for_tests(win, "ab");
        // The text: its variables follow.
        let text_box = p.text_box().unwrap();
        {
            let e = win.get_mut::<EditorView>(text_box).unwrap();
            e.buffer.select_all();
            e.buffer.insert("<$X$ $Y$>$END$");
        }
        p.sync(win);
        p.skip_for_tests(win, "Y", true);
        p.expression_for_tests(win, "Y", "X");
        p.context_for_tests(win, EVERYWHERE, true);
        let t = p.selected().unwrap();
        assert_eq!(
            t.variables
                .iter()
                .map(|v| (v.name.as_str(), v.expression.as_str(), v.always_stop))
                .collect::<Vec<_>>(),
            [("X", "", true), ("Y", "X", false)]
        );
        assert_eq!(t.contexts, [(EVERYWHERE.to_string(), true)].into());
        // In the draft.
        let entries = live_templates::from_json(&draft.borrow().live_templates());
        assert!(entries.contains(&live_templates::UserEntry::Template(t.clone())));
        // Duplicate, then Remove it; Remove the built-in one, then
        // Restore Defaults puts it back and keeps the user's own.
        p.duplicate_for_tests(win);
        assert_eq!(p.selected().unwrap().name, "ab2");
        p.remove_for_tests(win);
        p.select_for_tests(win, "pr");
        p.remove_for_tests(win);
        assert!(!p.templates().iter().any(|t| t.name == "pr"));
        p.restore_for_tests(win);
        let names: Vec<String> = p.templates().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["pr", "ab"]);
        // Applied: `ab` expands, Y following X.
        wb.settings.adopt(&draft.borrow());
        let user = wb.settings.live_templates();
        wb.live_templates.sync_settings(&user);
        tree.set_focus(Some(editor));
        {
            let e = tree.get_mut::<EditorView>(editor).unwrap();
            e.buffer.set_caret(0, false);
            e.buffer.insert("ab");
        }
        perform(&mut wb, &mut tree, &actions::EXPAND_LIVE_TEMPLATE);
        tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
            "q".into(),
        )));
        let text = tree
            .get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .text();
        assert!(text.starts_with("<q q>  a $ b"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The page's IntelliJ parts (D-647): a template's and a group's
    /// checkboxes, Expand with and Reformat, By default expand with, Edit
    /// Template Variables reordering on OK, Copy and Paste as XML into the
    /// selected group, and Apply refused for a duplicate abbreviation.
    #[test]
    fn live_templates_page_options_variables_copy_and_checks() {
        use live_templates::{
            ContextType, EVERYWHERE, ExpandWith, LiveTemplatesContribution, parse_xml,
        };
        use live_templates_page::Req;
        // Copy and Paste: not the user's clipboard.
        oxide_ui::clipboard::stand_in_for_tests();
        let (mut tree, mut wb, dir) = bench();
        let xml = r#"<templateSet group="T">
            <template name="aa" value="$X$ $Y$"><variable name="X" expression="" defaultValue="" alwaysStopAt="true"/><variable name="Y" expression="" defaultValue="" alwaysStopAt="true"/><context><option name="T_CODE" value="true"/></context></template>
            <template name="bb" value="b()"><context><option name="T_CODE" value="true"/></context></template>
        </templateSet>"#;
        wb.set_live_templates(vec![LiveTemplatesContribution {
            extensions: vec!["tpl"],
            contexts: vec![ContextType {
                id: "T_CODE",
                title: "Code",
                parent: EVERYWHERE,
            }],
            context_at: Some(std::sync::Arc::new(|_: &str, _: usize| vec!["T_CODE"])),
            templates: parse_xml(xml).unwrap(),
            functions: Vec::new(),
        }]);
        wb.settings_dialog.show(&mut tree, &wb.settings, true);
        wb.settings_dialog
            .select_page(&mut tree, settings_dialog::LIVE_TEMPLATES_PAGE);
        wb.run_settings_dialog(&mut tree);
        wb.run_settings_dialog(&mut tree);
        let draft = wb.settings_dialog.draft().unwrap();
        let mut p = wb.live_templates_page.take().expect("the page");
        let win = wb.settings_dialog.tree(&mut tree).unwrap();
        let get = |p: &live_templates_page::LiveTemplatesPage, n: &str| {
            p.templates().into_iter().find(|t| t.name == n).unwrap()
        };
        // A template's box, then the group's: all off, then all on.
        let row = p.row_for_tests(None, Some("aa")).unwrap();
        p.ask_for_tests(win, Req::Check(row));
        assert!(get(&p, "aa").deactivated);
        let group = p.row_for_tests(Some("T"), None).unwrap();
        let g = p.row_view_for_tests(group);
        assert_eq!((g.check, g.mixed), (Some(false), true), "some on: mixed");
        p.ask_for_tests(win, Req::Check(group));
        assert!(
            !get(&p, "aa").deactivated && !get(&p, "bb").deactivated,
            "some off: all on"
        );
        p.ask_for_tests(win, Req::Check(group));
        assert!(
            get(&p, "aa").deactivated && get(&p, "bb").deactivated,
            "all on: all off"
        );
        p.ask_for_tests(win, Req::Check(group));
        // Options.
        p.select_for_tests(win, "aa");
        p.ask_for_tests(win, Req::ExpandWith(3));
        p.ask_for_tests(win, Req::Reformat(true));
        let t = get(&p, "aa");
        assert_eq!((t.expand_with, t.reformat), (ExpandWith::Enter, true));
        p.ask_for_tests(win, Req::DefaultExpand(2));
        assert_eq!(
            draft.borrow().text(live_templates::EXPAND_WITH_KEY),
            "Space"
        );
        // Edit Variables: Y up, then OK.
        p.ask_for_tests(win, Req::EditVariables);
        p.ask_for_tests(win, Req::MoveVar(1, true));
        let (choice, vars) = p.vars_dialog_for_tests().expect("the dialog");
        assert_eq!(
            vars.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
            ["Y", "X"]
        );
        assert_eq!(
            get(&p, "aa")
                .variables
                .iter()
                .map(|v| v.name.as_str())
                .collect::<Vec<_>>(),
            ["X", "Y"],
            "not before OK"
        );
        choice.set(Some(0));
        p.sync(win);
        assert_eq!(
            get(&p, "aa")
                .variables
                .iter()
                .map(|v| v.name.as_str())
                .collect::<Vec<_>>(),
            ["Y", "X"]
        );
        assert_eq!(
            live_templates::variable_names(&get(&p, "aa")),
            ["Y", "X"],
            "Tab order"
        );
        // Copy and Paste: a second `aa` in the group becomes `aa1`.
        p.ask_for_tests(win, Req::Copy);
        let copied = oxide_ui::clipboard::get().unwrap();
        assert!(copied.starts_with("<template name=\"aa\""), "{copied}");
        p.ask_for_tests(win, Req::Paste);
        let names: Vec<String> = p.templates().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["aa", "bb", "aa1"]);
        assert_eq!(get(&p, "aa1").text, "$X$ $Y$");
        // A duplicate abbreviation: Apply refused, the message shown.
        p.select_for_tests(win, "aa1");
        p.name_for_tests(win, "bb");
        wb.live_templates_page = Some(p);
        let problem = wb.settings_dialog.validator.as_ref().unwrap()(&draft.borrow());
        assert_eq!(
            problem,
            Some((
                settings_dialog::LIVE_TEMPLATES_PAGE.to_string(),
                "Duplicate `bb` live templates in T group".to_string()
            ))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn perform(wb: &mut Workbench, tree: &mut WidgetTree, a: &Action) {
        // As KitWindow does: the tree's responder chain, then the delegate.
        if tree.perform_action(a).is_none() {
            assert!(wb.perform_action_without_cx(tree, a), "{a} handled");
        }
    }

    /// Switching profiles live (D-345): Automatic makes every profile
    /// that fits active; choosing one keeps only its windows, actions,
    /// settings, excluded folders and tasks; switching back restores them.
    #[test]
    fn profiles_switch_live_in_place() {
        use crate::profile::{Contributions, ProfileParts};
        struct Task;
        impl BackgroundTask for Task {
            fn start(&mut self, _: oxide_ui::Waker) {}
            fn poll(&mut self, _: &mut WidgetTree) -> Option<String> {
                None
            }
        }
        let part = |id: &'static str, window: &str, excluded: &'static str| ProfileParts {
            id,
            name: id,
            detected: true,
            contributions: Contributions {
                actions: vec![(
                    Action::new(Box::leak(format!("{id}.sync").into_boxed_str())),
                    "Sync".into(),
                    None,
                )],
                tasks: vec![Box::new(Task)],
                excluded_dirs: vec![excluded],
                settings: vec![settings::SettingDef::bool(
                    Box::leak(format!("{id}.on").into_boxed_str()),
                    "On",
                    "Languages & Frameworks",
                    true,
                )],
                ..Default::default()
            },
            windows: vec![Action(format!("toolwindow.{window}").into())],
            views: Vec::new(),
            started: false,
        };
        let (mut tree, mut wb, dir) = bench();
        wb.set_profiles(
            &mut tree,
            vec![
                part("one", "problems", "out"),
                part("two", "project", "build"),
            ],
            profiles::Base {
                excluded: vec![".git".into()],
                icons: Vec::new(),
                servers: Vec::new(),
                configs: Vec::new(),
            },
            Box::new(|_, _| {}),
        );
        let problems = Action::new("toolwindow.problems");
        let project = Action::new("toolwindow.project");
        assert_eq!(wb.active_profiles(), ["one", "two"], "Automatic: both fit");
        assert_eq!(wb.tasks.len(), 2);
        assert!(wb.validate_action(&problems) && wb.validate_action(&project));
        assert_eq!(wb.excluded, [".git", "out", "build"]);
        assert!(wb.settings.def("two.on").is_some());
        // "two" alone.
        wb.settings.set(
            profiles::SETTING,
            Some(serde_json::json!("two")),
            settings::Scope::Project,
        );
        wb.run_profiles(&mut tree);
        assert_eq!(wb.active_profiles(), ["two"]);
        assert_eq!(wb.tasks.len(), 1, "one's task parked");
        assert!(!wb.validate_action(&problems), "one's window hidden");
        assert!(wb.validate_action(&project));
        assert!(!wb.validate_action(&Action::new("one.sync")));
        assert!(wb.validate_action(&Action::new("two.sync")));
        assert_eq!(wb.excluded, [".git", "build"]);
        assert!(
            wb.settings.def("one.on").is_none(),
            "its settings undeclared"
        );
        // The picker chose Automatic again: everything back.
        wb.profile_asked.set(Some(0));
        wb.run_profiles(&mut tree);
        assert_eq!(wb.active_profiles(), ["one", "two"]);
        assert_eq!(wb.tasks.len(), 2);
        assert!(wb.validate_action(&problems));
        assert!(wb.settings.def("one.on").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tabs_open_switch_and_close_keeping_one_editor_shown() {
        let (mut tree, mut wb, dir) = bench();
        for n in ["a.txt", "b.txt", "c.txt"] {
            wb.open(&mut tree, &dir.join(n)).unwrap();
        }
        assert_eq!(wb.editors.docs.len(), 3);
        assert_eq!(wb.editors.selected, Some(2));
        let shown = |tree: &WidgetTree, wb: &Workbench| {
            wb.editors
                .docs
                .iter()
                .filter(|d| !tree.is_hidden(d.editor))
                .count()
        };
        assert_eq!(shown(&tree, &wb), 1);
        // Re-opening selects the existing tab.
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        assert_eq!((wb.editors.docs.len(), wb.editors.selected), (3, Some(0)));
        perform(&mut wb, &mut tree, &NEXT_TAB);
        assert_eq!(wb.editors.selected, Some(1));
        perform(&mut wb, &mut tree, &PREVIOUS_TAB);
        perform(&mut wb, &mut tree, &PREVIOUS_TAB);
        assert_eq!(wb.editors.selected, Some(2), "wraps around");
        assert_eq!(
            tree.focused(),
            Some(wb.editors.docs[2].editor),
            "the shown editor has focus"
        );
        // Edit, then close: autosaved.
        tree.get_mut::<EditorView>(wb.editors.docs[2].editor)
            .unwrap()
            .buffer
            .insert("edited ");
        perform(&mut wb, &mut tree, &CLOSE_TAB);
        assert_eq!(
            std::fs::read_to_string(dir.join("c.txt")).unwrap(),
            "edited gamma\n"
        );
        assert_eq!(wb.editors.docs.len(), 2);
        assert_eq!(shown(&tree, &wb), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// IntelliJ's sizes, then compact mode's, and back (D-188).
    #[test]
    fn compact_mode_resizes_the_stripes_and_islands() {
        let (mut tree, mut wb, _dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let measure =
            |tree: &mut WidgetTree, text: &mut oxide_render::TextSystem, wb: &Workbench| {
                tree.layout((1200.0, 800.0), 1.0, text);
                let stripe = tree.frame(wb.stripes[0]);
                let button = tree.frame(tree.children(wb.stripes[0])[0]);
                let deck = tree.frame(wb.areas[0].deck);
                (stripe.w, (button.w, button.h), deck.x)
            };
        assert_eq!(
            measure(&mut tree, &mut text, &wb),
            (40.0, (37.0, 40.0), 40.0),
            "a 37×40 button, half the 6 px gap, the island"
        );
        perform(&mut wb, &mut tree, &TOGGLE_COMPACT);
        wb.run_settings(&mut tree);
        assert!(theme::compact());
        assert_eq!(
            measure(&mut tree, &mut text, &wb),
            (34.0, (32.0, 32.0), 34.0),
            "a 32 px button, half the 4 px gap"
        );
        assert_eq!(oxide_ui::tree::row_height(), 22.0);
        perform(&mut wb, &mut tree, &TOGGLE_COMPACT);
        wb.run_settings(&mut tree);
        assert_eq!(
            measure(&mut tree, &mut text, &wb),
            (40.0, (37.0, 40.0), 40.0)
        );
    }

    /// How editors look (D-589): the font settings become a family list
    /// (choice, fallback, default) and ligatures; the zoom actions change
    /// every editor's size within its bounds, Reset puts it back, and the
    /// status bar says the size.
    #[test]
    fn editor_font_settings_and_zoom() {
        use serde_json::Value;
        let (mut tree, mut wb, dir) = bench();
        use settings::Scope;
        wb.settings.set(
            "editor.font.family",
            Some(Value::from("Menlo")),
            Scope::Global,
        );
        wb.settings.set(
            "editor.font.ligatures",
            Some(Value::Bool(false)),
            Scope::Global,
        );
        wb.settings.set(
            "editor.line_numbers",
            Some(Value::Bool(false)),
            Scope::Global,
        );
        wb.apply_settings(&mut tree);
        assert_eq!(wb.look.family, format!("Menlo, {}", theme::MONO_FONT));
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.sync_minimap(&mut tree);
        let a = wb.editors.active().unwrap().editor;
        let size = |tree: &mut WidgetTree| tree.get_mut::<EditorView>(a).unwrap().font_size();
        assert_eq!(size(&mut tree), 13.0);
        perform(&mut wb, &mut tree, &actions::INCREASE_FONT_SIZE);
        perform(&mut wb, &mut tree, &actions::INCREASE_FONT_SIZE);
        assert_eq!(size(&mut tree), 15.0);
        assert!(wb.notice.as_deref().is_some_and(|n| n.contains("15 pt")));
        for _ in 0..100 {
            perform(&mut wb, &mut tree, &actions::DECREASE_FONT_SIZE);
        }
        assert_eq!(size(&mut tree), ZOOM_SIZES.0, "no smaller than that");
        perform(&mut wb, &mut tree, &actions::RESET_FONT_SIZE);
        assert_eq!(size(&mut tree), 13.0);
        assert!(!wb.validate_action(&actions::RESET_FONT_SIZE));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Custom Folding… (D-590): the file's regions listed by name; Enter
    /// goes to the one chosen.
    #[test]
    fn custom_folding_lists_the_regions() {
        let (mut tree, mut wb, dir) = bench();
        let f = dir.join("r.txt");
        std::fs::write(
            &f,
            "/* region One */\na\n/* endregion */\n/* region Two */\nb\n/* endregion */\n",
        )
        .unwrap();
        wb.open(&mut tree, &f).unwrap();
        perform(&mut wb, &mut tree, &actions::GOTO_CUSTOM_REGION);
        assert_eq!(
            wb.list_popup.as_ref().unwrap().1,
            [(f.clone(), Some(0)), (f.clone(), Some(3))]
        );
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.run_list_popup(&mut tree);
        let e = wb.editors.active().unwrap().editor;
        let b = &tree.get_mut::<EditorView>(e).unwrap().buffer;
        assert_eq!(b.char_to_line_col(b.caret()).0, 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Zoom IDE and Sync with OS (D-591): the zoom actions step through
    /// the setting's values and set the UI's zoom, Reset goes back to
    /// 100%; synced, the theme is the preferred light or dark one as the
    /// system's appearance says.
    #[test]
    fn zoom_ide_and_the_theme_following_the_system() {
        use serde_json::Value;
        use settings::Scope;
        let (mut tree, mut wb, dir) = bench();
        perform(&mut wb, &mut tree, &actions::ZOOM_IDE_IN);
        assert_eq!(wb.settings.text("appearance.zoom"), "110");
        assert_eq!(oxide_ui::zoom::zoom(), 1.1);
        perform(&mut wb, &mut tree, &actions::ZOOM_IDE_OUT);
        perform(&mut wb, &mut tree, &actions::ZOOM_IDE_OUT);
        assert_eq!(wb.settings.text("appearance.zoom"), "90");
        perform(&mut wb, &mut tree, &actions::ZOOM_IDE_RESET);
        assert_eq!(oxide_ui::zoom::zoom(), 1.0);
        // Synced with the system.
        wb.settings
            .set("appearance.sync_os", Some(Value::Bool(true)), Scope::Global);
        theme::set_system_dark(false);
        wb.apply_settings(&mut tree);
        assert_eq!(wb.theme_name, "Light");
        theme::set_system_dark(true);
        wb.apply_theme(&mut tree, false);
        assert_eq!(wb.theme_name, "Dark");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The colour scheme page's asks (D-592), in a themes folder of the
    /// test's own: a colour changed on a built-in makes a copy and uses
    /// it; a style, restore, rename and delete act on that copy.
    #[test]
    fn colour_scheme_asks_edit_theme_files() {
        use color_scheme_page::Ask;
        let (mut tree, mut wb, dir) = bench();
        let themes_dir = dir.join("themes");
        themes::TEST_DIR.with(|d| *d.borrow_mut() = Some(themes_dir.clone()));
        wb.apply_theme(&mut tree, true);
        assert_eq!(wb.theme_name, "Dark");
        let red = oxide_render::Color::hex(0xff0000);
        wb.scheme_ask(&mut tree, Ask::Color("editor.selection".into(), Some(red)))
            .unwrap();
        assert_eq!(wb.theme_name, "Dark copy", "a built-in is copied first");
        assert_eq!(theme::EDITOR_SELECTION.get(), red, "applied");
        let bold = theme::SyntaxStyle {
            bold: true,
            ..Default::default()
        };
        wb.scheme_ask(&mut tree, Ask::Syntax("keyword".into(), Some(bold)))
            .unwrap();
        assert_eq!(
            themes::find("Dark copy").syntax("keyword"),
            Some(Some(bold))
        );
        wb.scheme_ask(&mut tree, Ask::RestoreDefaults).unwrap();
        assert_ne!(theme::EDITOR_SELECTION.get(), red);
        wb.scheme_ask(&mut tree, Ask::Rename("Mine".into()))
            .unwrap();
        assert_eq!(wb.theme_name, "Mine");
        assert!(
            themes_dir.join("dark-copy.toml").exists(),
            "renamed in place"
        );
        wb.scheme_ask(&mut tree, Ask::Delete).unwrap();
        assert_eq!(wb.theme_name, "Dark");
        assert!(!themes_dir.join("dark-copy.toml").exists());
        themes::TEST_DIR.with(|d| *d.borrow_mut() = None);
        themes::reload();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The colour scheme page (D-592): its rows (syntax first, then every
    /// colour key), filtered by search words; a row selected shows its
    /// well; a colour asked for the selected key.
    #[test]
    fn the_colour_scheme_page_lists_and_asks() {
        let dark = theme::builtin("Dark").unwrap();
        let all = color_scheme_page::rows(dark, "");
        assert!(all[0].key.starts_with("syntax."));
        assert!(all.iter().any(|r| r.key == "editor.selection"));
        let found = color_scheme_page::rows(dark, "editor sel");
        assert!(
            found
                .iter()
                .all(|r| r.key.starts_with("editor.") && r.key.contains("sel"))
        );
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let styler: oxide_ui::kit::widgets::CodeStyler = Rc::new(|_: &str, _: &str| Vec::new());
        let demos = [language::SchemeDemo {
            language: "x",
            title: "X",
            text: "let a = 1;\nlet b = 2;",
        }];
        let mut page = color_scheme_page::ColorSchemePage::build(
            &mut tree,
            root,
            dark,
            vec!["Dark".into(), "Light".into()],
            &demos,
            styler,
        );
        tree.layout((900.0, 700.0), 1.0, &mut oxide_render::TextSystem::new());
        let i = page
            .shown_rows()
            .iter()
            .position(|r| r.key == "editor.selection")
            .unwrap();
        // Select it as the list would.
        page.select_for_tests(i);
        assert!(page.sync(&mut tree).is_empty());
        assert_eq!(page.selected(), Some("editor.selection"));
        // Its pane drawn: the well and the way back to the base.
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 700.0), 1.0, &mut text);
        tree.paint(&mut oxide_render::Scene::new(1.0), &mut text);
        let red = oxide_render::Color::hex(0xff0000);
        page.color_for_tests(red);
        assert_eq!(
            page.sync(&mut tree),
            [color_scheme_page::Ask::Color(
                "editor.selection".into(),
                Some(red)
            )]
        );
    }

    /// Saving (D-593): trailing spaces go from changed lines (not the
    /// caret's, not a Markdown file's); with Actions on Save on and no
    /// server to ask, files are still saved, as they are. Optimize Imports
    /// and Reformat File say there's no server.
    #[test]
    fn saving_strips_spaces_and_runs_actions_on_save() {
        use serde_json::Value;
        use settings::Scope;
        let (mut tree, mut wb, dir) = bench();
        std::fs::write(dir.join("n.md"), "x\n").unwrap();
        wb.apply_settings(&mut tree);
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let a = wb.editors.active().unwrap().editor;
        {
            let e = tree.get_mut::<EditorView>(a).unwrap();
            e.buffer.set_caret(5, false);
            e.buffer.insert("  \nmore  ");
            // On the last (empty) line: neither changed line is the caret's.
            let end = e.buffer.len_chars();
            e.buffer.set_caret(end, false);
        }
        perform(&mut wb, &mut tree, &actions::SAVE_ALL);
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "alpha\nmore\n"
        );
        wb.open(&mut tree, &dir.join("n.md")).unwrap();
        let n = wb.editors.active().unwrap().editor;
        tree.get_mut::<EditorView>(n)
            .unwrap()
            .buffer
            .insert("line  ");
        perform(&mut wb, &mut tree, &actions::SAVE_ALL);
        assert_eq!(
            std::fs::read_to_string(dir.join("n.md")).unwrap(),
            "line  x\n",
            "kept in Markdown"
        );
        // Actions on Save, no server: saved as they are once the run goes.
        wb.settings
            .set("save.reformat", Some(Value::Bool(true)), Scope::Global);
        wb.settings.set(
            "save.optimize_imports",
            Some(Value::Bool(true)),
            Scope::Global,
        );
        tree.get_mut::<EditorView>(n).unwrap().buffer.insert("y");
        perform(&mut wb, &mut tree, &actions::SAVE_ALL);
        assert!(wb.format_run.is_some(), "a run, before saving");
        wb.run_formats(&mut tree);
        assert!(wb.format_run.is_none());
        assert_eq!(
            std::fs::read_to_string(dir.join("n.md")).unwrap(),
            "line  yx\n"
        );
        perform(&mut wb, &mut tree, &actions::OPTIMIZE_IMPORTS);
        wb.run_formats(&mut tree);
        assert!(
            wb.notice
                .as_deref()
                .is_some_and(|n| n.contains("No language server"))
        );
        perform(&mut wb, &mut tree, &actions::REFORMAT_FILE);
        let d = wb.reformat_dialog.as_ref().unwrap();
        d.choose_for_tests(0);
        wb.run_reformat_dialog(&mut tree);
        wb.run_formats(&mut tree);
        assert_eq!(wb.notice.as_deref(), Some("No formatter for this file"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Optimize Imports' action (D-593): a language's title, else the
    /// standard kind; never a disabled one.
    #[test]
    fn the_imports_action_by_title_or_kind() {
        let act = |title: &str, kind: &str, disabled: bool| oxide_lsp::CodeAction {
            title: title.into(),
            kind: Some(kind.into()),
            disabled: disabled.then(|| "no".into()),
            preferred: false,
            edit: None,
            raw: serde_json::Value::Null,
            server: 0,
        };
        let all = vec![
            act("Remove all unused imports", "quickfix", false),
            act("Organize Imports", "source.organizeImports", false),
        ];
        assert_eq!(
            analysis::imports_action(all.clone(), Some("Remove all unused imports"))
                .unwrap()
                .title,
            "Remove all unused imports"
        );
        assert_eq!(
            analysis::imports_action(all, None).unwrap().title,
            "Organize Imports"
        );
        assert!(
            analysis::imports_action(
                vec![act("Organize Imports", "source.organizeImports", true)],
                None
            )
            .is_none()
        );
        let langs = [language::ImportsContribution {
            extensions: vec!["rs"],
            title: "Remove all unused imports",
            add: &["Import `"],
        }];
        assert_eq!(
            language::imports_title(&langs, Path::new("a.rs")),
            Some("Remove all unused imports")
        );
        assert_eq!(language::imports_title(&langs, Path::new("a.ts")), None);
    }

    /// Select Imports to Add (D-606): offers for pasted code open the
    /// dialog with each ticked; OK approves those still ticked.
    #[test]
    fn pasted_imports_dialog_approves_those_ticked() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        let p0 = oxide_lsp::Position {
            line: 0,
            character: 0,
        };
        for n in ["VecDeque", "BTreeMap"] {
            wb.auto_import.offer_for_tests(
                editor,
                auto_import::Offer {
                    name: n.into(),
                    title: format!("Import `std::collections::{n}`"),
                    range: oxide_lsp::Range { start: p0, end: p0 },
                    version: 0,
                },
            );
        }
        wb.run_import_dialog(&mut tree);
        let (_, d, offers) = wb.import_dialog.as_ref().expect("the dialog");
        assert_eq!(offers.len(), 2);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        oxide_ui::kit::view::flush(&mut tree);
        assert_eq!(d.ticked(), [0, 1], "all ticked");
        d.untick_for_tests(0);
        d.choose_for_tests(0);
        wb.run_import_dialog(&mut tree);
        assert!(wb.import_dialog.is_none());
        assert!(wb.auto_import.approved(editor, "BTreeMap"));
        assert!(!wb.auto_import.approved(editor, "VecDeque"));
    }

    /// A language moving `.mv` files (D-612): its module file `lib.mv`
    /// beside them declares them; the plan counts the references to the
    /// declaration, finds a problem, and moves them.
    fn files_mover() -> language::MoveContribution {
        language::MoveContribution {
            extensions: vec!["mv"],
            items_at: |_, _| Vec::new(),
            items_in: |_, _| Vec::new(),
            name_at: |_, _| None,
            new_target: |_, _| Err("no".into()),
            plan: |_| Err("no".into()),
            files_title: "Move (Mv)",
            files_start: |paths, _| {
                paths
                    .iter()
                    .all(|p| p.extension().is_some_and(|e| e == "mv"))
                    .then(|| language::MoveFilesStart {
                        elements: paths.to_vec(),
                        decls: vec![(paths[0].with_file_name("lib.mv"), 4)],
                    })
            },
            file_refs: None,
            plan_files: |r| {
                let lib = r.paths[0].with_file_name("lib.mv");
                let n = (r.refs)(&lib, 4).len();
                let moves = r
                    .paths
                    .iter()
                    .map(|p| (p.clone(), r.target.join(p.file_name().unwrap())))
                    .collect();
                if r.target.ends_with("outside") {
                    return Ok(language::MoveFilesOutcome {
                        question: Some("Not in the tree. Continue?".into()),
                        moves,
                        ..Default::default()
                    });
                }
                Ok(language::MoveFilesOutcome {
                    question: None,
                    conflicts: vec!["A problem".into()],
                    files: vec![(lib, format!("mod x; // {n} refs\n"))],
                    moves,
                })
            },
        }
    }

    /// Move for files (D-612): F6's dialog (the language's title, the
    /// file's folder); the declaration's references found; Problems
    /// Detected, Continue; the edit made and the file moved, its tab
    /// following it.
    #[test]
    fn move_files_asks_references_confirms_and_moves() {
        let (mut tree, mut wb, dir) = bench();
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let x = src.join("x.mv");
        let lib = src.join("lib.mv");
        std::fs::write(&x, "fn x\n").unwrap();
        std::fs::write(&lib, "mod x;\n").unwrap();
        wb.open(&mut tree, &x).unwrap();
        wb.moves = vec![files_mover()];
        wb.start_move_files(&mut tree, vec![x.clone()]);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        oxide_ui::kit::view::flush(&mut tree);
        let Some(FilesFlow::Open { dialog, mover, .. }) = &wb.files_flow else {
            panic!("the dialog")
        };
        assert!(mover.is_some(), "the language moves it");
        assert_eq!(dialog.answer().target, "src", "its folder");
        assert!(dialog.answer().search_references);
        dialog.target_for_tests("src/sub");
        dialog.choose_for_tests(0);
        // No server here: the references are given as if asked.
        wb.run_move_files(&mut tree);
        let Some(FilesFlow::Confirm { question, .. }) = &wb.files_flow else {
            panic!("problems")
        };
        assert!(!question);
        wb.files_flow = None;
        wb.files_flow = Some(FilesFlow::Finding(FilesFind {
            paths: vec![x.clone()],
            mover: 0,
            target: src.join("sub"),
            search: true,
            open: false,
            asks: vec![(lib.clone(), 4, 0, 77)],
            refs: Vec::new(),
        }));
        let loc = serde_json::json!([{ "uri": oxide_lsp::path_to_uri(&lib), "range": {
            "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 5 } } }]);
        wb.analysis.answers.push((0, 77, Some(loc)));
        wb.run_move_files(&mut tree);
        let Some(FilesFlow::Confirm {
            choice,
            outcome,
            question,
            ..
        }) = &wb.files_flow
        else {
            panic!("problems")
        };
        assert!(!question);
        assert_eq!(outcome.conflicts, vec!["A problem".to_string()]);
        assert_eq!(outcome.files[0].1, "mod x; // 1 refs\n");
        choice.set(Some(0));
        wb.run_move_files(&mut tree);
        assert!(wb.files_flow.is_none());
        let moved = src.join("sub/x.mv");
        assert!(moved.is_file() && !x.exists(), "moved");
        assert_eq!(std::fs::read_to_string(&lib).unwrap(), "mod x; // 1 refs\n");
        assert_eq!(
            wb.editors.active().map(|d| d.path.clone()),
            Some(moved),
            "its tab followed it"
        );
    }

    /// The language's question (not in the module tree): OK moves the
    /// files and changes nothing else. Files no language moves, and
    /// Search for references off, move as any file does.
    #[test]
    fn move_files_question_and_plain_moves() {
        let (mut tree, mut wb, dir) = bench();
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let x = src.join("x.mv");
        let lib = src.join("lib.mv");
        std::fs::write(&x, "fn x\n").unwrap();
        std::fs::write(&lib, "mod x;\n").unwrap();
        wb.moves = vec![files_mover()];
        let mut text = oxide_render::TextSystem::new();
        let mut answer = |wb: &mut Workbench, tree: &mut WidgetTree, path: &Path, to: &str| {
            wb.start_move_files(tree, vec![path.to_path_buf()]);
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            oxide_ui::kit::view::flush(tree);
            let Some(FilesFlow::Open { dialog, .. }) = &wb.files_flow else {
                panic!("the dialog")
            };
            dialog.target_for_tests(to);
            dialog.choose_for_tests(0);
            wb.run_move_files(tree);
        };
        answer(&mut wb, &mut tree, &x, "outside");
        let Some(FilesFlow::Confirm {
            choice, question, ..
        }) = &wb.files_flow
        else {
            panic!("the question")
        };
        assert!(question);
        choice.set(Some(0));
        wb.run_move_files(&mut tree);
        assert!(dir.join("outside/x.mv").is_file(), "moved");
        assert_eq!(
            std::fs::read_to_string(&lib).unwrap(),
            "mod x;\n",
            "unchanged"
        );
        // Dropped on a folder: the dialog, that folder filled in.
        let y = src.join("y.mv");
        std::fs::write(&y, "fn y\n").unwrap();
        wb.move_into(&mut tree, vec![y.clone()], dir.join("lib"));
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        oxide_ui::kit::view::flush(&mut tree);
        let Some(FilesFlow::Open { dialog, .. }) = &wb.files_flow else {
            panic!("the dialog")
        };
        assert_eq!(dialog.answer().target, "lib");
        dialog.choose_for_tests(1);
        wb.run_move_files(&mut tree);
        assert!(wb.files_flow.is_none() && y.exists(), "cancelled");
        // Not the language's: IntelliJ's plain move.
        let t = src.join("notes.txt");
        std::fs::write(&t, "hi\n").unwrap();
        answer(&mut wb, &mut tree, &t, "docs");
        assert!(wb.files_flow.is_none());
        assert_eq!(
            std::fs::read_to_string(dir.join("docs/notes.txt")).unwrap(),
            "hi\n"
        );
        assert!(!t.exists());
        // A file of the same name there (D-649): IntelliJ's question;
        // Skip leaves both where they are.
        let n = src.join("notes.txt");
        std::fs::write(&n, "new\n").unwrap();
        answer(&mut wb, &mut tree, &n, "docs");
        let Some(FilesFlow::Exists { choice, .. }) = &wb.files_flow else {
            panic!("the question")
        };
        let message: Vec<String> = {
            let FilesFlow::Exists { overlay, .. } = wb.files_flow.as_ref().unwrap() else {
                unreachable!()
            };
            let mut out = Vec::new();
            let mut stack = vec![*overlay];
            while let Some(w) = stack.pop() {
                if let Some(l) = tree.get_mut_quiet::<oxide_ui::kit::widgets::Label>(w) {
                    out.push(l.text().to_string());
                }
                stack.extend(tree.children(w).to_vec());
            }
            out
        };
        assert!(
            message.iter().any(
                |m| m.starts_with("File \u{2018}notes.txt\u{2019} already exists in directory")
            ),
            "{message:?}"
        );
        choice.set(Some(1));
        wb.run_move_files(&mut tree);
        assert!(wb.files_flow.is_none());
        assert_eq!(std::fs::read_to_string(&n).unwrap(), "new\n", "skipped");
        assert_eq!(
            std::fs::read_to_string(dir.join("docs/notes.txt")).unwrap(),
            "hi\n"
        );
    }

    /// Move (D-611): F6 to the dialog with the caret's item ticked; the
    /// references found; Preview's Find tab; Do Refactor writing each file
    /// and making the new one.
    #[test]
    fn move_asks_references_previews_and_applies() {
        let (mut tree, mut wb, dir) = bench();
        let a = dir.join("a.mv");
        std::fs::write(&a, "item one\nitem two\nuse one\n").unwrap();
        wb.open(&mut tree, &a).unwrap();
        wb.moves = vec![language::MoveContribution {
            extensions: vec!["mv"],
            items_at: |text, ranges| {
                text.match_indices("item ")
                    .map(|(i, _)| i)
                    .filter(|i| ranges.iter().any(|r| *i <= r.start && r.start <= i + 8))
                    .collect()
            },
            items_in: |text, _| {
                text.match_indices("item ")
                    .map(|(i, _)| language::MoveNode {
                        label: text[i..].lines().next().unwrap().to_string(),
                        at: Some(i),
                        children: Vec::new(),
                    })
                    .collect()
            },
            name_at: |_, at| Some(at + 5),
            new_target: |path, _| Ok(vec![(path.to_path_buf(), String::new())]),
            // The items leave the source for the target; each reference
            // counted in the target's line.
            plan: |r| {
                let text = (r.read)(&r.source).unwrap();
                let mut source = text.clone();
                let mut moved = String::new();
                for at in r.items.iter().rev() {
                    let line = text[*at..].lines().next().unwrap().to_string();
                    let refs = (r.refs)(&r.source, at + 5).len();
                    source.replace_range(*at..at + line.len() + 1, "");
                    moved.insert_str(0, &format!("{line} // {refs} refs\n"));
                }
                let target = (r.read)(&r.target).unwrap_or_default() + &moved;
                Ok(language::MoveOutcome {
                    conflicts: Vec::new(),
                    files: vec![(r.source.clone(), source), (r.target.clone(), target)],
                })
            },
            files_title: "Move",
            files_start: |_, _| None,
            plan_files: |_| Err("no".into()),
            file_refs: None,
        }];
        let editor = wb.editors.active().unwrap().editor;
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .set_caret(6, false);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        perform(&mut wb, &mut tree, &actions::MOVE);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        oxide_ui::kit::view::flush(&mut tree);
        let Some(MoveFlow::Open { dialog, .. }) = &wb.move_flow else {
            panic!("the dialog")
        };
        assert_eq!(dialog.answer().items, vec![0], "the caret's item ticked");
        let b = dir.join("b.mv");
        dialog.target_for_tests(&b.display().to_string());
        dialog.choose_for_tests(1);
        // No server here: the references are given as if asked.
        wb.run_move(&mut tree);
        let Some(MoveFlow::Finding(f)) = &mut wb.move_flow else {
            panic!("finding")
        };
        assert_eq!(f.created, vec![(b.clone(), String::new())], "the new file");
        f.asks = vec![(5, 0, 77)];
        let loc = serde_json::json!([{ "uri": oxide_lsp::path_to_uri(&a), "range": {
            "start": { "line": 2, "character": 4 }, "end": { "line": 2, "character": 7 } } }]);
        wb.analysis.answers.push((0, 77, Some(loc)));
        wb.run_move(&mut tree);
        let Some(MoveFlow::Previewing { tag, .. }) = &wb.move_flow else {
            panic!("the preview")
        };
        let tag = *tag;
        assert_eq!(
            wb.usages.refactor_tab_for_tests(),
            Some(("Refactoring Preview: one".to_string(), tag))
        );
        let now = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .text()
        };
        assert_eq!(
            now(&mut tree),
            "item one\nitem two\nuse one\n",
            "nothing yet"
        );
        wb.usages.press_refactor_for_tests(true);
        wb.run_move(&mut tree);
        assert!(wb.move_flow.is_none());
        assert_eq!(now(&mut tree), "item two\nuse one\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "item one // 1 refs\n");
        assert_eq!(wb.notice.as_deref(), Some("Moved 1 item to b.mv"));
    }

    /// Change Signature (D-610): the usages found, the dialog, a conflict
    /// confirmed, the preview in the Find window, Do Refactor.
    #[test]
    fn change_signature_finds_asks_previews_and_applies() {
        let (mut tree, mut wb, dir) = bench();
        let a = dir.join("a.sg");
        std::fs::write(&a, "fn foo\ncall foo\n").unwrap();
        wb.open(&mut tree, &a).unwrap();
        wb.signatures = vec![language::SignatureContribution {
            extensions: vec!["sg"],
            target: |_, at| Some(language::SigTarget::Function(at)),
            read: |text, at| {
                Some(language::SignatureInfo {
                    config: language::SignatureConfig {
                        name: text[at..].split_whitespace().next()?.to_string(),
                        ..Default::default()
                    },
                    allows_visibility: true,
                    ..Default::default()
                })
            },
            validate: |c| {
                c.name
                    .is_empty()
                    .then(|| "Function name must be a valid Rust identifier".into())
            },
            signature: |_, c| format!("fn {}", c.name),
            conflicts: |ch| {
                (ch.after.name == "call")
                    .then(|| format!("The name {} conflicts", ch.after.name))
                    .into_iter()
                    .collect()
            },
            // Each usage and the declaration renamed, from the end.
            change: |ch| {
                let (path, text, at) = &ch.function;
                let mut ranges: Vec<std::ops::Range<usize>> =
                    ch.usages.iter().map(|(_, _, r)| r.clone()).collect();
                ranges.push(*at..at + ch.before.name.len());
                ranges.sort_by_key(|r| std::cmp::Reverse(r.start));
                ranges.dedup();
                let mut t = text.clone();
                for r in ranges {
                    t.replace_range(r, &ch.after.name);
                }
                vec![(path.clone(), t)]
            },
            types: None,
        }];
        let info = (wb.signatures[0].read)("fn foo\n", 3).unwrap();
        wb.sig_flow = Some(SigFlow::Finding(SigFound {
            path: a.clone(),
            at: 3,
            info,
            asks: vec![(0, 41, false)],
            usages: Vec::new(),
            impls: Vec::new(),
        }));
        let mut text = oxide_render::TextSystem::new();
        // Nothing yet: still finding.
        wb.run_change_signature(&mut tree);
        assert!(matches!(wb.sig_flow, Some(SigFlow::Finding(_))));
        let loc = serde_json::json!([
            { "uri": oxide_lsp::path_to_uri(&a), "range": {
                "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 6 } } },
            { "uri": oxide_lsp::path_to_uri(&a), "range": {
                "start": { "line": 1, "character": 5 }, "end": { "line": 1, "character": 8 } } },
        ]);
        wb.analysis.answers.push((0, 41, Some(loc)));
        wb.run_change_signature(&mut tree);
        let Some(SigFlow::Open { dialog, found }) = &wb.sig_flow else {
            panic!("the dialog")
        };
        assert_eq!(found.usages.len(), 2, "the declaration and the call");
        tree.layout((1400.0, 900.0), 1.0, &mut text);
        oxide_ui::kit::view::flush(&mut tree);
        assert_eq!(dialog.answer().name, "foo");
        // A conflicting name: Problems Detected, then Continue.
        dialog.edit_for_tests(|c| c.name = "call".into());
        oxide_ui::kit::view::flush(&mut tree);
        dialog.choose_for_tests(1);
        wb.run_change_signature(&mut tree);
        let Some(SigFlow::Conflicts {
            choice, preview, ..
        }) = &wb.sig_flow
        else {
            panic!("the problems")
        };
        assert!(*preview);
        choice.set(Some(0));
        wb.run_change_signature(&mut tree);
        // The preview: a refactoring tab, nothing changed until Do Refactor.
        let Some(SigFlow::Previewing { tag, .. }) = &wb.sig_flow else {
            panic!("the preview")
        };
        let tag = *tag;
        assert_eq!(
            wb.usages.refactor_tab_for_tests(),
            Some(("Refactoring Preview: foo".to_string(), tag))
        );
        wb.run_change_signature(&mut tree);
        let editor = wb.editors.active().unwrap().editor;
        let now = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .text()
        };
        assert_eq!(now(&mut tree), "fn foo\ncall foo\n");
        wb.usages.press_refactor_for_tests(true);
        wb.run_change_signature(&mut tree);
        assert!(wb.sig_flow.is_none());
        assert_eq!(wb.usages.refactor_tab_for_tests(), None, "the tab closed");
        assert_eq!(now(&mut tree), "fn call\ncall call\n");
    }

    /// A profile's gutter checkboxes (D-602): found in matching files,
    /// on or off from the settings, after the line's other markers; a
    /// click flips the item through the profile and applies settings.
    #[test]
    fn gutter_checkboxes_flip_their_items() {
        let (mut tree, mut wb, dir) = bench();
        std::fs::write(dir.join("f.txt"), "plain\nfeature x\nfeature y\n").unwrap();
        wb.open(&mut tree, &dir.join("f.txt")).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        let flipped: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
        let f = flipped.clone();
        wb.gutter_toggles = vec![profile::GutterToggles {
            names: vec![],
            extensions: vec!["txt"],
            find: |_, text| {
                text.lines()
                    .enumerate()
                    .filter_map(|(i, l)| l.strip_prefix("feature ").map(|n| (i, n.to_string())))
                    .collect()
            },
            is_on: Rc::new(|_, item| item == "x"),
            set: Rc::new(move |_, item, on| f.borrow_mut().push((item.to_string(), on))),
            what: "Feature",
            generation: Rc::new(|| 0),
        }];
        let open = wb.all_docs();
        wb.sync_toggle_marks(&mut tree, &open);
        let marks = &wb.toggle_marks[&editor].1;
        assert_eq!(
            marks
                .iter()
                .map(|m| (m.0, m.1.as_str(), m.2))
                .collect::<Vec<_>>(),
            [(1, "x", true), (2, "y", false)]
        );
        assert!(matches!(
            wb.gutter_icon(editor, 2, 0),
            GutterIcon::Toggle(0)
        ));
        assert!(matches!(wb.gutter_icon(editor, 0, 0), GutterIcon::None));
        let before = wb.settings_gen;
        wb.flip_toggle(&mut tree, editor, 1, 0);
        assert_eq!(*flipped.borrow(), [("x".to_string(), false)]);
        assert_eq!(wb.notice.as_deref(), Some("Feature `x` turned off"));
        assert!(wb.settings_gen > before, "settings applied");
        // Worked out again for the new settings.
        let open = wb.all_docs();
        wb.sync_toggle_marks(&mut tree, &open);
        assert_eq!(wb.toggle_marks[&editor].0.1, wb.settings_gen);
    }

    /// A profile's status bar choice (D-602): its label a button; a click
    /// lists its choices, the current one selected; choosing one sets it
    /// and applies the settings.
    #[test]
    fn status_choices_switch_settings() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let chosen: Rc<RefCell<Vec<String>>> = Rc::default();
        let c = chosen.clone();
        wb.status_choices = vec![profile::StatusChoice {
            label: Rc::new(|_| "host-triple".into()),
            choices: Rc::new(|_| {
                (
                    vec![
                        (String::new(), "Host".into()),
                        ("wasm32".into(), "wasm32".into()),
                    ],
                    Some(0),
                )
            }),
            choose: Rc::new(move |_, v| c.borrow_mut().push(v.to_string())),
        }];
        wb.update_status(&mut tree);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        // Drawn: where its segment is.
        tree.paint(&mut oxide_render::Scene::new(1.0), &mut text);
        let segments = tree
            .get_mut_quiet::<status::Segments>(wb.status_right)
            .unwrap()
            .segments()
            .to_vec();
        assert!(
            segments
                .iter()
                .any(|s| s.text == "host-triple" && s.button == Some(status::Button::Choice(0)))
        );
        wb.status_clicks
            .borrow_mut()
            .push(status::Button::Choice(0));
        wb.run_status(&mut tree);
        assert!(wb.choice_popup.is_open_for_tests(), "listed");
        wb.choice_popup.choose_for_tests(1);
        let before = wb.settings_gen;
        wb.run_status(&mut tree);
        assert_eq!(*chosen.borrow(), ["wasm32"]);
        assert!(wb.settings_gen > before);
    }

    /// Refactorings (D-597): only their own of the server's actions; a
    /// dedicated one with a single match applied at once, several listed,
    /// none said in the status bar; Refactor This always lists.
    #[test]
    fn refactorings_list_or_apply_their_actions() {
        use intentions::Refactoring;
        let (mut tree, mut wb, dir) = bench();
        let path = dir.join("a.txt");
        wb.open(&mut tree, &path).unwrap();
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let editor = wb.editors.active().unwrap().editor;
        let uri = oxide_lsp::path_to_uri(&path);
        let action = |title: &str, kind: &str, new: &str| oxide_lsp::CodeAction {
            title: title.into(),
            kind: Some(kind.into()),
            preferred: false,
            disabled: None,
            edit: Some(oxide_lsp::WorkspaceEdit {
                changes: vec![oxide_lsp::FileChange::Edit {
                    uri: uri.clone(),
                    version: None,
                    edits: vec![(
                        oxide_lsp::Range {
                            start: oxide_lsp::Position {
                                line: 0,
                                character: 0,
                            },
                            end: oxide_lsp::Position {
                                line: 0,
                                character: 5,
                            },
                        },
                        new.into(),
                    )],
                }],
                unsupported: false,
                cursor: None,
            }),
            raw: serde_json::Value::Null,
            server: 0,
        };
        let offered = vec![
            action("Extract into variable", "refactor.extract", "var"),
            action("Extract into function", "refactor.extract", "fun"),
            action("Inline variable", "refactor.inline", "inl"),
            action("Import it", "quickfix", "imp"),
        ];
        let ask = |wb: &mut Workbench, tree: &mut WidgetTree, r: Refactoring| {
            wb.notice = None;
            wb.ask_intentions(tree, editor, Ask::Refactor(r));
            wb.analysis.actions_result = Some((editor, offered.clone()));
            wb.run_intentions(tree);
        };
        let text_now = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .rope()
                .to_string()
        };
        ask(&mut wb, &mut tree, Refactoring::ExtractVariable);
        assert_eq!(text_now(&mut tree), "var\n", "one: applied at once");
        assert!(!wb.intentions.is_open());
        ask(&mut wb, &mut tree, Refactoring::ExtractConstant);
        assert_eq!(
            wb.notice.as_deref(),
            Some("Nothing to extract into a constant here")
        );
        ask(&mut wb, &mut tree, Refactoring::This);
        assert!(wb.intentions.is_open(), "Refactor This lists");
        assert_eq!(text_now(&mut tree), "var\n");
        assert_eq!(refactoring_for(&actions::INLINE), Some(Refactoring::Inline));
        assert_eq!(refactoring_for(&actions::RENAME), None);
    }

    /// Error Description (D-598): the problem around the caret, else the
    /// line's, errors first; its message in full, its code linked to the
    /// explanation.
    #[test]
    fn error_description_picks_and_links() {
        let d = |line: u32, from: u32, to: u32, severity, message: &str| oxide_lsp::Diagnostic {
            range: oxide_lsp::Range {
                start: oxide_lsp::Position {
                    line,
                    character: from,
                },
                end: oxide_lsp::Position {
                    line,
                    character: to,
                },
            },
            severity,
            message: message.into(),
            code: None,
            source: Some("rustc".into()),
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
        };
        use oxide_lsp::Severity::*;
        let mut mismatch = d(
            3,
            10,
            14,
            Error,
            "mismatched types\nexpected `u8`, found `&str`",
        );
        mismatch.code = Some("E0308".into());
        mismatch.href = Some("https://doc.rust-lang.org/error_codes/E0308.html".into());
        let unused = d(3, 4, 5, Warning, "unused variable: `x`");
        let all = vec![unused.clone(), mismatch];
        assert_eq!(
            error_description(&all, (3, 12)).unwrap(),
            "**Error:** mismatched types  \nexpected `u8`, found `&str`\n\nrustc [E0308](https://doc.rust-lang.org/error_codes/E0308.html)"
        );
        // Around the caret beats an error elsewhere on the line.
        assert!(
            error_description(&all, (3, 4))
                .unwrap()
                .starts_with("**Warning:** unused")
        );
        // Elsewhere on the line: the error.
        assert!(
            error_description(&all, (3, 0))
                .unwrap()
                .starts_with("**Error:**")
        );
        assert_eq!(error_description(&all, (2, 0)), None);
    }

    /// Call Hierarchy (D-596): unavailable until it has a function; its
    /// levels show as they come, an expanded one with nothing below
    /// becomes a leaf, a row goes to its call, and Callees asks again.
    #[test]
    fn call_hierarchy_shows_levels_as_they_come() {
        use call_hierarchy::{CallHierarchy, Direction, call_item};
        use serde_json::json;
        let (mut tree, mut wb, dir) = bench();
        let action = CallHierarchy::action();
        assert!(!wb.tool_window_available(&action));
        let item = |name: &str, line: u32| {
            let r = json!({ "start": { "line": line, "character": 3 }, "end": { "line": line, "character": 4 } });
            let uri = oxide_lsp::path_to_uri(&dir.join("a.rs"));
            call_item(&json!({ "name": name, "uri": uri, "range": r, "selectionRange": r }))
                .unwrap()
        };
        wb.call_hierarchy.set_for_tests(item("f", 0));
        assert!(wb.tool_window_available(&action));
        wb.sync_available(&mut tree, &action);
        wb.show_tool_window(&mut tree, &action, false);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        wb.call_hierarchy.sync(&mut tree, &mut wb.analysis);
        assert_eq!(wb.call_hierarchy.rows(&mut tree), ["f"]);
        let mut g = item("g", 5);
        g.at = (6, 8);
        wb.call_hierarchy.answer_for_tests(0, vec![g, item("f", 0)]);
        wb.call_hierarchy.sync(&mut tree, &mut wb.analysis);
        assert_eq!(wb.call_hierarchy.rows(&mut tree), ["f", "  g", "  f"]);
        assert_eq!(
            wb.call_hierarchy.target(1),
            Some((dir.join("a.rs").as_path(), (6, 8)))
        );
        // Expanded: asked for (no server here, so nothing below).
        wb.call_hierarchy.expand_row(&mut tree, 1);
        wb.call_hierarchy.sync(&mut tree, &mut wb.analysis);
        wb.call_hierarchy.sync(&mut tree, &mut wb.analysis);
        assert_eq!(wb.call_hierarchy.rows(&mut tree), ["f", "  g", "  f"]);
        assert!(!wb.call_hierarchy.file_tree().nodes[1].is_dir, "a leaf");
        wb.call_hierarchy.click_for_tests(call_hierarchy::CALLEES);
        wb.call_hierarchy.sync(&mut tree, &mut wb.analysis);
        assert_eq!(wb.call_hierarchy.direction(), Direction::Callees);
        assert_eq!(wb.call_hierarchy.rows(&mut tree), ["f"]);
    }

    /// A language's server requests (D-595) are actions in View after
    /// Type Info, with their keys, and never among the tool windows.
    /// A Tools menu between Run and Git, with Save as Live Template, as
    /// IntelliJ's (D-629); installing twice adds it once.
    #[test]
    fn tools_menu_sits_between_run_and_git() {
        let (_tree, wb, _dir) = bench();
        let mut keymap = Keymap::default();
        let mut registry = ActionRegistry::default();
        let mut menu = Some(MenuBar::standard("OxIDE"));
        wb.install(&mut keymap, &mut registry, &mut menu);
        wb.install(&mut keymap, &mut registry, &mut menu);
        let bar = menu.unwrap();
        let titles: Vec<&str> = bar.menus.iter().map(|m| m.title.as_str()).collect();
        let at = |t: &str| titles.iter().position(|x| *x == t).unwrap();
        assert_eq!(at("Tools"), at("Run") + 1);
        assert_eq!(at("Git"), at("Tools") + 1);
        assert_eq!(titles.iter().filter(|t| **t == "Tools").count(), 1);
        let has = |t: &str| {
            bar.menus[at(t)]
                .items
                .iter()
                .any(|i| matches!(i, MenuItem::Action(a) if *a == actions::SAVE_AS_LIVE_TEMPLATE))
        };
        assert!(has("Tools"));
        assert!(!has("Code"));
    }

    /// A failed test's mark covers the failing call's name (D-629).
    #[test]
    fn failed_marks_cover_the_calls_name() {
        let r = Workbench::failed_call_range;
        let line = "        assert_eq!(v, vec![3, 5]);";
        assert_eq!(r(line, 8), (8, 17));
        // Past the line, or in its indentation: from the code's start.
        assert_eq!(r(line, 2), (8, 17));
        // On punctuation: the rest of the line.
        let line = "    (a)";
        assert_eq!(r(line, 4), (4, 7));
        assert_eq!(r("", 3), (0, 1));
        // A path's call: its name (D-631).
        let line = "        assert_eq!(depx::biggest(&v), 0);";
        assert_eq!(r(line, 19), (25, 32));
    }

    #[test]
    fn server_requests_are_in_the_view_menu() {
        let (_tree, mut wb, _dir) = bench();
        let expand = Action::new("lang.expand");
        wb.set_server_requests(vec![language::ServerRequest {
            extensions: vec!["rs"],
            action: expand.clone(),
            title: "Expand",
            keys: Some("ctrl+alt+shift+e"),
            method: "lang/expand",
            params: language::position_params,
            answer: |_| language::ServerAnswer::Nothing(String::new()),
        }]);
        let mut keymap = Keymap::default();
        let mut registry = ActionRegistry::default();
        let mut menu = Some(MenuBar::standard("OxIDE"));
        wb.install(&mut keymap, &mut registry, &mut menu);
        wb.install(&mut keymap, &mut registry, &mut menu);
        assert_eq!(registry.title(&expand), Some("Expand"));
        assert_eq!(
            keymap.lookup(&oxide_ui::kit::Keystroke::parse("ctrl+alt+shift+e").unwrap()),
            std::slice::from_ref(&expand)
        );
        let view = menu
            .unwrap()
            .menus
            .into_iter()
            .find(|m| m.title == "View")
            .unwrap();
        let at = |a: &Action| {
            view.items
                .iter()
                .position(|i| matches!(i, MenuItem::Action(b) if b == a))
        };
        assert_eq!(at(&expand), at(&actions::TYPE_INFO).map(|i| i + 1));
        assert_eq!(
            view.items
                .iter()
                .filter(|i| matches!(i, MenuItem::Action(b) if *b == expand))
                .count(),
            1
        );
        for i in &view.items {
            if let MenuItem::Submenu(sub) = i
                && sub.title == "Tool Windows"
            {
                assert!(
                    !sub.items
                        .iter()
                        .any(|i| matches!(i, MenuItem::Action(b) if *b == expand))
                );
            }
        }
    }

    #[test]
    fn type_info_and_quick_definition_answers() {
        use serde_json::json;
        let hover = json!({ "contents": { "kind": "markdown", "value": "```rust\nlet x: Vec<u8>\n```\n\nDocs." } });
        assert_eq!(
            type_info(&hover),
            language::ServerAnswer::Markdown("```rust\nlet x: Vec<u8>\n```".into())
        );
        assert!(matches!(
            type_info(&serde_json::Value::Null),
            language::ServerAnswer::Nothing(_)
        ));
        let root = Path::new("/p");
        let text = "a\nfn f() {\n    1\n}\nb\n".to_string();
        let read = |_: &Path| Some(text.clone());
        let link = json!([{ "targetUri": "file:///p/src/x.rs",
            "targetRange": { "start": { "line": 1, "character": 0 }, "end": { "line": 3, "character": 1 } },
            "targetSelectionRange": { "start": { "line": 1, "character": 3 }, "end": { "line": 1, "character": 4 } } }]);
        assert_eq!(
            quick_definition(&link, &read, root),
            language::ServerAnswer::Markdown(
                "```rs\nfn f() {\n    1\n}\n```\n\n`src/x.rs:2`".into()
            )
        );
        let loc = json!({ "uri": "file:///p/x.rs", "range": { "start": { "line": 4, "character": 0 }, "end": { "line": 4, "character": 1 } } });
        assert_eq!(
            quick_definition(&loc, &read, root),
            language::ServerAnswer::Markdown("```rs\nb\n```\n\n`x.rs:5`".into())
        );
        assert!(matches!(
            quick_definition(&json!([]), &read, root),
            language::ServerAnswer::Nothing(_)
        ));
    }

    /// Reopen Closed Tab (D-587): the last tab closed comes back with
    /// its caret where it was, then the one before; none left, declined.
    #[test]
    fn reopen_closed_tab_brings_tabs_back() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.open(&mut tree, &dir.join("b.txt")).unwrap();
        let b = wb.editors.active().unwrap().editor;
        tree.get_mut::<EditorView>(b)
            .unwrap()
            .buffer
            .set_caret(2, false);
        perform(&mut wb, &mut tree, &CLOSE_TAB);
        perform(&mut wb, &mut tree, &CLOSE_TAB);
        assert!(wb.editors.docs.is_empty());
        perform(&mut wb, &mut tree, &actions::REOPEN_CLOSED_TAB);
        assert_eq!(wb.editors.active().unwrap().path, dir.join("a.txt"));
        perform(&mut wb, &mut tree, &actions::REOPEN_CLOSED_TAB);
        let d = wb.editors.active().unwrap();
        assert_eq!(d.path, dir.join("b.txt"));
        assert_eq!(
            tree.get_mut::<EditorView>(d.editor).unwrap().buffer.caret(),
            2
        );
        assert!(!wb.validate_action(&actions::REOPEN_CLOSED_TAB));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pinned tabs (D-587): Pin Tab moves it left among the pinned, Close
    /// Other Tabs and Close All but Pinned keep it, its pin unpins it.
    #[test]
    fn pinned_tabs_stay_left_and_open() {
        let (mut tree, mut wb, dir) = bench();
        for n in ["a.txt", "b.txt", "c.txt"] {
            wb.open(&mut tree, &dir.join(n)).unwrap();
        }
        perform(&mut wb, &mut tree, &actions::PIN_TAB);
        let names = |wb: &Workbench| -> Vec<String> {
            wb.editors
                .docs
                .iter()
                .map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names(&wb), ["c.txt", "a.txt", "b.txt"]);
        assert!(wb.editors.docs[0].pinned);
        let items = wb.editors.tab_items(&mut tree);
        assert!(items[0].pinned && !items[1].pinned);
        wb.run_tab_menu(&mut tree, TabMenu::CloseAllButPinned, &dir.join("a.txt"));
        assert_eq!(names(&wb), ["c.txt"]);
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.run_tab_menu(&mut tree, TabMenu::CloseOthers, &dir.join("a.txt"));
        assert_eq!(names(&wb), ["c.txt", "a.txt"], "the pinned one stays");
        // Its tab's button is its pin: unpinned, not closed.
        wb.editors.requests.borrow_mut().push(TabRequest::Close(0));
        wb.run_open_queues(&mut tree);
        assert_eq!(names(&wb), ["c.txt", "a.txt"]);
        assert!(!wb.editors.docs[0].pinned);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The preview tab (D-587): a file previewed replaces the one before;
    /// edited, it's kept and the next preview gets a tab of its own. A
    /// click previews only with the setting on; Space always.
    #[test]
    fn the_preview_tab_is_reused_until_kept() {
        let (mut tree, mut wb, dir) = bench();
        wb.preview(&mut tree, &dir.join("a.txt"));
        assert!(wb.editors.docs[0].previewing);
        assert!(wb.editors.tab_items(&mut tree)[0].preview, "in italics");
        wb.preview(&mut tree, &dir.join("b.txt"));
        assert_eq!(wb.editors.docs.len(), 1, "replaced");
        assert_eq!(wb.editors.docs[0].path, dir.join("b.txt"));
        let b = wb.editors.docs[0].editor;
        tree.get_mut::<EditorView>(b).unwrap().buffer.insert("x");
        wb.editors.sync_modified(&mut tree);
        assert!(!wb.editors.docs[0].previewing, "edited: kept");
        wb.preview(&mut tree, &dir.join("c.txt"));
        assert_eq!(wb.editors.docs.len(), 2);
        // Opened the ordinary way: kept.
        wb.open(&mut tree, &dir.join("c.txt")).unwrap();
        assert!(!wb.editors.docs[1].previewing);
        // From the Project view: a click with the setting off does nothing,
        // Space previews.
        wb.handle.preview(dir.join("a.txt"), false);
        wb.run_open_queues(&mut tree);
        assert_eq!(wb.editors.docs.len(), 2);
        wb.handle.preview(dir.join("a.txt"), true);
        wb.run_open_queues(&mut tree);
        assert_eq!(wb.editors.docs.len(), 3);
        assert!(wb.editors.docs[2].previewing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Recent Locations (D-587): where you edited and went, each with its
    /// line of code; asked again while open, only the changed ones.
    #[test]
    fn recent_locations_list_places_with_their_code() {
        let (mut tree, mut wb, dir) = bench();
        assert!(!wb.validate_action(&actions::RECENT_LOCATIONS));
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.track_edits(&mut tree);
        let a = wb.editors.active().unwrap().editor;
        tree.get_mut::<EditorView>(a).unwrap().buffer.insert("X");
        wb.track_edits(&mut tree);
        wb.jump(&mut tree, &dir.join("b.txt"), Some((0, 0)));
        perform(&mut wb, &mut tree, &actions::RECENT_LOCATIONS);
        let targets: Vec<PathBuf> = wb
            .list_popup
            .as_ref()
            .unwrap()
            .1
            .iter()
            .map(|t| t.0.clone())
            .collect();
        assert_eq!(
            targets,
            [dir.join("a.txt")],
            "the edit and the place left are one line"
        );
        assert!(wb.recent_locations_open && !wb.recent_changed_only);
        perform(&mut wb, &mut tree, &actions::RECENT_LOCATIONS);
        assert!(wb.recent_changed_only, "pressed again: changed only");
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.run_list_popup(&mut tree);
        assert_eq!(wb.editors.active().unwrap().path, dir.join("a.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Paste from History (D-587): copies listed newest first; the one
    /// chosen is pasted where the caret is.
    #[test]
    fn paste_from_history_pastes_the_choice() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let a = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(a));
        oxide_editor::remember_copied("older", false);
        oxide_editor::remember_copied("newer", false);
        perform(&mut wb, &mut tree, &actions::PASTE_FROM_HISTORY);
        assert_eq!(wb.paste_popup.as_ref().unwrap().1[..2], ["newer", "older"]);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.run_paste_popup(&mut tree);
        assert!(wb.paste_popup.is_none());
        assert_eq!(
            tree.get_mut::<EditorView>(a).unwrap().buffer.line(0),
            "olderalpha"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Next / Previous Method's stop (D-587): the next start after the
    /// caret's byte, or the last before it; none past the ends.
    #[test]
    fn method_stops_after_and_before_the_caret() {
        let starts = [10, 40, 90];
        assert_eq!(next_stop(&starts, 0, true), Some(10));
        assert_eq!(next_stop(&starts, 40, true), Some(90));
        assert_eq!(next_stop(&starts, 90, true), None);
        assert_eq!(next_stop(&starts, 41, false), Some(40));
        assert_eq!(next_stop(&starts, 10, false), None);
    }

    /// Last Edit Location (D-585): an edit in one file, a move to
    /// another, and ⇧⌘⌫ brings you back to the edit; Back returns.
    #[test]
    fn last_edit_location_goes_back_to_the_edit() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.track_edits(&mut tree);
        let a = wb.editors.active().unwrap().editor;
        {
            let e = tree.get_mut::<EditorView>(a).unwrap();
            e.buffer.set_caret(3, false);
            e.buffer.insert("X");
        }
        wb.track_edits(&mut tree);
        wb.open(&mut tree, &dir.join("b.txt")).unwrap();
        wb.track_edits(&mut tree);
        perform(&mut wb, &mut tree, &actions::LAST_EDIT_LOCATION);
        let d = wb.editors.active().unwrap();
        assert_eq!(d.path, dir.join("a.txt"));
        let e = tree.get_mut::<EditorView>(d.editor).unwrap();
        assert_eq!(e.buffer.caret(), 4, "after the edit");
        perform(&mut wb, &mut tree, &actions::NAVIGATE_BACK);
        assert_eq!(wb.editors.active().unwrap().path, dir.join("b.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn splits_show_one_document_in_two_groups() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let left = wb.editors.docs[0].editor;
        perform(&mut wb, &mut tree, &actions::SPLIT_RIGHT);
        let right = wb.editors.docs[0].editor;
        assert_ne!(left, right, "a new view, current");
        assert_eq!(wb.other_groups.len(), 1);
        assert_eq!(
            wb.group_order(&tree),
            [wb.other_groups[0].container, wb.editors.container]
        );
        // One document: typing in one view shows in the other, and the
        // language servers see one registered view plus an alias.
        tree.get_mut::<EditorView>(right)
            .unwrap()
            .buffer
            .insert("new ");
        assert_eq!(
            tree.get_mut::<EditorView>(left).unwrap().buffer.line(0),
            "new alpha"
        );
        let (primaries, aliases) = wb.primaries();
        assert_eq!(primaries.len(), 1);
        assert_eq!(aliases.len(), 1);
        // Opening the same file in the other group shows it there again,
        // not a second copy.
        perform(&mut wb, &mut tree, &actions::NEXT_SPLITTER);
        assert!(wb.editors.contains(left));
        // Opening another file there, then a third view of a.txt there
        // re-selects the existing tab.
        wb.open(&mut tree, &dir.join("b.txt")).unwrap();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        assert_eq!(wb.editors.docs.len(), 2);
        // Closing the right group's only tab removes the group; the left
        // view (and its edit) stays, saved once.
        perform(&mut wb, &mut tree, &actions::NEXT_SPLITTER);
        assert!(wb.editors.contains(right));
        perform(&mut wb, &mut tree, &CLOSE_TAB);
        assert!(wb.other_groups.is_empty());
        assert!(wb.editors.contains(left));
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "new alpha\n"
        );
        assert!(!tree.get_mut::<EditorView>(left).unwrap().is_dirty());
        // Unsplit needs a split.
        assert!(!wb.validate_action(&actions::UNSPLIT));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Splits nest (D-340): right, then down in the right group, splits
    /// that group's island, not the row; new groups slide in and closed
    /// ones out, the split giving way to what's left; a tab that can't show
    /// twice moves into the new group.
    #[test]
    fn splits_nest_either_way_slide_in_and_out_and_move_widget_tabs() {
        let (mut tree, mut wb, dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let mut settle = |tree: &mut WidgetTree, wb: &mut Workbench| {
            let mut frames = 0;
            loop {
                tree.layout((1200.0, 800.0), 1.0, &mut text);
                if !tree.update(1.0 / 120.0) {
                    break;
                }
                frames += 1;
                assert!(frames < 1000, "settles");
            }
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            wb.settle_splits(tree, None);
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            frames
        };
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        settle(&mut tree, &mut wb);
        let first = wb.editors.container;
        let whole = tree.frame(first);
        perform(&mut wb, &mut tree, &actions::SPLIT_RIGHT);
        let right = wb.editors.container;
        // It slides in from nothing.
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        // (The group keeps its open size; the pane holding it clips it.)
        let pane = tree.parent(tree.parent(right).unwrap()).unwrap();
        assert!(tree.frame(pane).w < 1.0, "starts closed");
        assert!(settle(&mut tree, &mut wb) > 5, "it animated in");
        let (l, r) = (tree.frame(first), tree.frame(right));
        assert!((l.w - r.w).abs() <= 1.0, "halves: {l:?} {r:?}");
        assert_eq!(l.y, r.y);
        // Down, in the right group: it splits; the left keeps its height.
        perform(&mut wb, &mut tree, &actions::SPLIT_DOWN);
        let below = wb.editors.container;
        assert!(settle(&mut tree, &mut wb) > 5, "it animated in");
        let (l, r, b) = (tree.frame(first), tree.frame(right), tree.frame(below));
        assert_eq!(l.h, whole.h, "the left group is untouched");
        assert_eq!((r.x, r.w), (b.x, b.w), "stacked in the right column");
        assert!(b.y > r.y + r.h - 1.0, "below it");
        assert_eq!(wb.group_order(&tree), [first, right, below]);
        // ⌥⇥ follows that order, wrapping.
        perform(&mut wb, &mut tree, &actions::NEXT_SPLITTER);
        assert_eq!(wb.editors.container, first);
        // Unsplit the middle one: it slides out and the bottom one takes
        // the column.
        perform(&mut wb, &mut tree, &actions::NEXT_SPLITTER);
        assert_eq!(wb.editors.container, right);
        perform(&mut wb, &mut tree, &actions::UNSPLIT);
        assert!(settle(&mut tree, &mut wb) > 5, "it animated out");
        assert!(!tree.contains(right));
        assert_eq!(wb.group_order(&tree), [first, below]);
        assert_eq!(wb.group_splits.len(), 1);
        assert!(wb.closing_splits.is_empty());
        let b = tree.frame(below);
        assert_eq!(b.h, whole.h, "the column is the bottom group's");
        // A widget tab (a diff, a chat) moves into a split.
        while wb.editors.container != first {
            perform(&mut wb, &mut tree, &actions::NEXT_SPLITTER);
        }
        let widget = tree.add(Panel::new(Style::default()));
        let i = wb
            .editors
            .add_widget(&mut tree, &dir.join("Diff: a.txt"), widget);
        assert!(wb.validate_action(&actions::SPLIT_DOWN));
        wb.editors.select(&mut tree, i);
        perform(&mut wb, &mut tree, &actions::SPLIT_DOWN);
        settle(&mut tree, &mut wb);
        assert_eq!(wb.editors.docs.len(), 1);
        assert_eq!(wb.editors.docs[0].editor, widget, "moved, current");
        assert!(tree.is_descendant_or_self(widget, wb.editors.container));
        assert!(!tree.is_hidden(widget));
        let old = wb
            .other_groups
            .iter()
            .find(|g| g.container == first)
            .unwrap();
        assert!(!old.contains(widget));
        assert_eq!(old.docs.len(), 1, "a.txt stays");
        // Closing it (as a chat ending does) takes its group away; it
        // stays, with its tab, until the group has slid out (D-344).
        let leaving = wb.editors.container;
        wb.close_tab(&mut tree, widget);
        assert!(
            tree.contains(widget) && !tree.is_hidden(widget),
            "still shown"
        );
        let tabs = tree.get_mut_quiet::<oxide_ui::kit::widgets::TabBar>(tree.children(leaving)[0]);
        assert_eq!(tabs.map(|b| b.tabs().len()), Some(1), "its tab too");
        settle(&mut tree, &mut wb);
        assert!(!tree.contains(widget), "gone with its group");
        assert_eq!(wb.group_order(&tree), [first, below]);
        // The last group's last tab: its hint at once, nothing kept.
        while !wb.other_groups.is_empty() {
            perform(&mut wb, &mut tree, &actions::UNSPLIT);
        }
        settle(&mut tree, &mut wb);
        while let Some(i) = wb.editors.selected {
            wb.editors.close(&mut tree, i);
        }
        let last = wb.editors.leaving;
        assert!(last.is_some());
        wb.editors.finish_leaving(&mut tree);
        assert!(!tree.contains(last.unwrap()));
        assert!(!tree.is_hidden(wb.editors.empty));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Editor tabs dragged (D-344): within a group they reorder; over
    /// another group's tabs that group makes room, and the drop moves the
    /// tab there; a file already shown there is selected instead, and a
    /// group left empty slides out.
    #[test]
    fn editor_tabs_drag_within_and_between_groups() {
        use oxide_ui::kit::widgets::{TabBar, TabDrag};
        let (mut tree, mut wb, dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let mut layout = |tree: &mut WidgetTree| {
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            let mut scene = oxide_render::Scene::new(1.0);
            tree.paint(&mut scene, &mut text);
        };
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        perform(&mut wb, &mut tree, &actions::SPLIT_RIGHT);
        wb.open(&mut tree, &dir.join("b.txt")).unwrap();
        wb.open(&mut tree, &dir.join("c.txt")).unwrap();
        for _ in 0..200 {
            layout(&mut tree);
            if !tree.update(1.0 / 60.0) {
                break;
            }
        }
        layout(&mut tree);
        let names = |g: &EditorArea| -> Vec<String> {
            g.docs
                .iter()
                .map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names(&wb.editors), ["a.txt", "b.txt", "c.txt"]);
        // c.txt to the front of its own group.
        let bar = wb.editors.tab_bar;
        let first = tree.get_mut_quiet::<TabBar>(bar).unwrap().tab_rect(0);
        let front = (first.x + 2.0, first.y + first.h / 2.0);
        wb.drag_tab(
            &mut tree,
            TabDrag::Move {
                from: 2,
                pos: front,
            },
        );
        wb.drag_tab(
            &mut tree,
            TabDrag::Drop {
                from: 2,
                pos: front,
            },
        );
        assert_eq!(names(&wb.editors), ["c.txt", "a.txt", "b.txt"]);
        assert_eq!(wb.editors.selected, Some(0), "the moved tab selected");
        layout(&mut tree);
        // b.txt over the left group's tabs, at their end: room made there.
        let left = wb.other_groups[0].tab_bar;
        let l = tree.frame(left);
        let end = (l.x + l.w - 60.0, l.y + l.h / 2.0);
        wb.drag_tab(&mut tree, TabDrag::Move { from: 2, pos: end });
        layout(&mut tree);
        let room = |tree: &mut WidgetTree, id| {
            tree.get_mut_quiet::<TabBar>(id)
                .unwrap()
                .drop_slot()
                .map(|(s, _)| s)
        };
        assert_eq!(room(&mut tree, left), Some(1), "after its tab");
        assert_eq!(room(&mut tree, bar), None, "not in its own");
        wb.drag_tab(&mut tree, TabDrag::Drop { from: 2, pos: end });
        assert_eq!(
            names(&wb.editors),
            ["a.txt", "b.txt"],
            "the left group, current"
        );
        assert_eq!(names(&wb.other_groups[0]), ["c.txt", "a.txt"]);
        // a.txt from the right group onto the left, which shows it: that
        // tab selected; c.txt follows, and the right group goes.
        let right = wb.other_groups[0].container;
        perform(&mut wb, &mut tree, &actions::NEXT_SPLITTER);
        assert_eq!(names(&wb.editors), ["c.txt", "a.txt"]);
        layout(&mut tree);
        let l = tree.frame(wb.other_groups[0].tab_bar);
        let on = (l.x + 10.0, l.y + l.h / 2.0);
        wb.drag_tab(&mut tree, TabDrag::Drop { from: 1, pos: on });
        assert_eq!(names(&wb.editors), ["a.txt", "b.txt"]);
        assert_eq!(wb.editors.selected, Some(0));
        perform(&mut wb, &mut tree, &actions::NEXT_SPLITTER);
        assert_eq!(names(&wb.editors), ["c.txt"]);
        layout(&mut tree);
        // Dropped on the other group's text: at its end.
        let island = tree.frame(wb.other_groups[0].container);
        let mid = (island.x + island.w / 2.0, island.y + island.h / 2.0);
        wb.drag_tab(&mut tree, TabDrag::Drop { from: 0, pos: mid });
        assert_eq!(names(&wb.editors), ["a.txt", "b.txt", "c.txt"]);
        assert!(wb.other_groups.is_empty(), "the emptied group went");
        assert!(!wb.group_order(&tree).contains(&right));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changes_on_disk_reload_clean_documents_and_skip_our_own_saves() {
        let (mut tree, mut wb, dir) = bench();
        let a = dir.join("a.txt");
        wb.open(&mut tree, &a).unwrap();
        let editor = wb.editors.docs[0].editor;
        let text =
            |tree: &mut WidgetTree| tree.get_mut::<EditorView>(editor).unwrap().buffer.text();
        let status = |tree: &mut WidgetTree, wb: &Workbench| {
            tree.get_mut::<Label>(wb.status_left)
                .unwrap()
                .text()
                .to_string()
        };
        // Another app changes it: reloaded, the caret kept, not modified.
        tree.get_mut::<EditorView>(editor)
            .unwrap()
            .buffer
            .set_caret(3, false);
        std::fs::write(&a, "an alpha\n").unwrap();
        wb.reload_changed(&mut tree, std::slice::from_ref(&a));
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text(), "an alpha\n");
        assert_eq!(e.buffer.caret(), 6, "the caret moves with its text");
        assert!(!e.is_dirty());
        // We save, then type on before the event for our save arrives:
        // nothing reloads and nothing is reported.
        e.buffer.insert("X");
        e.save();
        e.buffer.insert("Y");
        wb.reload_changed(&mut tree, std::slice::from_ref(&a));
        assert_eq!(text(&mut tree), "an alpXYha\n");
        assert!(!status(&mut tree, &wb).contains("changed on disk"));
        // Another app changes it while we have unsaved edits: ours stay,
        // and the File Cache Conflict dialog asks (D-126).
        std::fs::write(&a, "other\n").unwrap();
        wb.reload_changed(&mut tree, std::slice::from_ref(&a));
        assert_eq!(text(&mut tree), "an alpXYha\n");
        wb.run_conflicts(&mut tree);
        let (_, dialog, _) = wb.conflict.clone().expect("the dialog is up");
        assert!(tree.is_overlay(dialog));
        // Keep Memory Changes (Escape): nothing changes.
        tree.perform_action(&actions::CANCEL);
        wb.run_conflicts(&mut tree);
        assert!(!tree.is_overlay(dialog) && wb.conflict.is_none());
        assert_eq!(text(&mut tree), "an alpXYha\n");
        // Asked again, Load File System Changes: the file's text, saved.
        wb.reload_changed(&mut tree, std::slice::from_ref(&a));
        wb.run_conflicts(&mut tree);
        wb.conflict.as_ref().unwrap().2.set(Some(0));
        wb.run_conflicts(&mut tree);
        assert_eq!(text(&mut tree), "other\n");
        assert!(!tree.get_mut::<EditorView>(editor).unwrap().is_dirty());
        // Deleted on disk: a clean tab closes.
        std::fs::remove_file(&a).unwrap();
        wb.reload_changed(&mut tree, std::slice::from_ref(&a));
        assert!(wb.editors.docs.is_empty());
        let _ = status(&mut tree, &wb);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A narrowing header drops its controls (D-423): those in
    /// `drop_first` in its order, then the rest of its own, then Hide;
    /// Options last. Widened, they come back. A `title_widget` stands in
    /// for the title label.
    #[test]
    fn header_controls_drop_in_order_and_the_title_can_be_a_widget() {
        let dir = files();
        let mut tree = WidgetTree::new();
        let made: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
        let m = made.clone();
        let mut tw = tool("project", Anchor::Left, true);
        let control = |name: &'static str| ToolControl {
            icon: oxide_ui::icons::refresh().clone(),
            title: name.into(),
            action: Action::new(name),
        };
        tw.controls = Controls {
            custom: vec![
                control("new"),
                control("select"),
                control("expand"),
                control("collapse"),
            ],
            drop_first: vec![
                Action::new("select"),
                Action::new("expand"),
                Action::new("collapse"),
            ],
            ..Default::default()
        };
        tw.title_widget = Some(Box::new(move |tree: &mut WidgetTree, _| {
            let id = tree.add(
                oxide_ui::kit::widgets::PopUpButton::new(vec!["Project".into(), "Xcode".into()], 0)
                    .heading(13.0),
            );
            m.set(Some(id));
            id
        }));
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            vec![tw],
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let title = made.get().expect("built");
        let content = wb.areas[0].windows[0].1;
        assert!(
            tree.is_descendant_or_self(title, content),
            "the title is the widget"
        );
        perform(&mut wb, &mut tree, &Action::new("toolwindow.project"));
        wb.sync_tool_controls(&mut tree);
        let project = Action::new("toolwindow.project");
        let i = wb
            .tool_controls
            .iter()
            .position(|c| c.0 == project)
            .unwrap();
        let (wrap, bars) = (wb.tool_controls[i].1, wb.tool_controls[i].3.clone());
        assert!(!tree.is_hidden(wrap), "shown, focused");
        assert!(
            tree.get_mut_quiet::<oxide_ui::kit::widgets::Fade>(wrap)
                .unwrap()
                .is_shown(),
            "fading in (D-426)"
        );
        // new, select, expand, collapse, Options, Hide.
        let split = wb.areas[0].split;
        // Open now, not sliding (a size set mid-slide waits for its end).
        oxide_ui::kit::widgets::set_pane_visible(&mut tree, split, true, false);
        let mut order: Vec<usize> = Vec::new();
        for w in (60..=400).rev().step_by(2) {
            oxide_ui::kit::widgets::set_pane_size(&mut tree, split, w as f32);
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            for (i, &b) in bars.iter().enumerate() {
                if tree.is_dropped(b) && !order.contains(&i) {
                    order.push(i);
                }
            }
        }
        assert_eq!(
            order,
            [1, 2, 3, 0, 5, 4],
            "select, expand, collapse, new, Hide, Options"
        );
        let t = tree.frame(title);
        assert!(t.w > 0.0, "the title stays");
        oxide_ui::kit::widgets::set_pane_size(&mut tree, split, 400.0);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(bars.iter().all(|&b| !tree.is_dropped(b)), "all back");
        // Focus elsewhere: they fade out, still there (and laid out) until
        // faded, then hidden (D-426).
        tree.set_focus(None);
        wb.sync_tool_controls(&mut tree);
        assert!(!tree.is_hidden(wrap), "fading out");
        wb.hide_faded_controls(&mut tree);
        assert!(!tree.is_hidden(wrap), "not faded yet");
        tree.get_mut_quiet::<oxide_ui::kit::widgets::Fade>(wrap)
            .unwrap()
            .hold(0.0);
        wb.hide_faded_controls(&mut tree);
        assert!(tree.is_hidden(wrap), "hidden once faded out");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_title_accessory_sits_in_the_header_after_the_title() {
        let dir = files();
        let mut tree = WidgetTree::new();
        let made: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
        let m = made.clone();
        let mut tw = tool("tabs", Anchor::Bottom, true);
        tw.title_accessory = Some(Box::new(move |tree: &mut WidgetTree, _| {
            let id = tree.add(Label::new("accessory"));
            m.set(Some(id));
            id
        }));
        let wb = Workbench::build(
            &mut tree,
            dir.clone(),
            vec![tw],
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let accessory = made.get().expect("built");
        let content = wb.areas[1].windows[0].1;
        let children = tree.children(content).to_vec();
        let (header, body) = (children[0], children[1]);
        assert!(tree.is_descendant_or_self(accessory, header));
        assert!(!tree.is_descendant_or_self(accessory, body));
        let (a, h) = (tree.frame(accessory), tree.frame(header));
        let title = tree.frame(tree.children(header)[0]);
        assert!(a.y >= h.y && a.y + a.h <= h.y + h.h, "on the header's row");
        assert!(a.x >= title.x + title.w, "after the title");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Run markers (D-142): computed for open files of the profile's
    /// extensions; Run Context Configuration takes the one at or above the
    /// caret.
    #[test]
    fn run_markers_and_the_context_configuration() {
        let (mut tree, mut wb, dir) = bench();
        wb.set_run_config_types(Rc::new(vec![run_configs::program_type()]));
        let marker = profile::RunMarker {
            line: 0,
            kind: "program".into(),
            name: "Run alpha".into(),
            values: [
                ("program".to_string(), "/bin/echo".to_string()),
                ("args".to_string(), "hi".to_string()),
            ]
            .into(),
            test: None,
        };
        let m = marker.clone();
        wb.set_run_markers(vec![(
            vec!["txt"],
            profile::RunMarkers {
                find: std::sync::Arc::new(|_, _| Vec::new()),
                mark: Box::new(move |_, _| vec![m.clone()]),
            },
        )]);
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.run_runs(&mut tree);
        let editor = wb.editors.docs[0].editor;
        assert_eq!(wb.markers[&editor].1.len(), 1);
        assert_eq!(wb.context_marker(&mut tree), Some(marker));
        // Run Context Configuration makes a temporary configuration,
        // selects it and runs it.
        perform(&mut wb, &mut tree, &run::RUN_CONTEXT);
        let c = wb.run_configs.current().expect("selected").clone();
        assert_eq!((c.name.as_str(), c.temporary), ("Run alpha", true));
        let last = wb.run.last.clone().expect("ran");
        assert_eq!(
            (last.name.as_str(), last.args.as_slice()),
            ("Run alpha", &["hi".to_string()][..])
        );
        // Again: the same configuration, not another.
        perform(&mut wb, &mut tree, &run::RUN_CONTEXT);
        assert_eq!(wb.run_configs.list.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A failed line's quick fixes (D-631): with the caret in its mark,
    /// Run '…' (and Debug '…' where the type debugs) for the test's ▶;
    /// Run runs it. Elsewhere on the line, none.
    #[test]
    fn a_failed_lines_quick_fixes_run_its_test() {
        let (mut tree, mut wb, dir) = bench();
        wb.set_run_config_types(Rc::new(vec![run_configs::program_type()]));
        let marker = profile::RunMarker {
            line: 0,
            kind: "program".into(),
            name: "Test alpha".into(),
            values: [("program".to_string(), "/bin/echo".to_string())].into(),
            test: Some("t::alpha".into()),
        };
        let m = marker.clone();
        wb.set_run_markers(vec![(
            vec!["txt"],
            profile::RunMarkers {
                find: std::sync::Arc::new(|_, _| Vec::new()),
                mark: Box::new(move |_, _| vec![m.clone()]),
            },
        )]);
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.run_runs(&mut tree);
        let editor = wb.editors.docs[0].editor;
        let failed = run::FailedLine {
            path: dir.join("a.txt"),
            line: 0,
            column: 0,
            message: "boom".into(),
            test: "t::alpha".into(),
            top: Some((dir.join("a.txt"), 0)),
        };
        let mark = oxide_editor::EditorDiagnostic {
            line: 0,
            start: 0,
            end: 3,
            message: "Test t::alpha failed: boom".into(),
            error: false,
            runtime: true,
        };
        wb.failed_marks
            .insert(editor, vec![(mark.message.clone(), failed.clone())]);
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        e.set_extra_diagnostics(vec![mark]);
        e.buffer.set_caret(1, false);
        assert_eq!(wb.failed_at_caret(&mut tree, editor), Some(failed));
        let fixes = wb.test_fix_commands(&mut tree, editor);
        let titles: Vec<&str> = fixes.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Run 'Test alpha'"],
            "no Debug: the type doesn't debug"
        );
        let CtxCommand::TestFix(fix) = wb.ctx_commands[fixes[0].tag].clone() else {
            panic!("a test fix")
        };
        wb.apply_test_fix(&mut tree, fix);
        assert_eq!(
            wb.run.last.as_ref().map(|c| c.name.as_str()),
            Some("Test alpha")
        );
        // Past the mark: nothing.
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        let end = e.buffer.line(0).chars().count();
        e.buffer.set_caret(end.max(4), false);
        assert!(wb.test_fix_commands(&mut tree, editor).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Breadcrumbs (D-143): the project, folders and file, with icons.
    #[test]
    fn breadcrumbs_show_the_path_to_the_file() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let crumbs = wb.crumbs_now(&mut tree);
        let texts: Vec<&str> = crumbs.iter().map(|c| c.text.as_str()).collect();
        let root = dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(texts, [root.as_str(), "a.txt"]);
        assert_eq!(crumbs[0].icon.as_ref(), Some(oxide_ui::icons::module()));
        assert!(crumbs[1].icon.is_some(), "the file's icon");
        assert_eq!(crumbs[0].target, breadcrumbs::Target::Folder(dir.clone()));
        assert_eq!(
            crumbs[1].target,
            breadcrumbs::Target::File(dir.join("a.txt"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Breadcrumb popups (D-145): a folder lists its folders then files,
    /// the next crumb selected; choosing a file opens it, choosing a
    /// folder lists that one.
    #[test]
    fn breadcrumb_popups_list_a_folder_and_open_a_file() {
        use breadcrumbs::Target;
        let (mut tree, mut wb, dir) = bench();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/d.txt"), "delta\n").unwrap();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let rows = wb.crumb_children(&mut tree, &Target::Folder(dir.clone()));
        let names: Vec<&str> = rows.iter().map(|(c, _)| c.text.as_str()).collect();
        assert_eq!(names, ["sub", "a.txt", "b.txt", "c.txt"]);
        let anchor = oxide_render::Rect::new(10.0, 780.0, 40.0, 20.0);
        wb.crumb_popup.show(&mut tree, anchor, rows, Some(1));
        tree.perform_action(&oxide_ui::kit::actions::MOVE_DOWN);
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        wb.run_crumbs(&mut tree);
        assert!(!wb.crumb_popup.is_open());
        assert_eq!(wb.editors.active().unwrap().path, dir.join("b.txt"));
        // A folder: its contents in the same place.
        let rows = wb.crumb_children(&mut tree, &Target::Folder(dir.clone()));
        wb.crumb_popup.show(&mut tree, anchor, rows, Some(0));
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        wb.run_crumbs(&mut tree);
        assert!(wb.crumb_popup.is_open());
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        wb.run_crumbs(&mut tree);
        assert_eq!(wb.editors.active().unwrap().path, dir.join("sub/d.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The status bar's file format (D-146): a CRLF file shows CRLF, is
    /// `\n` in memory and saves as CRLF; switching to LF from the popup
    /// is a change to save, and saves LF.
    #[test]
    fn line_separators_show_convert_and_save() {
        let (mut tree, mut wb, dir) = bench();
        let f = dir.join("crlf.txt");
        std::fs::write(&f, "one\r\n  two\r\n").unwrap();
        wb.open(&mut tree, &f).unwrap();
        wb.update_status(&mut tree);
        let texts: Vec<String> = tree
            .get_mut_quiet::<status::Segments>(wb.status_right)
            .unwrap()
            .segments()
            .iter()
            .map(|s| s.text.clone())
            .collect();
        assert_eq!(texts, ["1:1", "CRLF", "UTF-8", "4 spaces"]);
        let editor = wb.editors.docs[0].editor;
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text(), "one\n  two\n");
        assert!(!e.is_dirty());
        // Choose LF in the popup.
        let anchor = oxide_render::Rect::new(900.0, 780.0, 30.0, 20.0);
        let rows = vec![
            ("LF".to_string(), oxide_text::LineEnding::Lf),
            ("CRLF".to_string(), oxide_text::LineEnding::CrLf),
        ];
        wb.line_endings.show(&mut tree, anchor, rows, Some(1));
        tree.perform_action(&oxide_ui::kit::actions::MOVE_UP);
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        wb.run_status(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert!(e.is_dirty(), "a new separator is a change to save");
        wb.editors.save_all(&mut tree);
        assert_eq!(std::fs::read(&f).unwrap(), b"one\n  two\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A UTF-16 file (D-150) opens, shows its encoding, and saves back
    /// byte for byte.
    #[test]
    fn utf16_files_open_and_save_as_they_were() {
        let (mut tree, mut wb, dir) = bench();
        let f = dir.join("wide.txt");
        let bytes: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain("hé\r\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        std::fs::write(&f, &bytes).unwrap();
        wb.open(&mut tree, &f).unwrap();
        wb.update_status(&mut tree);
        let texts: Vec<String> = tree
            .get_mut_quiet::<status::Segments>(wb.status_right)
            .unwrap()
            .segments()
            .iter()
            .map(|s| s.text.clone())
            .collect();
        assert!(texts.contains(&"UTF-16LE".to_string()), "{texts:?}");
        let editor = wb.editors.docs[0].editor;
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text(), "hé\n");
        e.save();
        assert_eq!(std::fs::read(&f).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Settings (D-160) reach the editors: the minimap, the font, and the
    /// indent of a file that shows none of its own; a project value wins.
    #[test]
    fn settings_apply_to_editors() {
        use serde_json::Value;
        use settings::Scope;
        let (mut tree, mut wb, dir) = bench();
        wb.settings.load(&dir.join("settings.toml"));
        wb.settings
            .set("editor.minimap", Some(Value::Bool(false)), Scope::Global);
        wb.settings
            .set("editor.font.size", Some(Value::from(16)), Scope::Global);
        wb.settings.set(
            "editor.font.line_height",
            Some(Value::from(24)),
            Scope::Global,
        );
        wb.settings
            .set("editor.indent.size", Some(Value::from(2)), Scope::Global);
        wb.settings
            .set("editor.indent.size", Some(Value::from(3)), Scope::Project);
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.run_settings(&mut tree);
        let editor = wb.editors.docs[0].editor;
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert!(!e.minimap());
        assert_eq!((e.font_size(), e.line_height()), (16.0, 24.0));
        assert_eq!(e.buffer.format().indent.width, 3, "the project's");
        // Saved: only what differs from the defaults, nested.
        wb.save_settings();
        let text = std::fs::read_to_string(dir.join("settings.toml")).unwrap();
        assert!(
            text.contains("minimap = false") && text.contains("[editor.font]"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Keymap overrides (D-162) reach the window's keymap: the defaults
    /// with them applied, the menu told to rebuild; back again when
    /// they're removed.
    #[test]
    fn keymap_overrides_apply_to_the_window() {
        use oxide_ui::kit::Keystroke;
        let (_tree, mut wb, dir) = bench();
        let mut km = Keymap::default();
        km.bind("cmd+l", GOTO_LINE);
        let mut reg = ActionRegistry::default();
        reg.register_owned(GOTO_LINE, "Line/Column…".into());
        assert!(!wb.keymap(&mut km, &reg), "nothing to change at first");
        let mut o = std::collections::BTreeMap::new();
        o.insert(GOTO_LINE.as_str().to_string(), vec!["cmd+g".to_string()]);
        wb.settings.set_keymap(o);
        assert!(wb.keymap(&mut km, &reg), "the menu rebuilds");
        assert_eq!(km.lookup(&Keystroke::parse("cmd+g").unwrap()), [GOTO_LINE]);
        assert!(km.lookup(&Keystroke::parse("cmd+l").unwrap()).is_empty());
        assert!(!wb.keymap(&mut km, &reg), "once");
        wb.settings.set_keymap(Default::default());
        assert!(wb.keymap(&mut km, &reg));
        assert_eq!(km.lookup(&Keystroke::parse("cmd+l").unwrap()), [GOTO_LINE]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The documentation (D-431): built from the keymap in effect (an
    /// override shows), opened by its action; links open pages and their
    /// sections, Back and Forward retrace them, the search lists sections
    /// and Enter opens the first; `action:` links come back to perform.
    #[test]
    fn the_documentation_window() {
        let (mut tree, mut wb, dir) = bench();
        let mut km = Keymap::default_macos();
        let mut reg = ActionRegistry::standard();
        install_builtin(&mut km, &mut reg);
        wb.keymap(&mut km, &reg);
        let keys = |wb: &Workbench| {
            wb.docs()
                .read_markdown("welcome", Some("opening-this-window"))
                .unwrap()
        };
        assert!(
            keys(&wb).contains("**Find Action…** (`⇧⌘A`)"),
            "{}",
            keys(&wb)
        );
        let mut o = std::collections::BTreeMap::new();
        o.insert("ide.findAction".to_string(), vec!["ctrl+alt+a".to_string()]);
        wb.settings.set_keymap(o);
        wb.keymap(&mut km, &reg);
        assert!(keys(&wb).contains("(`⌃⌥A`)"), "the user's own keys");
        assert!(wb.docs().find("reference-actions").is_some());

        perform(&mut wb, &mut tree, &DOCUMENTATION);
        assert_eq!(wb.docs_window.shown_page(), Some("welcome"));
        wb.docs_window.follow("doc:git#branches");
        assert!(wb.docs_window.poll(&mut tree).is_empty());
        assert_eq!(wb.docs_window.shown_page(), Some("git"));
        // A link to a section of the same page stays on it.
        wb.docs_window.follow("#commit");
        wb.docs_window.poll(&mut tree);
        assert_eq!(wb.docs_window.shown_page(), Some("git"));
        wb.docs_window.follow("doc:keymap");
        wb.docs_window.poll(&mut tree);
        assert_eq!(wb.docs_window.shown_page(), Some("keymap"));
        wb.docs_window
            .tree(&mut tree)
            .unwrap()
            .perform_action(&oxide_ui::kit::actions::NAVIGATE_BACK);
        wb.docs_window.poll(&mut tree);
        assert_eq!(wb.docs_window.shown_page(), Some("git"));
        wb.docs_window
            .tree(&mut tree)
            .unwrap()
            .perform_action(&oxide_ui::kit::actions::NAVIGATE_FORWARD);
        wb.docs_window.poll(&mut tree);
        assert_eq!(wb.docs_window.shown_page(), Some("keymap"));
        // Searching: the results, then Enter opens the best.
        wb.docs_window.set_search(&mut tree, "merge conflicts");
        wb.docs_window.poll(&mut tree);
        assert_eq!(wb.docs_window.shown_page(), None, "the results");
        wb.docs_window
            .tree(&mut tree)
            .unwrap()
            .perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        wb.docs_window.poll(&mut tree);
        assert_eq!(wb.docs_window.shown_page(), Some("git"));
        // A link to an action asks the IDE to perform it.
        wb.docs_window.follow("action:ide.settings");
        assert_eq!(wb.docs_window.poll(&mut tree), [SETTINGS]);
        // ⌘W closes it; it opens where it was.
        wb.docs_window
            .tree(&mut tree)
            .unwrap()
            .perform_action(&Action::new("editor.closeTab"));
        wb.docs_window.poll(&mut tree);
        assert!(!wb.docs_window.is_open());
        perform(&mut wb, &mut tree, &DOCUMENTATION);
        assert!(wb.docs_window.is_open());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The page's outline at the right (D-470): its sections, the first
    /// marked; a click scrolls the page there and marks it; narrow, it
    /// goes.
    #[test]
    fn the_documentation_outline_follows_the_page() {
        let (mut tree, mut wb, dir) = bench();
        let mut km = Keymap::default_macos();
        let mut reg = ActionRegistry::standard();
        install_builtin(&mut km, &mut reg);
        wb.keymap(&mut km, &reg);
        perform(&mut wb, &mut tree, &DOCUMENTATION);
        wb.docs_window.follow("doc:git");
        wb.docs_window.poll(&mut tree);
        assert_eq!(wb.docs_window.shown_page(), Some("git"));
        let mut text = oxide_render::TextSystem::new();
        let mut frame = |tree: &mut WidgetTree, wb: &mut Workbench, w: f32| {
            for _ in 0..3 {
                let t = wb.docs_window.tree(tree).unwrap();
                t.layout((w, 820.0), 2.0, &mut text);
                let mut scene = oxide_render::Scene::new(2.0);
                t.invalidate_all();
                t.paint(&mut scene, &mut text);
                wb.docs_window.poll(tree);
            }
        };
        frame(&mut tree, &mut wb, 1240.0);
        let (shown, items) = wb.docs_window.outline(&mut tree);
        assert!(shown && items.len() >= 4, "{items:?}");
        assert!(items[0].2 && !items[1].2, "the first marked at the top");
        assert_eq!(wb.docs_window.page_offset(&mut tree), 0.0);
        // A click on the third: the page scrolls to it, and it's marked.
        let r = items[2].1;
        let t = wb.docs_window.tree(&mut tree).unwrap();
        t.mouse_down(
            (r.x + 20.0, r.y + r.h / 2.0),
            winit::event::MouseButton::Left,
            1,
        );
        t.mouse_up(
            (r.x + 20.0, r.y + r.h / 2.0),
            winit::event::MouseButton::Left,
        );
        frame(&mut tree, &mut wb, 1240.0);
        assert!(wb.docs_window.page_offset(&mut tree) > 0.0, "scrolled");
        let (_, items) = wb.docs_window.outline(&mut tree);
        let marked: Vec<_> = items.iter().filter(|i| i.2).map(|i| i.0.as_str()).collect();
        assert_eq!(marked, [items[2].0.as_str()]);
        // Opened on a section before the window was ever laid out (the
        // outline shown only then, the page narrowing): it lands on the
        // section and marks it (D-473).
        let target = wb.docs_window.outline(&mut tree).1[2].0.clone();
        wb.docs_window
            .tree(&mut tree)
            .unwrap()
            .perform_action(&Action::new("editor.closeTab"));
        wb.docs_window.poll(&mut tree);
        wb.show_docs(&mut tree, Some(&format!("git#{target}")));
        wb.docs_window.poll(&mut tree);
        for _ in 0..3 {
            frame(&mut tree, &mut wb, 1240.0);
        }
        let (shown, items) = wb.docs_window.outline(&mut tree);
        assert!(shown);
        let marked: Vec<_> = items.iter().filter(|i| i.2).map(|i| i.0.as_str()).collect();
        assert_eq!(marked, [target.as_str()]);
        // Narrow: no room beside the page, so no outline.
        frame(&mut tree, &mut wb, 800.0);
        assert!(!wb.docs_window.outline(&mut tree).0);
        frame(&mut tree, &mut wb, 1240.0);
        assert!(wb.docs_window.outline(&mut tree).0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Go to Line:Column (⌘L): `line:column`, 1-based; Back returns.
    #[test]
    fn go_to_line_and_column() {
        let (mut tree, mut wb, dir) = bench();
        std::fs::write(dir.join("long.txt"), "a\nbcd\nefg\n").unwrap();
        wb.open(&mut tree, &dir.join("long.txt")).unwrap();
        perform(&mut wb, &mut tree, &GOTO_LINE);
        assert!(wb.goto_line.is_open());
        tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
            "3:2".into(),
        )));
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        wb.run_status(&mut tree);
        assert!(!wb.goto_line.is_open());
        let editor = wb.editors.docs[0].editor;
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.char_to_line_col(e.buffer.caret()), (2, 1));
        assert_eq!(tree.focused(), Some(editor));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The left column's two groups (D-220): Project over Structure, either
    /// alone filling the column, sliding as they come and go.
    #[test]
    fn left_split_tool_windows_share_the_column() {
        let (mut tree, mut wb, dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let mut text_after = oxide_render::TextSystem::new();
        let mut settle = |tree: &mut WidgetTree| {
            let mut frames = 0;
            while tree.update(1.0 / 120.0) {
                tree.layout((1200.0, 800.0), 1.0, &mut text);
                frames += 1;
            }
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            frames
        };
        let project = Action::new("toolwindow.project");
        let structure = Action::new("toolwindow.structure");
        let (top, bottom) = (wb.areas[0].deck, wb.areas[3].deck);
        let column = tree.frame(top);
        assert!(wb.area_visible(&mut tree, 0) && !wb.area_visible(&mut tree, 3));
        // Structure opens under Project.
        wb.stripe_clicked.set(true);
        perform(&mut wb, &mut tree, &structure);
        assert!(settle(&mut tree) > 5, "slid in");
        assert!(wb.area_visible(&mut tree, 0) && wb.area_visible(&mut tree, 3));
        let (t, b) = (tree.frame(top), tree.frame(bottom));
        assert_eq!((t.x, t.y, t.w), (column.x, column.y, column.w));
        assert!((t.h - b.h).abs() <= 1.0, "half the column each (D-221)");
        assert!(b.y > t.y + t.h, "under it, a gap between");
        assert_eq!(b.y + b.h, column.y + column.h);
        // Project closes: Structure grows to fill the column.
        wb.stripe_clicked.set(true);
        perform(&mut wb, &mut tree, &project);
        assert!(!wb.area_visible(&mut tree, 0) && wb.area_visible(&mut tree, 3));
        assert!(settle(&mut tree) > 5, "grew");
        let b = tree.frame(bottom);
        assert_eq!((b.y, b.h, b.w), (column.y, column.h, column.w), "fills it");
        // Project again: back over Structure at its height.
        wb.stripe_clicked.set(true);
        perform(&mut wb, &mut tree, &project);
        assert!(settle(&mut tree) > 5, "shrank back");
        assert!((tree.frame(top).h - tree.frame(bottom).h).abs() <= 1.0);
        assert_eq!(tree.frame(top).y, column.y);
        assert_eq!(wb.capture_state(&mut tree).sizes[3], Some(0.5));
        // Dragged to a quarter: that share stays, and is what's remembered.
        let avail = tree.frame(wb.areas[3].split).h - theme::metrics().island_gap;
        let quarter = (avail / 4.0).round();
        oxide_ui::kit::widgets::set_pane_size(&mut tree, wb.areas[3].split, quarter);
        wb.sync_pairs(&mut tree);
        tree.layout((1200.0, 800.0), 1.0, &mut text_after);
        assert_eq!(tree.frame(bottom).h, quarter);
        let share = wb.capture_state(&mut tree).sizes[3].unwrap();
        assert_eq!(share, quarter / avail);
        // A taller window: still a quarter (D-222), and the top the rest.
        for height in [1000.0, 600.0] {
            tree.layout((1200.0, height), 1.0, &mut text_after);
            wb.sync_pairs(&mut tree);
            tree.layout((1200.0, height), 1.0, &mut text_after);
            let avail = tree.frame(wb.areas[3].split).h - theme::metrics().island_gap;
            let b = (avail * share).round();
            assert_eq!(tree.frame(bottom).h, b, "{height}");
            assert_eq!(tree.frame(top).h, avail - b);
            assert!((b / avail - 0.25).abs() < 0.002, "still a quarter");
        }
        tree.layout((1200.0, 800.0), 1.0, &mut text_after);
        wb.sync_pairs(&mut tree);
        tree.layout((1200.0, 800.0), 1.0, &mut text_after);
        // Project and Structure close: the column goes.
        for a in [&project, &structure] {
            wb.stripe_clicked.set(true);
            perform(&mut wb, &mut tree, a);
        }
        settle(&mut tree);
        assert!(!is_pane_visible(&mut tree, wb.areas[0].split));
        // Structure alone: the column slides in with it filling it.
        wb.stripe_clicked.set(true);
        perform(&mut wb, &mut tree, &structure);
        assert!(settle(&mut tree) > 5);
        let b = tree.frame(bottom);
        assert_eq!((b.y, b.h, b.w), (column.y, column.h, column.w));
        assert!(!wb.area_visible(&mut tree, 0));
        // Hide All: both go with the column.
        wb.stripe_clicked.set(true);
        perform(&mut wb, &mut tree, &project);
        settle(&mut tree);
        perform(&mut wb, &mut tree, &HIDE_ALL_TOOL_WINDOWS);
        settle(&mut tree);
        assert!(!wb.area_visible(&mut tree, 0) && !wb.area_visible(&mut tree, 3));
        assert!(wb.areas[0].shown.is_none() && wb.areas[3].shown.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An editor tab's context menu (D-230): its rows fit the tab (no
    /// Close Tabs to the Left on the first), and its closes act on the
    /// right tabs.
    #[test]
    fn the_tab_menu_closes_the_right_tabs() {
        let (mut tree, mut wb, dir) = bench();
        let open = |wb: &mut Workbench, tree: &mut WidgetTree| {
            for n in ["a.txt", "b.txt", "c.txt"] {
                wb.open(tree, &dir.join(n)).unwrap();
            }
        };
        let names = |wb: &Workbench| -> Vec<String> {
            wb.editors
                .docs
                .iter()
                .map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        open(&mut wb, &mut tree);
        // The tab's tooltip is its path.
        let items = wb.editors.tab_items(&mut tree);
        assert_eq!(
            items[1].tooltip.as_deref(),
            Some(editors::shown_path(&dir.join("b.txt")).as_str())
        );
        let b = dir.join("b.txt");
        wb.run_tab_menu(&mut tree, TabMenu::CloseLeft, &b);
        assert_eq!(names(&wb), ["b.txt", "c.txt"]);
        wb.run_tab_menu(&mut tree, TabMenu::CloseRight, &b);
        assert_eq!(names(&wb), ["b.txt"]);
        open(&mut wb, &mut tree);
        wb.run_tab_menu(&mut tree, TabMenu::CloseOthers, &dir.join("c.txt"));
        assert_eq!(names(&wb), ["c.txt"]);
        // Split and Move: the tab goes to the new group; the old one stays,
        // empty (D-340).
        wb.run_tab_menu(&mut tree, TabMenu::SplitMoveDown, &dir.join("c.txt"));
        assert_eq!(names(&wb), ["c.txt"]);
        assert_eq!(wb.other_groups.len(), 1);
        assert!(wb.other_groups[0].docs.is_empty());
        wb.run_tab_menu(&mut tree, TabMenu::Close, &dir.join("c.txt"));
        assert!(wb.editors.docs.is_empty());
        assert!(wb.other_groups.is_empty(), "its group went");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Find window is unavailable without results (D-232): its stripe
    /// button hidden and ⌘3 off; with results it's there, and closing the
    /// last tab hides it again.
    /// The Run window stays available without runs (D-239, replacing
    /// D-238), saying "Nothing to show" until a run starts.
    #[test]
    fn run_says_nothing_to_show_without_runs() {
        let (mut tree, mut wb, dir) = bench();
        let run = run::Run::action();
        wb.run_runs(&mut tree);
        let (a, w) = wb.find_tool_window(&run).unwrap();
        assert!(
            !tree.is_hidden(wb.areas[a].windows[w].2),
            "its button stays"
        );
        assert!(oxide_ui::kit::WindowDelegate::validate_action(&wb, &run));
        let empty = wb.run.empty_state().unwrap();
        assert!(!tree.is_hidden(empty), "Nothing to show");
        wb.run.start(
            profile::RunConfig {
                name: "x".into(),
                program: "true".into(),
                args: Vec::new(),
                cwd: dir.clone(),
                env: Vec::new(),
                ..Default::default()
            },
            None,
        );
        wb.run.sync_empty(&mut tree);
        assert!(tree.is_hidden(empty), "a run about to start");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Debug window's empty state (D-239): shown until a session.
    #[test]
    fn debug_shows_how_to_start_until_a_session() {
        let (mut tree, mut wb, dir) = bench();
        wb.run_debug(&mut tree);
        let empty = wb.debug.empty_state().unwrap();
        assert!(!tree.is_hidden(empty));
        assert!(wb.debug.take_empty_links().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Indent guides (D-229) reach every tool window's tree, the Find
    /// window's too, deep inside its split (D-237).
    #[test]
    fn indent_guides_reach_the_find_tree() {
        use settings::Scope;
        let (mut tree, mut wb, dir) = bench();
        wb.settings.set(
            "appearance.tree_indent_guides",
            Some(serde_json::Value::from(true)),
            Scope::Global,
        );
        wb.apply_settings(&mut tree);
        let view = wb.usages.list().unwrap();
        let v = tree
            .get_mut_quiet::<oxide_ui::tree::TreeView>(view)
            .unwrap();
        assert!(!v.set_indent_guides(true), "already on");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_is_unavailable_without_results() {
        let (mut tree, mut wb, dir) = bench();
        let find = usages::Usages::action();
        let button = |wb: &Workbench| {
            let (a, w) = wb.find_tool_window(&find).unwrap();
            wb.areas[a].windows[w].2
        };
        wb.run_find_window(&mut tree);
        assert!(tree.is_hidden(button(&wb)));
        assert!(!oxide_ui::kit::WindowDelegate::validate_action(&wb, &find));
        let u = usages::Usage {
            path: dir.join("a.txt"),
            line: 0,
            start: 0,
            end: 5,
        };
        wb.usages.show_titled(
            &mut tree,
            usages::Kind::Occurrences,
            "alpha",
            vec![u],
            &dir,
            &|p: &Path| std::fs::read_to_string(p).ok(),
            false,
        );
        wb.run_find_window(&mut tree);
        assert!(!tree.is_hidden(button(&wb)));
        assert!(oxide_ui::kit::WindowDelegate::validate_action(&wb, &find));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A selection for an agent's prompt (D-261): its lines 1-based, a
    /// selection ending at a line's start leaving that line out; none
    /// without a selection.
    #[test]
    fn selections_attach_as_their_lines() {
        let mut e = EditorView::new("a\nb\nc\nd\n", None, Box::new(|_| Vec::new()));
        let path = Path::new("/p/x.rs");
        assert_eq!(selection_attachment(&e, path), None);
        e.select_range(2..6);
        assert_eq!(
            selection_attachment(&e, path),
            Some(agents::Attachment::Selection {
                path: path.into(),
                lines: (2, 3),
                text: "b\nc\n".into(),
            })
        );
        assert_eq!(tab_name("src/main.rs first"), "src\u{2215}main.rs first");
    }

    /// An agent writes a file (D-260): what it was comes back (none for a
    /// new file); Local History keeps it; the disk and an open editor have
    /// the new text, the editor's as one undoable edit; outside the
    /// project nothing is written by the agents' layer.
    #[test]
    fn an_agents_write_goes_through_history_and_open_editors() {
        let (mut tree, mut wb, dir) = bench();
        let a = dir.join("a.txt");
        wb.open(&mut tree, &a).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        let before = wb.agent_write(&mut tree, &a, "changed\n").unwrap();
        assert_eq!(before.as_deref(), Some("alpha\n"));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "changed\n");
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert_eq!(e.buffer.text(), "changed\n");
        assert!(e.buffer.can_undo(), "one undoable edit");
        let revs = wb.history.revisions(&a);
        assert_eq!(wb.history.text(&revs[0]).as_deref(), Some("alpha\n"));
        let new = dir.join("sub/new.txt");
        assert_eq!(wb.agent_write(&mut tree, &new, "x").unwrap(), None);
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Editing essentials through the workbench (D-251), on a file with no
    /// grammar: Extend Selection goes word, line, everything, and Shrink
    /// back; Move Statement moves the line; ⌘/ uses the language's token;
    /// a bookmark follows an edit and Show All Bookmarks lists it; Recent
    /// Files lists the files shown, the previous one selected, and Enter
    /// goes there.
    #[test]
    fn editing_essentials_work_through_the_workbench() {
        let (mut tree, mut wb, dir) = bench();
        wb.set_comments(vec![language::CommentContribution {
            extensions: vec!["txt"],
            line: Some("#"),
            block: None,
        }]);
        let code = dir.join("code.txt");
        std::fs::write(&code, "one two\nthree\n").unwrap();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        wb.track_recent();
        wb.open(&mut tree, &code).unwrap();
        wb.track_recent();
        let editor = wb.editors.active().unwrap().editor;
        tree.set_focus(Some(editor));
        let sel = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .selected_text()
        };
        let text = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .buffer
                .text()
        };
        perform(&mut wb, &mut tree, &actions::EXTEND_SELECTION);
        assert_eq!(sel(&mut tree), "one");
        perform(&mut wb, &mut tree, &actions::EXTEND_SELECTION);
        assert_eq!(sel(&mut tree), "one two");
        perform(&mut wb, &mut tree, &actions::EXTEND_SELECTION);
        assert_eq!(sel(&mut tree), "one two\nthree\n");
        perform(&mut wb, &mut tree, &actions::SHRINK_SELECTION);
        perform(&mut wb, &mut tree, &actions::SHRINK_SELECTION);
        assert_eq!(sel(&mut tree), "one", "back the way it came");
        // Move Statement without a grammar: the line.
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .set_caret(0, false);
        perform(&mut wb, &mut tree, &actions::MOVE_STATEMENT_DOWN);
        assert_eq!(text(&mut tree), "three\none two\n");
        // ⌘/ with the language's token.
        perform(&mut wb, &mut tree, &actions::COMMENT_LINE);
        assert_eq!(text(&mut tree), "three\n# one two\n");
        // A bookmark on line 1, moved by a line typed above it.
        perform(&mut wb, &mut tree, &actions::MOVE_UP);
        perform(&mut wb, &mut tree, &actions::TOGGLE_BOOKMARK);
        assert_eq!(wb.bookmarks, [(code.clone(), 1)]);
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .set_caret(0, false);
        perform(&mut wb, &mut tree, &actions::INSERT_NEWLINE);
        wb.sync_bookmarks(&mut tree);
        assert_eq!(wb.bookmarks, [(code.clone(), 2)], "moved by the edit");
        perform(&mut wb, &mut tree, &actions::SHOW_BOOKMARKS);
        assert_eq!(wb.list_popup.as_ref().unwrap().1, [(code.clone(), Some(2))]);
        // Recent Files: the active file first, the one before selected;
        // Enter opens it.
        perform(&mut wb, &mut tree, &actions::RECENT_FILES);
        let targets: Vec<PathBuf> = wb
            .list_popup
            .as_ref()
            .unwrap()
            .1
            .iter()
            .map(|t| t.0.clone())
            .collect();
        assert_eq!(targets, [code.clone(), dir.join("a.txt")]);
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.run_list_popup(&mut tree);
        assert_eq!(wb.editors.active().unwrap().path, dir.join("a.txt"));
        assert!(wb.list_popup.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Several files at once (D-251): Cut then Paste moves them all, Copy
    /// then Paste copies them all (a taken name getting a free one).
    #[test]
    fn several_files_cut_copy_and_paste() {
        let (mut tree, mut wb, dir) = bench();
        std::fs::create_dir_all(dir.join("dest")).unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        wb.run_ctx_act(&mut tree, CtxAct::CopyFile(vec![a.clone(), b.clone()]));
        wb.run_ctx_act(&mut tree, CtxAct::PasteInto(dir.clone()));
        assert!(dir.join("a_copy.txt").is_file() && dir.join("b_copy.txt").is_file());
        wb.run_ctx_act(&mut tree, CtxAct::CutFile(vec![a.clone(), b.clone()]));
        wb.run_ctx_act(&mut tree, CtxAct::PasteInto(dir.join("dest")));
        assert!(dir.join("dest/a.txt").is_file() && dir.join("dest/b.txt").is_file());
        assert!(!a.exists() && !b.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The window going to the background or coming back (D-249): both
    /// stripes repaint, their buttons dimmed or not.
    #[test]
    fn stripes_repaint_when_the_window_changes_focus() {
        use oxide_ui::kit::WindowDelegate;
        let (mut tree, mut wb, dir) = bench();
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        assert!(!tree.has_damage());
        for focused in [false, true] {
            tree.set_window_focused(focused);
            wb.window_focus_changed(&mut tree, focused);
            let left = tree.frame(wb.stripes[0]);
            assert!(left.w > 0.0);
            assert!(tree.has_damage(), "focused: {focused}");
            let damage = tree
                .paint(&mut scene, &mut text)
                .expect("a partial repaint");
            assert!(
                damage.iter().any(|d| d.intersect(&left) == left),
                "{damage:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Moving files (D-248): Rename keeps the tab (its editor, unsaved
    /// edit, undo) and moves its breakpoints; a new extension opens it
    /// again; a drop moves into a folder; renaming a folder moves the tabs
    /// inside; Cut then Paste moves.
    #[test]
    fn moves_keep_tabs_and_follow_folders() {
        let (mut tree, mut wb, dir) = bench();
        let a = dir.join("a.txt");
        wb.open(&mut tree, &a).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .paste("edit ");
        wb.debug.breakpoints.toggle(&a, 0);
        wb.run_file_prompt(&mut tree, FilePrompt::Rename(a.clone()), "renamed.txt");
        let to = dir.join("renamed.txt");
        assert!(!a.exists());
        assert_eq!(
            std::fs::read_to_string(&to).unwrap(),
            "edit alpha\n",
            "saved, then moved"
        );
        let d = wb.editors.active().unwrap();
        assert_eq!(
            (d.editor, &d.path),
            (editor, &to),
            "the same editor, at the new path"
        );
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        assert_eq!(e.path.as_deref(), Some(to.as_path()));
        assert!(e.buffer.can_undo(), "undo kept");
        assert_eq!(wb.debug.breakpoints.list[0].path, to);
        // A new extension: opened again from there.
        wb.run_file_prompt(&mut tree, FilePrompt::Rename(to.clone()), "renamed.md");
        let d = wb.editors.active().unwrap();
        assert_eq!(d.path, dir.join("renamed.md"));
        assert_ne!(d.editor, editor);
        // A drop on a folder, then the folder renamed: the tab follows.
        let b = dir.join("b.txt");
        std::fs::create_dir_all(dir.join("dest")).unwrap();
        wb.open(&mut tree, &b).unwrap();
        wb.handle().project_drop(vec![b.clone()], dir.join("dest"));
        wb.run_context_menus(&mut tree);
        assert!(dir.join("dest/b.txt").is_file() && !b.exists());
        wb.run_file_prompt(&mut tree, FilePrompt::Rename(dir.join("dest")), "moved");
        assert_eq!(wb.editors.active().unwrap().path, dir.join("moved/b.txt"));
        // Not into itself.
        wb.start_move(&mut tree, vec![(dir.join("moved"), dir.join("moved/in"))]);
        assert!(dir.join("moved").is_dir() && wb.notice.take().is_some());
        // Cut, then Paste: moved, and the clipboard's empty again.
        wb.run_ctx_act(&mut tree, CtxAct::CutFile(vec![dir.join("c.txt")]));
        wb.run_ctx_act(&mut tree, CtxAct::PasteInto(dir.join("moved")));
        assert!(dir.join("moved/c.txt").is_file() && !dir.join("c.txt").exists());
        assert_eq!(wb.file_clipboard, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Copy then Paste (D-248): copied where the name's free; where it's
    /// taken, a free name is offered (`c_copy.txt`); folders copy whole,
    /// but not into themselves.
    #[test]
    fn copies_paste_with_free_names() {
        let (mut tree, mut wb, dir) = bench();
        let c = dir.join("c.txt");
        std::fs::create_dir_all(dir.join("sub/deep")).unwrap();
        std::fs::write(dir.join("sub/deep/x.txt"), "x").unwrap();
        wb.run_ctx_act(&mut tree, CtxAct::CopyFile(vec![c.clone()]));
        wb.run_ctx_act(&mut tree, CtxAct::PasteInto(dir.join("sub")));
        assert!(
            dir.join("sub/c.txt").is_file() && c.is_file(),
            "copied, still there"
        );
        wb.run_ctx_act(&mut tree, CtxAct::PasteInto(dir.clone()));
        assert_eq!(
            wb.file_prompt_for,
            Some(FilePrompt::CopyAs(c.clone(), dir.clone())),
            "its name's taken: asked"
        );
        assert_eq!(free_name(&dir, "c.txt"), "c_copy.txt");
        wb.run_file_prompt(
            &mut tree,
            FilePrompt::CopyAs(c.clone(), dir.clone()),
            "c_copy.txt",
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("c_copy.txt")).unwrap(),
            "gamma\n"
        );
        assert_eq!(free_name(&dir, "c.txt"), "c_copy2.txt");
        // A folder, whole; not into itself.
        wb.run_ctx_act(&mut tree, CtxAct::CopyFile(vec![dir.join("sub")]));
        wb.run_ctx_act(&mut tree, CtxAct::PasteInto(dir.join("sub/deep")));
        assert!(
            wb.notice
                .take()
                .is_some_and(|n| n.contains("inside itself"))
        );
        std::fs::create_dir_all(dir.join("other")).unwrap();
        wb.run_ctx_act(&mut tree, CtxAct::PasteInto(dir.join("other")));
        assert!(dir.join("other/sub/deep/x.txt").is_file());
        assert_eq!(stem_len("main.rs"), 4);
        assert_eq!(stem_len(".gitignore"), 10);
        assert_eq!(stem_len("Makefile"), 8);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The project tree's menu and file operations (D-244): the menu's
    /// rows (no Rename or Delete for the project itself); New File makes
    /// and opens a file (folders made on the way), New Directory makes
    /// one; Rename moves a file and its open tab follows; the editor's
    /// menu lists its actions.
    #[test]
    fn file_menus_make_rename_and_list() {
        let (mut tree, mut wb, dir) = bench();
        let titles = |wb: &Workbench| -> Vec<CtxAct> {
            wb.ctx_menu
                .as_ref()
                .map(|m| m.2.clone())
                .unwrap_or_default()
        };
        wb.show_project_menu(&mut tree, &dir.clone(), (10.0, 10.0));
        assert!(
            !titles(&wb)
                .iter()
                .any(|a| matches!(a, CtxAct::Rename(_) | CtxAct::Delete(_)))
        );
        let a = dir.join("a.txt");
        wb.show_project_menu(&mut tree, &a, (10.0, 10.0));
        assert!(titles(&wb).contains(&CtxAct::Rename(a.clone())));
        assert!(titles(&wb).contains(&CtxAct::Delete(vec![a.clone()])));
        assert!(
            titles(&wb).contains(&CtxAct::NewFile(dir.clone())),
            "beside the file"
        );
        // New File (with a folder on the way), New Directory.
        wb.run_file_prompt(&mut tree, FilePrompt::NewFile(dir.clone()), "src/new.rs");
        assert!(dir.join("src/new.rs").is_file());
        assert_eq!(
            wb.editors.active().unwrap().path,
            dir.join("src/new.rs"),
            "opened"
        );
        wb.run_file_prompt(&mut tree, FilePrompt::NewDir(dir.clone()), "empty/inner");
        assert!(dir.join("empty/inner").is_dir());
        // New ▸ a kind of file (D-426): its extension added when missing,
        // not doubled when typed.
        wb.run_file_prompt(&mut tree, FilePrompt::NewTyped(dir.clone(), "rs"), "lib");
        assert!(dir.join("lib.rs").is_file());
        wb.run_file_prompt(
            &mut tree,
            FilePrompt::NewTyped(dir.clone(), "rs"),
            "main.rs",
        );
        assert!(dir.join("main.rs").is_file() && !dir.join("main.rs.rs").exists());
        // Rename an open file: its tab follows it.
        wb.open(&mut tree, &a).unwrap();
        wb.run_file_prompt(&mut tree, FilePrompt::Rename(a.clone()), "renamed.txt");
        assert!(!a.exists() && dir.join("renamed.txt").is_file());
        let open: Vec<PathBuf> = wb.editors.docs.iter().map(|d| d.path.clone()).collect();
        assert!(
            open.contains(&dir.join("renamed.txt")) && !open.contains(&a),
            "{open:?} {:?}",
            wb.notice
        );
        // The editor's menu.
        wb.show_editor_menu(&mut tree, &dir.join("renamed.txt"), (10.0, 10.0));
        let acts = titles(&wb);
        for act in [
            actions::COPY,
            actions::FIND_USAGES,
            actions::RENAME,
            actions::REFORMAT_CODE,
        ] {
            assert!(acts.contains(&CtxAct::Action(act.clone())), "{act}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The title bar's gear (D-327): a click opens its menu, another
    /// closes it; Configure Keymap… opens Settings on its Keymap page.
    #[test]
    fn the_gear_opens_its_menu_and_settings() {
        let (mut tree, mut wb, _dir) = bench();
        let r = oxide_render::Rect::new(1360.0, 5.0, 30.0, 30.0);
        wb.gear_clicked.set(Some(r));
        wb.run_gear(&mut tree);
        assert!(wb.gear_menu.is_some(), "its menu open");
        assert!(tree.get_mut_quiet::<gear::Gear>(wb.gear).unwrap().open);
        // A click again closes it.
        wb.gear_clicked.set(Some(r));
        wb.run_gear(&mut tree);
        assert!(wb.gear_menu.is_none());
        // Configure Keymap…: Settings, on its Keymap page.
        wb.gear_clicked.set(Some(r));
        wb.run_gear(&mut tree);
        wb.gear_menu
            .as_ref()
            .unwrap()
            .1
            .set(Some(gear::CONFIGURE_KEYMAP));
        wb.run_gear(&mut tree);
        assert!(wb.gear_menu.is_none());
        assert!(wb.settings_dialog.draft().is_some(), "Settings open");
        wb.run_settings_dialog(&mut tree);
        assert_eq!(
            wb.settings_dialog.page().as_deref(),
            Some(settings_dialog::KEYMAP_PAGE)
        );
    }

    /// Tool window controls (D-241): shown while the window holds the
    /// focus; Move To another side moves its content and stripe button
    /// (the right stripe always shows: Notifications is there, D-326) and
    /// is remembered; the header's — hides it.
    #[test]
    fn tool_window_controls_show_move_and_hide() {
        let (mut tree, mut wb, dir) = bench();
        let project = Action::new("toolwindow.project");
        let i = wb
            .tool_controls
            .iter()
            .position(|c| c.0 == project)
            .unwrap();
        let wrap = wb.tool_controls[i].1;
        assert_eq!(
            wb.tool_controls[i].2,
            [ControlKind::Options, ControlKind::Hide]
        );
        wb.sync_tool_controls(&mut tree);
        assert!(tree.is_hidden(wrap), "not hovered or focused");
        perform(&mut wb, &mut tree, &project);
        wb.sync_tool_controls(&mut tree);
        assert!(!tree.is_hidden(wrap), "focused inside");
        // The right stripe holds Notifications (D-326) from the start.
        assert!(!tree.is_hidden(wb.stripes[1]));
        wb.move_tool_window(&mut tree, &project, Anchor::Right, true);
        let (a, w) = wb.find_tool_window(&project).unwrap();
        assert_eq!(a, Anchor::Right.index());
        assert_eq!(tree.parent(wb.areas[a].windows[w].2), Some(wb.stripes[1]));
        assert!(!tree.is_hidden(wb.stripes[1]));
        assert!(wb.area_visible(&mut tree, a), "still showing, on the right");
        let saved = wb.capture_state(&mut tree);
        assert_eq!(
            saved.anchors.get("project").map(String::as_str),
            Some("right")
        );
        // Its — hides it.
        wb.control_clicks.borrow_mut().push((i, 1));
        wb.run_tool_controls(&mut tree);
        assert!(!wb.area_visible(&mut tree, a));
        // Back to the left: its button leaves the right stripe (which
        // keeps Notifications).
        let button = wb.areas[a].windows[w].2;
        wb.move_tool_window(&mut tree, &project, Anchor::Left, false);
        assert_ne!(tree.parent(button), Some(wb.stripes[1]));
        assert!(!tree.is_hidden(wb.stripes[1]));
        assert_eq!(
            wb.find_tool_window(&project).unwrap().0,
            Anchor::Left.index()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The File menu's projects are enabled in the menu bar (they never
    /// were before ADR 0022), and asking for one hands the app a window
    /// request.
    #[test]
    fn the_file_menus_projects_are_enabled_and_ask_for_windows() {
        let (mut tree, mut wb, _dir) = bench();
        for a in [
            NEW_PROJECT,
            OPEN_PROJECT,
            CLONE_REPOSITORY,
            SHOW_WELCOME,
            CLOSE_PROJECT,
        ] {
            assert!(wb.validate_action(&a), "{a} is enabled");
        }
        wb.perform_action_without_cx(&mut tree, &SHOW_WELCOME);
        assert_eq!(wb.windows_asked, vec![vec!["--welcome".to_string()]]);
        wb.open_project(std::path::Path::new("/p/other"));
        assert_eq!(wb.projects_to_open, [PathBuf::from("/p/other")]);
    }

    #[test]
    fn tool_windows_toggle_intellij_style() {
        let (mut tree, mut wb, dir) = bench();
        wb.open(&mut tree, &dir.join("a.txt")).unwrap();
        let editor = wb.editors.docs[0].editor;
        let project = Action::new("toolwindow.project");
        assert_eq!(
            project, PROJECT_TOOL_WINDOW,
            "the menu's Project item drives it"
        );
        // Open at start but not focused: the first toggle focuses it.
        perform(&mut wb, &mut tree, &project);
        let content = wb.areas[0].windows[0].1;
        let focused = tree.focused().expect("focus moved");
        assert!(
            tree.is_descendant_or_self(focused, content),
            "focus is inside the tool window"
        );
        assert!(is_pane_visible(&mut tree, wb.areas[0].split));
        // Focused: the toggle hides it and returns to the editor.
        perform(&mut wb, &mut tree, &project);
        assert!(!is_pane_visible(&mut tree, wb.areas[0].split));
        assert_eq!(tree.focused(), Some(editor));
        // A bottom tool window opens its own area.
        perform(&mut wb, &mut tree, &Action::new("toolwindow.problems"));
        assert!(is_pane_visible(&mut tree, wb.areas[1].split));
        perform(&mut wb, &mut tree, &HIDE_ALL_TOOL_WINDOWS);
        assert!(!is_pane_visible(&mut tree, wb.areas[1].split));
        // Shown but not focused: its stripe button hides it (the keys
        // would focus it).
        perform(&mut wb, &mut tree, &project);
        tree.set_focus(Some(editor));
        wb.stripe_clicked.set(true);
        perform(&mut wb, &mut tree, &project);
        assert!(!is_pane_visible(&mut tree, wb.areas[0].split));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
