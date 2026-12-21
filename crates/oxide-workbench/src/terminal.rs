//! The Terminal tool window (⌥F12, D-129), as IntelliJ's: a session per
//! tab ("Local", "Local (2)", …), each the user's login shell in the
//! project root. Opening the tool window with no session starts one (or
//! the sessions of last time, S12); + (or ⌘T) adds a tab; ⌘W in the
//! terminal or a tab's × closes one; a shell that exits closes its tab.
//! When the last one closes, the tool window hides, and showing it again
//! starts a new one. The ⌄ beside + (D-444) starts another shell
//! installed, an SSH session, or opens the Terminal's settings.
//!
//! S12 (D-786 to D-794): tabs split into groups (Split Right/Down, Split
//! and Move, a tab dragged to an edge, Unsplit, Go to Next/Previous
//! Splitter), each group with its own tabs once there are several; a tab
//! renamed, moved to the editor area and back; ⌘F's find bar
//! (`find.rs`); ⌘K clears; ⌃→/⌃← and ⌃↓ switch tabs; completion at the
//! prompt (`completion.rs`); files dropped insert their paths; and the
//! sessions kept across restarts (names, folders).

pub mod completion;
mod find;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use oxide_render::{Quad, Rect};
use oxide_terminal::{Session, TerminalOptions, TerminalView};
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{
    Axis, ContextMenu, IconBar, MenuEntry, MenuRow, Panel, Side, SplitOptions, TabBar, TabDrag,
    TabItem,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;
use serde_json::{Value, json};

use crate::editors::TabRequest;
use crate::find::Query;
use crate::language::ShellCommand;
use crate::{Anchor, ToolWindow};

/// ⌘T: a new session (IntelliJ's Terminal "New Session").
pub const NEW_SESSION: Action = Action::new("terminal.newSession");
/// ⌘T with the focus in a session (S15): a new one, as IntelliJ's; ⌘T
/// elsewhere is Update Project.
pub const NEW_SESSION_HERE: Action = Action::new("terminal.newSessionHere");
/// ⌘K with the focus in a session (S12): clear it (IntelliJ's Clear
/// Buffer). Elsewhere ⌘K is Commit.
pub const CLEAR: Action = Action::new("terminal.clear");
/// ⌘↑ / ⌘↓ in a session (S21): scroll to the previous or next command's
/// prompt (IntelliJ's Select Previous/Next Block).
pub const PREVIOUS_COMMAND: Action = Action::new("terminal.previousCommand");
pub const NEXT_COMMAND: Action = Action::new("terminal.nextCommand");
/// ⌘⏎ in a session (S21, Run Commands using IDE): the command line typed
/// runs as a run configuration when the IDE can run it, else in the shell.
pub const RUN_WITH_IDE: Action = Action::new("terminal.runWithIde");
/// Rename the session (S12).
pub const RENAME_SESSION: Action = Action::new("terminal.renameSession");
/// ⌥⇧↩ in a session (S12): move it to an editor tab.
pub const MOVE_TO_EDITOR: Action = Action::new("terminal.moveToEditor");
/// A session in an editor tab back to the Terminal tool window (S12).
pub const MOVE_TO_TOOL_WINDOW: Action = Action::new("terminal.moveToToolWindow");
/// ⌃↓ in a session (S12): the list of its group's tabs (IntelliJ's Show
/// List of Tabs).
pub const SHOW_TABS: Action = Action::new("terminal.showTabs");
/// ⌃Space in a session (S12): command completion.
pub const COMPLETE: Action = Action::new("terminal.complete");
/// ⌥⇧⇥ (S12): the previous split's session (Go to Previous Splitter).
pub const PREVIOUS_SPLITTER: Action = Action::new("editor.previousSplitter");

/// The header's buttons after the tabs (D-444): + and ⌄.
const NEW_SESSION_BUTTON: usize = 0;
const OPTIONS_BUTTON: usize = 1;

/// A tab dropped this near a group's edge (a fraction of its size) splits
/// it there (S12).
const EDGE: f32 = 0.25;

/// The start of a tab's history file's name (D-861): `history-<n>-<shell>`.
const HISTORY_PREFIX: &str = "history-";

/// What a new session runs.
#[derive(Clone, Debug, PartialEq)]
enum Launch {
    /// The shell in the settings (the user's own if none): "Local".
    Default,
    /// A shell from the ⌄ menu (its path): titled by its name.
    Shell(String),
    /// `ssh` to a host (`user@host`): titled by it.
    Ssh(String),
    /// A command an agent runs (S11, D-692), through the shell, in the
    /// project: its tab stays when it ends, and is known by its tag.
    Command { tag: u64, command: String },
    /// A program run directly, titled (D-896: a shell inside a container,
    /// from the Services window). Not kept for next time.
    Program { title: String, argv: Vec<String> },
}

/// A session to start on the next `sync`: what it runs, in which folder
/// (else the settings'), named what (a restored or renamed session), in
/// which group (by its cell; else the current one).
struct Start {
    launch: Launch,
    dir: Option<PathBuf>,
    name: Option<String>,
    group: Option<WidgetId>,
    /// Shown and focused (not an agent's command, not restored behind the
    /// selected one).
    select: bool,
    /// A restored session's own history file (D-861), by name.
    history: Option<String>,
}

/// A session's tab: its pane (the find bar, when open, over the view),
/// its view, its title's base ("Local", "zsh", a host) and its number
/// among those ("Local (2)"), the name it was given, and whether its
/// session ended with the tab kept open (D-453).
struct Tab {
    pane: WidgetId,
    view: WidgetId,
    base: String,
    n: usize,
    /// Renamed (S12): shown instead of the base and number.
    name: Option<String>,
    ended: bool,
    /// An agent's command's tab (D-692): its tag.
    tag: Option<u64>,
    launch: Launch,
    find: Option<find::FindBar>,
    /// Its own command history's file (D-861), by name in the history
    /// folder: a local shell's that keeps one.
    history: Option<String>,
}

impl Tab {
    fn title(&self) -> String {
        match &self.name {
            Some(n) => n.clone(),
            None => tab_title(&self.base, self.n),
        }
    }
}

/// A group of tabs (S12): its cell (in the root, or a split's side), its
/// own row of tabs (shown once there are several groups; the header's
/// tabs are the only group's), and the deck of its sessions.
struct Group {
    cell: WidgetId,
    head: WidgetId,
    bar: WidgetId,
    deck: WidgetId,
    tabs: Vec<Tab>,
    selected: Option<usize>,
    requests: Rc<RefCell<Vec<TabRequest>>>,
    /// The titles and spinners last shown on its bar.
    shown: Vec<(String, bool)>,
}

/// When a tab is named by the title the program sets (D-453).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleMode {
    Never,
    /// While a command runs (RustRover's default).
    #[default]
    Running,
    Always,
}

/// What Settings ▸ Tools ▸ Terminal asks (D-453), set by the workbench.
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalSettings {
    /// The shell "Local" tabs start (empty: the user's own).
    pub shell: String,
    /// Where they start (empty: the project's folder; relative: in it).
    pub start_dir: String,
    /// Added to their environment.
    pub env: Vec<(String, String)>,
    /// Their tabs' name ("Local").
    pub tab_name: String,
    pub title: TitleMode,
    /// A tab closes when its session ends (else it stays, saying so).
    pub close_on_exit: bool,
    /// The bell (BEL) plays the system's alert.
    pub bell: bool,
    /// Completion's popup shows as you type (S12); ⌃Space always.
    pub completion: bool,
    pub view: TerminalOptions,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            shell: String::new(),
            start_dir: String::new(),
            env: Vec::new(),
            tab_name: "Local".into(),
            title: TitleMode::Running,
            close_on_exit: true,
            bell: true,
            completion: true,
            view: TerminalOptions {
                ide_actions: kept_actions(&[]),
                ..Default::default()
            },
        }
    }
}

/// `KEY=value` pairs, separated by `;` or new lines (IntelliJ's field);
/// blanks and pairs without a name left out.
pub fn parse_env(text: &str) -> Vec<(String, String)> {
    text.split([';', '\n'])
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
        })
        .collect()
}

/// The shell's arguments to run `command` and exit (D-692): `-l -c` for
/// a Unix shell (a login shell, as Local tabs), `/C` for `cmd`, and
/// `-Command` for PowerShell.
fn command_args(shell: &str, command: &str) -> Vec<String> {
    let name = std::path::Path::new(shell)
        .file_stem()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match name.as_str() {
        "cmd" => vec!["/C".into(), command.into()],
        "powershell" | "pwsh" => vec!["-NoLogo".into(), "-Command".into(), command.into()],
        _ => vec!["-l".into(), "-c".into(), command.into()],
    }
}

/// A tab's title: its base, numbered from the second ("Local (2)").
fn tab_title(base: &str, n: usize) -> String {
    if n == 1 {
        base.to_string()
    } else {
        format!("{base} ({n})")
    }
}

/// ⌄'s menu while it's open: its overlay, the row chosen, and the shells
/// it offered (rows 0..).
type OpenMenu = (WidgetId, Rc<Cell<Option<usize>>>, Vec<String>);

/// What a session's menu (its tab's, or a right-click in it) does (S12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAct {
    NewSession,
    Rename,
    MoveToEditor,
    MoveToToolWindow,
    SplitRight,
    SplitDown,
    SplitMoveRight,
    SplitMoveDown,
    Unsplit,
    Close,
    CloseOthers,
    CloseAll,
    Copy,
    Paste,
    SelectAll,
    Find,
    Clear,
}

/// A session's menu while it's open: its overlay, the row chosen, the
/// session's view, and what each row does.
type SessionMenu = (WidgetId, Rc<Cell<Option<usize>>>, WidgetId, Vec<MenuAct>);

/// ⌃↓'s list while it's open: its overlay, the row chosen, the views.
type TabList = (WidgetId, Rc<Cell<Option<usize>>>, Vec<WidgetId>);

/// Where a tab is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loc {
    /// In the tool window: its group and place.
    Group(usize, usize),
    /// In an editor tab.
    Editor(usize),
}

/// What `sync` asks of the workbench.
#[derive(Default)]
pub struct Outcome {
    /// Hide the tool window (its last session closed or moved away).
    pub hide: bool,
    /// Show it (a session came back from the editor).
    pub show: bool,
    /// Something to say (a shell that couldn't start).
    pub notice: Option<String>,
    /// New SSH Session… was chosen: ask for the host, under this rect
    /// (window px).
    pub ssh: Option<Rect>,
    /// Settings was chosen: show the Terminal's page.
    pub settings: bool,
    /// A program rang the bell, and the setting plays it (D-453).
    pub bell: bool,
    /// Escape in a session asked for the editor (D-453).
    pub focus_editor: bool,
    /// What runs in the tabs changed (the MCP banner looks, D-693).
    pub programs_changed: bool,
    /// Rename Session… (S12): ask for the name under this rect, for the
    /// session `view`, starting from its title.
    pub rename: Option<(Rect, WidgetId, String)>,
    /// Sessions to put in editor tabs (S12): their panes (detached) and
    /// titles.
    pub to_editor: Vec<(WidgetId, String)>,
    /// Sessions in editor tabs whose titles or spinners changed: pane,
    /// title, running.
    pub editor_titles: Vec<(WidgetId, String, bool)>,
}

/// Where a dragged tab would go (S12): onto a group's bar at a slot, into
/// a group, or a new split at a group's edge.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DropAt {
    Bar(usize, usize),
    Into(usize),
    Edge(usize, Axis, bool),
    Editor,
}

/// A session kept from last time (S12): its name if given, what it ran
/// and its folder.
#[derive(Clone, Debug, PartialEq)]
struct Saved {
    name: Option<String>,
    shell: Option<String>,
    dir: Option<PathBuf>,
    /// Its own history file's name (D-861).
    history: Option<String>,
}

/// Shows where a dragged tab would land (S12): a tinted rect, the mouse
/// passing through it.
struct DropHint {
    size: (f32, f32),
}

impl Widget for DropHint {
    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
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
        cx.scene.quad(
            Quad::fill(b, theme::DROP_FILL.get())
                .rounded(4.0)
                .border(1.0, theme::DROP_EDGE.get()),
        );
    }

    /// A tab dragged shows where it would land (D-858): a group's part
    /// for the screen reader, not a control.
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Pane);
        cx.node.set_label("Drop the tab here");
    }

    oxide_ui::impl_as_any!();
}

#[derive(Default)]
pub struct Terminal {
    /// The header's tab bar and the root the groups go in, once built.
    ids: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    /// The header bar's requests (the only group's, while there's one).
    header_requests: Rc<RefCell<Vec<TabRequest>>>,
    /// Tabs dragged: the bar they came from, and where the mouse is.
    drags: Rc<RefCell<Vec<(WidgetId, TabDrag)>>>,
    /// The + and ⌄ buttons, once built.
    buttons: Rc<Cell<Option<WidgetId>>>,
    /// The header button clicked since the last `sync`.
    clicked: Rc<Cell<Option<usize>>>,
    /// The ⌄ menu while it's open.
    menu: Option<OpenMenu>,
    /// A session's menu while it's open (S12).
    session_menu: Option<SessionMenu>,
    /// ⌃↓'s list of tabs while it's open: its overlay, the row chosen,
    /// the tabs' views.
    list_menu: Option<TabList>,
    /// The groups, in the order made (S12).
    groups: Vec<Group>,
    /// The group last focused: new sessions go there.
    current: usize,
    /// The splits between groups.
    splits: Vec<WidgetId>,
    /// Sessions moved to editor tabs (S12), and their titles and spinners
    /// as last told.
    in_editor: Vec<Tab>,
    /// The tool window sits at the bottom, its top edge the one dragged:
    /// its sessions' rows sit on its bottom edge (D-1797855126).
    pub at_bottom: bool,
    /// Text for a program's session not open yet (D-913: a REPL's first
    /// lines), by its title.
    program_input: Vec<(String, String)>,
    editor_shown: Vec<(String, bool)>,
    /// When the shells were last asked whether they run a command.
    busy_checked: Option<std::time::Instant>,
    /// The tool window was shown last time (to start a session on showing).
    was_shown: bool,
    /// Sessions asked for (⌘T, a click on +, the ⌄ menu, a split, a
    /// restore).
    starts: Vec<Start>,
    /// The Terminal settings (D-453), and whether open sessions have
    /// their view's options yet.
    settings: TerminalSettings,
    settings_applied: bool,
    /// Opens files (the terminal's file links), once the tool window's
    /// content is built.
    handle: Rc<RefCell<Option<crate::WorkbenchHandle>>>,
    /// The MCP banner (D-693): its row and text once built, its buttons'
    /// clicks, and the client it's about.
    banner: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    banner_clicks: Rc<RefCell<Vec<u8>>>,
    banner_for: Option<usize>,
    /// The last search (S12): a new find bar starts with it.
    last_query: Query,
    /// Completion's popup (S12) and the commands it knows.
    completer: completion::Completer,
    specs: Vec<ShellCommand>,
    /// The command lines the IDE runs (S21): each tool's word and its
    /// configuration for a line; shared with every session's view.
    ide_commands: IdeCommands,
    /// Sessions of last time not yet started (S12): they start when the
    /// tool window first shows; the one that was selected.
    saved: Vec<Saved>,
    saved_selected: Option<usize>,
    /// Where a dragged tab would go, and its hint's overlay.
    drop_at: Option<DropAt>,
    drop_hint: Option<(WidgetId, Rect)>,
    /// Sessions asked back from their editor tabs (their panes).
    returning: Vec<WidgetId>,
    /// Where tabs keep their own command history (D-861) and OxIDE's
    /// shell scripts are written, once told.
    history_dir: Option<PathBuf>,
    scripts_dir: Option<PathBuf>,
    history_told: bool,
}

impl Terminal {
    /// The Terminal tool window (bottom, ⌥F12).
    pub fn tool_window(&self) -> ToolWindow {
        let ids = self.ids.clone();
        let requests = self.header_requests.clone();
        let drags = self.drags.clone();
        let (banner, banner_clicks) = (self.banner.clone(), self.banner_clicks.clone());
        let (buttons, clicked) = (self.buttons.clone(), self.clicked.clone());
        let bar_cell: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let handle = self.handle.clone();
        let bar_for_content = bar_cell.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "terminal".into(),
            title: "Terminal".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_terminal().clone()),
            stripe_label: ">_".into(),
            keys: Some("alt+f12".into()),
            open: false,
            // The session tabs and + sit in the header, after the title,
            // as in IntelliJ (D-130).
            title_widget: None,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let row = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::auto(),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::auto(),
                        height: Dimension::percent(1.0),
                    },
                    ..Default::default()
                }));
                let bar = tree.add_child(row, session_bar(requests.clone(), drags.clone()));
                // + and ⌄ (D-444): a new session, and the menu of others.
                let clicked = clicked.clone();
                let icons = tree.add_child(
                    row,
                    IconBar::new(vec![
                        (oxide_ui::icons::general_add().clone(), "New Session".into()),
                        (
                            oxide_ui::icons::chevron_down().clone(),
                            "New Session Options".into(),
                        ),
                    ])
                    .small_hover()
                    .on_click(move |_, i| clicked.set(Some(i))),
                );
                buttons.set(Some(icons));
                bar_cell.set(Some(bar));
                row
            })),
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                *handle.borrow_mut() = Some(wb.clone());
                // A hairline under the title, as the Run window's (D-186).
                let column = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::auto(),
                    },
                    ..Default::default()
                }));
                tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::percent(1.0),
                            height: Dimension::length(1.0),
                        },
                        ..Default::default()
                    })
                    .background(theme::SHELL),
                );
                // The banner suggesting an MCP client be configured (D-693),
                // as IntelliJ's terminal shows one; hidden until needed.
                let row = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        flex_shrink: 0.0,
                        align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                        gap: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                            height: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: oxide_ui::kit::taffy::LengthPercentage::length(10.0),
                            right: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                            top: oxide_ui::kit::taffy::LengthPercentage::length(4.0),
                            bottom: oxide_ui::kit::taffy::LengthPercentage::length(4.0),
                        },
                        ..Default::default()
                    })
                    .background(theme::BANNER),
                );
                let label = tree.add_child(
                    row,
                    oxide_ui::kit::widgets::Label::new("")
                        .elide()
                        .color(theme::UI_TEXT),
                );
                tree.add_child(
                    row,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        ..Default::default()
                    }),
                );
                for (k, title) in ["Configure", "Not Now", "Don't Ask Again"]
                    .into_iter()
                    .enumerate()
                {
                    let c = banner_clicks.clone();
                    let mut b = oxide_ui::kit::widgets::Button::new(title)
                        .size(oxide_ui::kit::widgets::ButtonSize::Compact)
                        .on_click(move |_| c.borrow_mut().push(k as u8));
                    if k > 0 {
                        b = b.outlined();
                    }
                    tree.add_child(row, b);
                }
                tree.set_hidden(row, true);
                banner.set(Some((row, label)));
                // The groups' root: one group's cell, or splits of them.
                let root = tree.add_child(column, Panel::new(fill_style(FlexDirection::Column)));
                if let Some(bar) = bar_for_content.get() {
                    ids.set(Some((bar, root)));
                }
                column
            }),
        }
    }

    /// Is `id` in the tool window's sessions (the focus is in the
    /// terminal)?
    pub fn contains(&self, tree: &WidgetTree, id: WidgetId) -> bool {
        self.ids
            .get()
            .is_some_and(|(_, root)| tree.is_descendant_or_self(id, root))
    }

    /// The session (its view) the focus is in, in the tool window or an
    /// editor tab: its view, its find bar included.
    pub fn focused_session(&self, tree: &WidgetTree) -> Option<WidgetId> {
        let f = tree.focused()?;
        self.all_tabs()
            .find(|t| tree.is_descendant_or_self(f, t.pane))
            .map(|t| t.view)
    }

    /// An editor tab's menu for the session in it (`pane`; S12).
    pub fn show_editor_tab_menu(&mut self, tree: &mut WidgetTree, pane: WidgetId, pos: (f32, f32)) {
        self.show_session_menu(tree, pane, pos, true);
    }

    /// Whether `widget` (an editor tab's) is a session's pane (S12).
    pub fn is_pane(&self, widget: WidgetId) -> bool {
        self.in_editor.iter().any(|t| t.pane == widget)
    }

    /// The pane of the session `view`, if it's in an editor tab.
    pub fn editor_pane(&self, view: WidgetId) -> Option<WidgetId> {
        self.in_editor
            .iter()
            .find(|t| t.view == view || t.pane == view)
            .map(|t| t.pane)
    }

    /// What Run Commands using IDE runs (S21): profiles' Run Anything
    /// tools.
    pub fn set_ide_commands(&mut self, commands: Vec<(&'static str, IdeCommand)>) {
        *self.ide_commands.borrow_mut() = commands;
    }

    /// The run request for a command line typed in a session (S21), if
    /// the IDE can run it.
    pub fn ide_request(&self, line: &str) -> Option<crate::profile::RunRequest> {
        ide_request(&self.ide_commands.borrow(), line)
    }

    /// ⌘⏎ in the session `view` (S21): its command line, if the IDE runs
    /// it (then taken off the shell's prompt), else sent to the shell as
    /// ⏎ would.
    pub fn run_with_ide(&mut self, tree: &mut WidgetTree, view: WidgetId) -> Option<String> {
        let v = tree.get_mut_quiet::<TerminalView>(view)?;
        let line = v.command_line().map(|(t, _)| t.trim().to_string());
        match line {
            Some(line) if self.settings.view.run_with_ide && self.ide_request(&line).is_some() => {
                // ⌃E then ⌃U: the whole line cleared, as each shell has it.
                v.session.write(&b"\x05\x15"[..]);
                Some(line)
            }
            _ => {
                v.session.write(&b"\r"[..]);
                None
            }
        }
    }

    /// The commands completion knows (S12): the platform's and the
    /// languages' (`LanguageContributions::shell_commands`).
    pub fn set_shell_commands(&mut self, mut specs: Vec<ShellCommand>) {
        let mut all = completion::builtin_specs();
        all.append(&mut specs);
        self.specs = all;
    }

    /// A new session in `dir` on the next `sync` (Open in Terminal,
    /// D-244).
    pub fn request_new_in(&mut self, dir: PathBuf) {
        self.starts.push(Start {
            launch: Launch::Default,
            dir: Some(dir),
            name: None,
            group: None,
            select: true,
            history: None,
        });
    }

    /// The Terminal settings (D-453): new sessions use them, open ones
    /// take their view's options on the next `sync`.
    pub fn set_settings(&mut self, settings: TerminalSettings) {
        if settings != self.settings {
            self.settings = settings;
            self.settings_applied = false;
        }
    }

    /// Where tabs keep their own command history (D-861): `dir` (the
    /// project's folder in the data folder), the shell scripts in
    /// `scripts`. `prune`: history files no kept session names are
    /// removed (tabs closed for good while a shell was still writing, a
    /// crash), as IntelliJ keeps only the files of the tabs it saves.
    pub fn set_history_dirs(
        &mut self,
        dir: Option<PathBuf>,
        scripts: Option<PathBuf>,
        prune: bool,
    ) {
        self.history_told = true;
        if prune
            && let Some(d) = &dir
            && let Ok(entries) = std::fs::read_dir(d)
        {
            let kept: Vec<&str> = self
                .saved
                .iter()
                .filter_map(|s| s.history.as_deref())
                .chain(self.all_tabs().filter_map(|t| t.history.as_deref()))
                .collect();
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with(HISTORY_PREFIX) && !kept.contains(&name.as_str()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.history_dir = dir;
        self.scripts_dir = scripts;
    }

    /// Whether [`Terminal::set_history_dirs`] was called.
    pub fn history_dirs_set(&self) -> bool {
        self.history_told
    }

    /// The shell a session runs, if it's a local shell (the settings', the
    /// user's, or one from the ⌄ menu).
    fn local_shell(&self, launch: &Launch) -> Option<String> {
        match launch {
            Launch::Default if self.settings.shell.trim().is_empty() => {
                Some(oxide_terminal::default_shell())
            }
            Launch::Default => Some(self.settings.shell.trim().to_string()),
            Launch::Shell(p) => Some(p.clone()),
            Launch::Ssh(_) | Launch::Command { .. } | Launch::Program { .. } => None,
        }
    }

    /// A session's own history (D-861), if its shell keeps one: the file
    /// it had (`kept`, a restored session's, if it was the same shell's;
    /// IntelliJ, too, starts a new one when the old is unusable) or a new
    /// one, `history-<n>-<shell>`, named but not made: the shell starts it
    /// from its shared history.
    fn tab_history(
        &self,
        shell: &str,
        kept: Option<String>,
    ) -> Option<(String, oxide_terminal::TabHistory)> {
        let (dir, scripts) = (self.history_dir.as_ref()?, self.scripts_dir.as_ref()?);
        if !oxide_terminal::keeps_tab_history(shell) {
            return None;
        }
        let _ = std::fs::create_dir_all(dir);
        let suffix = format!("-{}", oxide_terminal::shell_name(shell));
        let name = match kept {
            Some(k)
                if k.starts_with(HISTORY_PREFIX) && k.ends_with(&suffix) && !k.contains('/') =>
            {
                k
            }
            other => {
                // Another shell's file: it can't read it.
                if let Some(o) = other.filter(|o| o.starts_with(HISTORY_PREFIX) && !o.contains('/'))
                {
                    let _ = std::fs::remove_file(dir.join(o));
                }
                let used: Vec<&str> = self
                    .saved
                    .iter()
                    .filter_map(|s| s.history.as_deref())
                    .chain(self.all_tabs().filter_map(|t| t.history.as_deref()))
                    .chain(self.starts.iter().filter_map(|s| s.history.as_deref()))
                    .collect();
                (1..)
                    .map(|n| format!("{HISTORY_PREFIX}{n}{suffix}"))
                    .find(|n| !used.contains(&n.as_str()) && !dir.join(n).exists())?
            }
        };
        let history = oxide_terminal::TabHistory {
            file: dir.join(&name),
            scripts: scripts.clone(),
        };
        Some((name, history))
    }

    /// A tab closed for good (D-861): its history file goes, as IntelliJ's
    /// does.
    fn forget_history(&self, tab: &Tab) {
        if let (Some(dir), Some(name)) = (&self.history_dir, &tab.history) {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }

    /// Where a new "Local" session starts: Open in Terminal's folder,
    /// else the setting's (in the project if relative; if it's there),
    /// else the project's folder.
    fn start_dir(&self, root: &Path, asked: Option<PathBuf>) -> PathBuf {
        if let Some(dir) = asked.filter(|d| d.is_dir()) {
            return dir;
        }
        let set = self.settings.start_dir.trim();
        if !set.is_empty() {
            let p = Path::new(set);
            let p = if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(p)
            };
            if p.is_dir() {
                return p;
            }
        }
        root.to_path_buf()
    }

    /// Run `command` through the shell in `dir` in a tab of its own on the
    /// next `sync` (an agent's `execute_terminal_command`, D-692); its
    /// output and end are read with [`Terminal::command_state`].
    pub fn run_command(&mut self, tag: u64, command: &str, dir: PathBuf) {
        self.starts.push(Start {
            launch: Launch::Command {
                tag,
                command: command.to_string(),
            },
            dir: Some(dir),
            name: None,
            group: None,
            select: false,
            history: None,
        });
    }

    /// A command's tab (D-692): whether it has ended, its exit code and
    /// what it printed. `None`: no such tab (closed, or not started yet).
    pub fn command_state(
        &self,
        tree: &mut WidgetTree,
        tag: u64,
    ) -> Option<(bool, Option<i32>, String)> {
        let tab = self.all_tabs().find(|t| t.tag == Some(tag))?;
        let v = tree.get_mut_quiet::<TerminalView>(tab.view)?;
        Some((v.session.exited, v.session.exit_code, v.session.text()))
    }

    /// Show the banner suggesting client `client` be configured (D-693),
    /// saying `text`.
    pub fn show_banner(&mut self, tree: &mut WidgetTree, client: usize, text: &str) {
        let Some((row, label)) = self.banner.get() else {
            return;
        };
        if let Some(l) = tree.get_mut::<oxide_ui::kit::widgets::Label>(label) {
            l.set_text(text);
        }
        tree.set_hidden(row, false);
        tree.set_needs_layout();
        self.banner_for = Some(client);
    }

    /// The banner's answer: its client and the button (0 Configure, 1 Not
    /// Now, 2 Don't Ask Again); the banner goes.
    pub fn take_banner_answer(&mut self, tree: &mut WidgetTree) -> Option<(usize, u8)> {
        let k = self.banner_clicks.borrow_mut().drain(..).next_back()?;
        if let Some((row, _)) = self.banner.get() {
            tree.set_hidden(row, true);
            tree.set_needs_layout();
        }
        Some((self.banner_for.take()?, k))
    }

    /// The programs running in the tabs (their titles while they run), for
    /// the banner (D-693).
    pub fn running_programs(&self, tree: &mut WidgetTree) -> Vec<String> {
        self.all_tabs()
            .filter_map(|t| {
                let v = tree.get_mut_quiet::<TerminalView>(t.view)?;
                (!t.ended && v.session.busy()).then(|| v.session.title.trim().to_string())
            })
            .filter(|t| !t.is_empty())
            .collect()
    }

    /// Whether a command is still waiting to start (D-692).
    pub fn command_pending(&self, tag: u64) -> bool {
        self.starts
            .iter()
            .any(|s| matches!(&s.launch, Launch::Command { tag: t, .. } if *t == tag))
    }

    /// ⌘T: a new session on the next `sync`.
    pub fn request_new(&mut self) {
        self.starts.push(Start {
            launch: Launch::Default,
            dir: None,
            name: None,
            group: None,
            select: true,
            history: None,
        });
    }

    /// Type `text` into the session titled `title` that runs a program
    /// (D-913: a REPL's), as a paste then Enter: now if it's open, else
    /// once it is. False if there's no such session, open or starting.
    pub fn send_to_program(&mut self, tree: &mut WidgetTree, title: &str, text: &str) -> bool {
        let open = self.program_view(title);
        match open {
            Some(view) => {
                if let Some(v) = tree.get_mut_quiet::<TerminalView>(view) {
                    v.paste_text(text);
                    v.type_text("\r");
                }
                true
            }
            None if self
                .starts
                .iter()
                .any(|s| matches!(&s.launch, Launch::Program { title: t, .. } if t == title)) =>
            {
                self.program_input
                    .push((title.to_string(), text.to_string()));
                true
            }
            None => false,
        }
    }

    /// Show the open session titled `title` running a program (S26): false
    /// if there's none.
    pub fn select_program(&mut self, tree: &mut WidgetTree, title: &str) -> bool {
        let found = self.groups.iter().enumerate().find_map(|(g, grp)| {
            grp.tabs
                .iter()
                .position(|t| {
                    matches!(&t.launch, Launch::Program { title: x, .. } if x == title) && !t.ended
                })
                .map(|i| (g, i))
        });
        match found {
            Some((g, i)) => {
                self.select(tree, g, i);
                true
            }
            None => false,
        }
    }

    /// The open session titled `title` running a program, its view.
    pub fn program_view(&self, title: &str) -> Option<WidgetId> {
        self.groups
            .iter()
            .flat_map(|g| g.tabs.iter())
            .chain(self.in_editor.iter())
            .find(|t| matches!(&t.launch, Launch::Program { title: x, .. } if x == title))
            .map(|t| t.view)
    }

    /// Text waiting for its session to open (D-913), typed once it has.
    fn flush_program_input(&mut self, tree: &mut WidgetTree) {
        if self.program_input.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.program_input);
        for (title, text) in waiting {
            match self.program_view(&title) {
                Some(view) => {
                    if let Some(v) = tree.get_mut_quiet::<TerminalView>(view) {
                        v.paste_text(&text);
                        v.type_text("\r");
                    }
                }
                None => self.program_input.push((title, text)),
            }
        }
    }

    /// A session running `argv` in `dir` (S26: an agent's own interface),
    /// titled, on the next `sync`.
    pub fn request_program_in(&mut self, title: &str, argv: Vec<String>, dir: PathBuf) {
        if !argv.is_empty() {
            self.starts.push(Start {
                launch: Launch::Program {
                    title: title.to_string(),
                    argv,
                },
                dir: Some(dir),
                name: None,
                group: None,
                select: true,
                history: None,
            });
        }
    }

    /// A session running `argv` (D-896), titled, on the next `sync`.
    pub fn request_program(&mut self, title: &str, argv: Vec<String>) {
        if !argv.is_empty() {
            self.starts.push(Start {
                launch: Launch::Program {
                    title: title.to_string(),
                    argv,
                },
                dir: None,
                name: None,
                group: None,
                select: true,
                history: None,
            });
        }
    }

    /// New SSH Session…'s host given (`user@host`, D-444): a session
    /// running `ssh` to it on the next `sync`.
    pub fn request_ssh(&mut self, target: &str) {
        let target = target.trim();
        if !target.is_empty() {
            self.starts.push(Start {
                launch: Launch::Ssh(target.to_string()),
                dir: None,
                name: None,
                group: None,
                select: true,
                history: None,
            });
        }
    }

    /// ⌘W in the terminal: close the shown session of the group with the
    /// focus.
    pub fn close_current(&mut self) {
        if let Some(g) = self.groups.get(self.current)
            && let Some(i) = g.selected
        {
            g.requests.borrow_mut().push(TabRequest::Close(i));
        }
    }

    /// Every tab: the groups' in order, then those in editor tabs.
    fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.groups
            .iter()
            .flat_map(|g| g.tabs.iter())
            .chain(self.in_editor.iter())
    }

    fn all_tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.groups
            .iter_mut()
            .flat_map(|g| g.tabs.iter_mut())
            .chain(self.in_editor.iter_mut())
    }

    /// Where the session `view` (or its pane) is.
    fn locate(&self, view: WidgetId) -> Option<Loc> {
        for (g, group) in self.groups.iter().enumerate() {
            if let Some(i) = group
                .tabs
                .iter()
                .position(|t| t.view == view || t.pane == view)
            {
                return Some(Loc::Group(g, i));
            }
        }
        self.in_editor
            .iter()
            .position(|t| t.view == view || t.pane == view)
            .map(Loc::Editor)
    }

    fn tab(&self, loc: Loc) -> &Tab {
        match loc {
            Loc::Group(g, i) => &self.groups[g].tabs[i],
            Loc::Editor(i) => &self.in_editor[i],
        }
    }

    fn tab_mut(&mut self, loc: Loc) -> &mut Tab {
        match loc {
            Loc::Group(g, i) => &mut self.groups[g].tabs[i],
            Loc::Editor(i) => &mut self.in_editor[i],
        }
    }

    /// Whether the tool window has no sessions (those in editor tabs
    /// aside).
    fn empty(&self) -> bool {
        self.groups.iter().all(|g| g.tabs.is_empty())
    }

    /// The tab bar showing group `g`'s tabs: the header's while it's the
    /// only group, else its own.
    fn bar_of(&self, g: usize) -> Option<WidgetId> {
        if self.groups.len() == 1 {
            self.ids.get().map(|(bar, _)| bar)
        } else {
            self.groups.get(g).map(|grp| grp.bar)
        }
    }

    /// Each frame and wake: start sessions asked for, handle tabs' clicks,
    /// drags and menus, take the shells' output (repainting only the rows
    /// that changed), and close the tabs of shells that exited.
    /// `editor_area` is the editor area's rect: a tab dropped there moves
    /// into an editor tab.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        shown: bool,
        cwd: &Path,
        waker: Option<&Waker>,
        editor_area: Rect,
    ) -> Outcome {
        let wake = waker.map(|w| {
            let w = w.clone();
            Arc::new(move || w.wake()) as Arc<dyn Fn() + Send + Sync>
        });
        self.sync_with(tree, shown, cwd, wake, editor_area)
    }

    /// [`Terminal::sync`], with what wakes the UI when a session has
    /// output (`None`: sessions can't start yet).
    fn sync_with(
        &mut self,
        tree: &mut WidgetTree,
        shown: bool,
        cwd: &Path,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
        editor_area: Rect,
    ) -> Outcome {
        let mut out = Outcome::default();
        let Some((_, root)) = self.ids.get() else {
            return out;
        };
        if self.groups.is_empty() {
            self.add_group(tree, root, None);
        }
        if self.specs.is_empty() {
            self.specs = completion::builtin_specs();
        }
        let opened = shown && !self.was_shown;
        self.was_shown = shown;
        match self.clicked.take() {
            Some(NEW_SESSION_BUTTON) => self.request_new(),
            Some(OPTIONS_BUTTON) => self.show_menu(tree),
            _ => {}
        }
        self.menu_chosen(tree, &mut out);
        // Last time's sessions start the first time the Terminal shows or
        // a session is asked for (⌘T, Open in Terminal, a drop on the
        // tabs), ahead of what was asked, as IntelliJ restores its tabs
        // and then opens the new one (D-852). An agent's command alone
        // (not shown) leaves them kept for later.
        if !self.saved.is_empty() && (opened || self.starts.iter().any(|s| s.select)) {
            self.queue_saved();
        } else if opened && self.empty() && self.starts.is_empty() {
            self.request_new();
        }
        self.start_sessions(tree, cwd, wake, &mut out);
        let grouped = self.groups.iter().flat_map(|g| &g.tabs);
        for (t, bottom) in grouped
            .map(|t| (t, self.at_bottom))
            .chain(self.in_editor.iter().map(|t| (t, false)))
        {
            if let Some(v) = tree.get_mut_quiet::<TerminalView>(t.view) {
                for r in v.set_bottom_aligned(bottom) {
                    tree.invalidate(r);
                }
            }
        }
        self.flush_program_input(tree);
        // The focus picks the current group.
        if let Some(f) = tree.focused()
            && let Some(g) = self
                .groups
                .iter()
                .position(|g| tree.is_descendant_or_self(f, g.cell))
        {
            self.current = g;
        }
        // The tabs' clicks: the header's while it's the only group's.
        let header: Vec<TabRequest> = self.header_requests.borrow_mut().drain(..).collect();
        let mut closing: Vec<WidgetId> = Vec::new();
        for g in 0..self.groups.len() {
            let mut requests: Vec<TabRequest> =
                self.groups[g].requests.borrow_mut().drain(..).collect();
            if g == 0 && self.groups.len() == 1 {
                requests.extend(header.iter().cloned());
            }
            for r in requests {
                match r {
                    TabRequest::Select(i) => self.select(tree, g, i),
                    TabRequest::Close(i) => {
                        if let Some(t) = self.groups[g].tabs.get(i) {
                            closing.push(t.view);
                        }
                    }
                    TabRequest::Reorder(from, to) => {
                        let grp = &mut self.groups[g];
                        grp.selected =
                            crate::editors::move_tab(&mut grp.tabs, grp.selected, from, to);
                        self.refresh(tree, g);
                    }
                    TabRequest::Menu(i, pos) => {
                        if let Some(v) = self.groups[g].tabs.get(i).map(|t| t.view) {
                            self.select(tree, g, i);
                            self.show_session_menu(tree, v, pos, true);
                        }
                    }
                    TabRequest::CloseAll | TabRequest::CloseOthers(_) | TabRequest::Drag(_) => {}
                }
            }
        }
        self.run_drags(tree, editor_area, &mut out);
        self.session_menu_chosen(tree, &mut closing, &mut out);
        self.list_menu_chosen(tree);
        // Settings changed: every open session's look and behaviour.
        if !self.settings_applied {
            self.settings_applied = true;
            let options = self.settings.view.clone();
            let views: Vec<WidgetId> = self.all_tabs().map(|t| t.view).collect();
            for view in views {
                if let Some(v) = tree.get_mut_quiet::<TerminalView>(view)
                    && v.set_options(&options)
                {
                    let f = tree.frame(view);
                    tree.invalidate(f);
                }
            }
        }
        // Sessions in editor tabs whose tab was closed: gone with it.
        let before = self.in_editor.len();
        let (open, closed): (Vec<Tab>, Vec<Tab>) = std::mem::take(&mut self.in_editor)
            .into_iter()
            .partition(|t| tree.contains(t.view));
        self.in_editor = open;
        for t in &closed {
            self.forget_history(t);
        }
        if self.in_editor.len() != before {
            self.editor_shown.clear();
        }
        // Output, the bell, Escape to the editor, menus asked for, and
        // shells that exited.
        let mut output = opened;
        let mut ended = false;
        let mut menus: Vec<(WidgetId, (f32, f32))> = Vec::new();
        let (close_on_exit, bell) = (self.settings.close_on_exit, self.settings.bell);
        for tab in self.all_tabs_mut() {
            let view = tab.view;
            let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
                continue;
            };
            let rects = v.poll();
            output |= !rects.is_empty() || v.session.exited;
            out.bell |= v.session.take_bell() && bell;
            out.focus_editor |= v.take_leave();
            if let Some(pos) = v.take_menu() {
                menus.push((view, pos));
            }
            if v.session.exited && !tab.ended {
                // An agent's command's tab stays, for its output (D-692).
                if close_on_exit && tab.tag.is_none() {
                    closing.push(view);
                } else {
                    // Kept open, saying so (⌘W or its × closes it).
                    let code = v
                        .session
                        .exit_code
                        .map_or(String::new(), |c| format!(" with exit code {c}"));
                    v.session
                        .print(&format!("\r\n\r\n[Process completed{code}]\r\n"));
                    tab.ended = true;
                    ended = true;
                }
            }
            for r in rects {
                tree.invalidate(r);
            }
        }
        for (view, pos) in menus {
            self.show_session_menu(tree, view, pos, false);
        }
        // Find bars (S12): searched again as output comes.
        let mut queries: Vec<Query> = Vec::new();
        for tab in self.all_tabs_mut() {
            if let Some(f) = &mut tab.find {
                queries.push(f.shared.borrow().query.clone());
                if f.sync(tree, tab.view) {
                    tab.find = None;
                }
            }
        }
        if let Some(q) = queries.pop() {
            self.last_query = q;
        }
        if ended {
            for g in 0..self.groups.len() {
                self.refresh(tree, g);
            }
        }
        // A command started or finished: spinners on or off. Checked when
        // a shell says something, and at most every 250 ms otherwise (a
        // command that prints nothing as it starts), not on every frame:
        // it asks the system about each shell's processes (D-367).
        let now = std::time::Instant::now();
        let due = self
            .busy_checked
            .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_millis(250));
        if (output || due) && self.all_tabs().next().is_some() {
            self.busy_checked = Some(now);
            let mut changed = false;
            for g in 0..self.groups.len() {
                let shown = self.shown_of(tree, &self.groups[g].tabs);
                if shown != self.groups[g].shown {
                    self.refresh(tree, g);
                    changed = true;
                }
            }
            let shown = self.shown_of(tree, &self.in_editor);
            if shown != self.editor_shown {
                for (t, (title, busy)) in self.in_editor.iter().zip(&shown) {
                    out.editor_titles.push((t.pane, title.clone(), *busy));
                }
                self.editor_shown = shown;
                changed = true;
            }
            out.programs_changed = changed;
        }
        for view in closing {
            self.close_tab(tree, view, &mut out);
        }
        // Completion (S12), for the session with the focus if it's a
        // local shell's (D-854): an SSH session's commands and files are
        // another machine's, an agent's command takes no typing. Its
        // shell's way of escaping, and none for PowerShell or `cmd`, whose
        // lines aren't read as a Unix shell's.
        let focused = self.focused_session(tree).and_then(|view| {
            let kind = self.completes(&self.tab(self.locate(view)?).launch)?;
            Some((view, kind))
        });
        self.completer
            .sync(tree, focused, self.settings.completion, &self.specs);
        out
    }

    /// The sessions of last time (S12), queued ahead of any asked for
    /// (D-852); the one that was selected is, unless one asked for is
    /// shown after it.
    fn queue_saved(&mut self) {
        let selected = self.saved_selected.take();
        let saved: Vec<Start> = std::mem::take(&mut self.saved)
            .into_iter()
            .enumerate()
            .map(|(i, s)| Start {
                launch: s.shell.map_or(Launch::Default, Launch::Shell),
                dir: s.dir,
                name: s.name,
                group: None,
                select: selected.is_none_or(|k| k == i),
                history: s.history,
            })
            .collect();
        self.starts.splice(0..0, saved);
    }

    /// Start the sessions asked for.
    fn start_sessions(
        &mut self,
        tree: &mut WidgetTree,
        cwd: &Path,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
        out: &mut Outcome,
    ) {
        let Some(w) = wake else { return };
        for start in std::mem::take(&mut self.starts) {
            let wake = w.clone();
            let dir = self.start_dir(cwd, start.dir.clone());
            let dir = dir.as_path();
            let env = &self.settings.env;
            let name = self.settings.tab_name.trim();
            // A local shell's own command history (D-861).
            let history = self
                .local_shell(&start.launch)
                .and_then(|shell| self.tab_history(&shell, start.history.clone()));
            let keeping = history.as_ref().map(|(_, h)| h);
            let (base, spawned) = match &start.launch {
                Launch::Default => (
                    if name.is_empty() { "Local" } else { name }.to_string(),
                    Session::spawn_shell_keeping(
                        dir,
                        Some(&self.settings.shell),
                        env,
                        keeping,
                        wake,
                    ),
                ),
                Launch::Shell(path) => (
                    oxide_terminal::shell_name(path),
                    Session::spawn_shell_keeping(dir, Some(path), env, keeping, wake),
                ),
                Launch::Ssh(target) => (
                    target.clone(),
                    Session::spawn_program(
                        dir,
                        "ssh",
                        std::slice::from_ref(target),
                        env,
                        target,
                        None,
                        wake,
                    ),
                ),
                Launch::Program { title, argv } => (
                    title.clone(),
                    Session::spawn_program(dir, &argv[0], &argv[1..], env, title, None, wake),
                ),
                Launch::Command { command, .. } => {
                    let shell = if self.settings.shell.trim().is_empty() {
                        oxide_terminal::default_shell()
                    } else {
                        self.settings.shell.clone()
                    };
                    let args = command_args(&shell, command);
                    let banner = format!("$ {command}\r\n");
                    (
                        "Agent".to_string(),
                        Session::spawn_program(
                            dir,
                            &shell,
                            &args,
                            env,
                            "Agent",
                            Some(&banner),
                            wake,
                        ),
                    )
                }
            };
            let tag = match &start.launch {
                Launch::Command { tag, .. } => Some(*tag),
                _ => None,
            };
            let s = match spawned {
                Ok(s) => s,
                Err(e) => {
                    out.notice = Some(format!("Can't start a terminal: {e}"));
                    continue;
                }
            };
            // File links open in the editor (1-based positions).
            let h = self.handle.borrow().clone();
            let mut view = TerminalView::new(s).on_open_file(move |path, at| {
                if let Some(h) = &h {
                    match at {
                        Some((l, c)) => h.open_at(path, (l.saturating_sub(1), c.saturating_sub(1))),
                        None => h.open(path),
                    }
                }
            });
            view.set_options(&self.settings.view);
            let commands = self.ide_commands.clone();
            view.set_ide_commands(move |line| ide_request(&commands.borrow(), line).is_some());
            let g = start
                .group
                .and_then(|cell| self.groups.iter().position(|g| g.cell == cell))
                .unwrap_or(self.current.min(self.groups.len() - 1));
            let pane = tree.add_child(
                self.groups[g].deck,
                Panel::new(fill_style(FlexDirection::Column)),
            );
            let view = tree.add_child(pane, view);
            let n = (1..)
                .find(|n| self.all_tabs().all(|t| t.base != base || t.n != *n))
                .unwrap_or(1);
            self.groups[g].tabs.push(Tab {
                pane,
                view,
                base,
                n,
                name: start.name,
                ended: false,
                tag,
                launch: start.launch.clone(),
                find: None,
                history: history.map(|(name, _)| name),
            });
            let i = self.groups[g].tabs.len() - 1;
            if start.select || self.groups[g].selected.is_none() {
                // An agent's command doesn't take the keys from you.
                let focus = tree.focused();
                self.select(tree, g, i);
                if !start.select {
                    tree.set_focus(focus);
                }
            } else {
                tree.set_hidden(pane, true);
            }
            self.refresh(tree, g);
        }
    }

    /// ⌄'s menu (D-444), as IntelliJ's: the shells installed, New SSH
    /// Session…, then Settings. Under the button; a second click closes
    /// it.
    fn show_menu(&mut self, tree: &mut WidgetTree) {
        if let Some((m, ..)) = self.menu.take()
            && tree.is_overlay(m)
        {
            tree.close_overlay(m);
            return;
        }
        let Some(at) = self.options_rect(tree) else {
            return;
        };
        let shells = oxide_terminal::shells();
        let (entries, shells) = menu_entries(shells);
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, (at.x, at.y + at.h), chosen.clone());
        self.menu = Some((menu, chosen, shells));
    }

    /// ⌄'s rect (window px), once drawn.
    fn options_rect(&self, tree: &mut WidgetTree) -> Option<Rect> {
        let icons = self.buttons.get()?;
        let r = tree
            .get_mut_quiet::<IconBar>(icons)?
            .button_rect(OPTIONS_BUTTON);
        (r.w > 0.0).then_some(r)
    }

    /// A row of ⌄'s menu chosen: a shell's session, the SSH prompt or
    /// the settings.
    fn menu_chosen(&mut self, tree: &mut WidgetTree, out: &mut Outcome) {
        let Some((menu, chosen, shells)) = self.menu.take() else {
            return;
        };
        let Some(i) = chosen.get() else {
            if tree.is_overlay(menu) {
                self.menu = Some((menu, chosen, shells));
            }
            return;
        };
        tree.close_overlay(menu);
        match menu_choice(i, &shells) {
            MenuChoice::Shell(path) => self.starts.push(Start {
                launch: Launch::Shell(path),
                dir: None,
                name: None,
                group: None,
                select: true,
                history: None,
            }),
            MenuChoice::Ssh => out.ssh = self.options_rect(tree),
            MenuChoice::Settings => out.settings = true,
        }
    }

    /// Show tab `i` of group `g`, and focus it.
    fn select(&mut self, tree: &mut WidgetTree, g: usize, i: usize) {
        let Some(group) = self.groups.get_mut(g) else {
            return;
        };
        if i >= group.tabs.len() {
            return;
        }
        for (j, t) in group.tabs.iter().enumerate() {
            tree.set_hidden(t.pane, j != i);
        }
        group.selected = Some(i);
        let view = group.tabs[i].view;
        self.current = g;
        if let Some(bar) = self.bar_of(g)
            && let Some(b) = tree.get_mut_quiet::<TabBar>(bar)
        {
            for r in b.set_selected(Some(i)) {
                tree.invalidate(r);
            }
        }
        tree.set_focus(Some(view));
    }

    /// Each tab's title and whether it runs a command: the program's title
    /// while the setting says so (while a command runs, or always), else
    /// its own ("Local (2)", or the name given).
    fn shown_of(&self, tree: &mut WidgetTree, tabs: &[Tab]) -> Vec<(String, bool)> {
        tabs.iter()
            .map(|t| {
                let Some(v) = tree.get_mut_quiet::<TerminalView>(t.view) else {
                    return (t.title(), false);
                };
                let busy = !t.ended && v.session.busy();
                let title = v.session.title.trim();
                let program = match self.settings.title {
                    TitleMode::Never => false,
                    TitleMode::Running => busy,
                    TitleMode::Always => true,
                } && t.name.is_none()
                    && !title.is_empty();
                (
                    if program {
                        title.to_string()
                    } else {
                        t.title()
                    },
                    busy,
                )
            })
            .collect()
    }

    /// Group `g`'s tabs shown again on its bar.
    fn refresh(&mut self, tree: &mut WidgetTree, g: usize) {
        let shown = self.shown_of(tree, &self.groups[g].tabs);
        let items: Vec<TabItem> = shown
            .iter()
            .map(|(title, working)| TabItem {
                title: title.clone(),
                working: *working,
                ..Default::default()
            })
            .collect();
        let selected = self.groups[g].selected;
        self.groups[g].shown = shown;
        // Through `get_mut`: it's re-measured (as wide as its tabs).
        if let Some(bar) = self.bar_of(g)
            && let Some(b) = tree.get_mut::<TabBar>(bar)
        {
            b.set_tabs(items, selected);
        }
        tree.set_needs_layout();
    }

    /// A new group's cell, with its own row of tabs and its deck (S12):
    /// in `root` (the first), or splitting group `beside`'s cell, the new
    /// one after it (`Horizontal`: at the right; else below). Returns its
    /// index.
    fn add_group(
        &mut self,
        tree: &mut WidgetTree,
        root: WidgetId,
        beside: Option<(usize, Axis)>,
    ) -> usize {
        let requests: Rc<RefCell<Vec<TabRequest>>> = Rc::default();
        let cell = tree.add(Panel::new(fill_style(FlexDirection::Column)));
        let head = tree.add_child(
            cell,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(28.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: oxide_ui::kit::taffy::LengthPercentage::length(4.0),
                    right: oxide_ui::kit::taffy::LengthPercentage::length(4.0),
                    top: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                    bottom: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                },
                ..Default::default()
            }),
        );
        let bar = tree.add_child(head, session_bar(requests.clone(), self.drags.clone()));
        let deck = tree.add_child(cell, Panel::new(fill_style(FlexDirection::Column)));
        match beside.and_then(|(g, axis)| Some((self.groups.get(g)?.cell, axis))) {
            None => tree.append(root, cell),
            Some((old, axis)) => {
                let parent = tree.parent(old).unwrap_or(root);
                let at = tree
                    .children(parent)
                    .iter()
                    .position(|c| *c == old)
                    .unwrap_or(0);
                let frame = tree.frame(old);
                let len = if axis == Axis::Horizontal {
                    frame.w
                } else {
                    frame.h
                };
                let size = if len > 0.0 {
                    (len / 2.0).round().max(60.0)
                } else {
                    300.0
                };
                tree.detach(old);
                let s = oxide_ui::kit::widgets::split(
                    tree,
                    parent,
                    old,
                    cell,
                    SplitOptions {
                        min: 60.0,
                        max_fraction: 0.9,
                        ..SplitOptions::new(axis, Side::Trailing, size)
                    },
                );
                tree.detach(s);
                tree.insert_at(parent, at, s);
                self.splits.push(s);
            }
        }
        self.groups.push(Group {
            cell,
            head,
            bar,
            deck,
            tabs: Vec::new(),
            selected: None,
            requests,
            shown: Vec::new(),
        });
        self.show_heads(tree);
        tree.set_needs_layout();
        self.groups.len() - 1
    }

    /// The header's tabs for one group; each group's own row for several.
    fn show_heads(&mut self, tree: &mut WidgetTree) {
        let several = self.groups.len() > 1;
        if let Some((header, _)) = self.ids.get() {
            tree.set_hidden(header, several);
        }
        for g in &self.groups {
            tree.set_hidden(g.head, !several);
        }
        for g in 0..self.groups.len() {
            self.refresh(tree, g);
        }
    }

    /// Remove group `g`, empty by now: the other side of its split takes
    /// its room.
    fn remove_group(&mut self, tree: &mut WidgetTree, g: usize) {
        if self.groups.len() < 2 || g >= self.groups.len() {
            return;
        }
        let cell = self.groups[g].cell;
        let mut up = tree.parent(cell);
        let split = loop {
            match up {
                Some(w) if self.splits.contains(&w) => break Some(w),
                Some(w) => up = tree.parent(w),
                None => break None,
            }
        };
        if let Some(s) = split
            && let Some((lead, trail)) = oxide_ui::kit::widgets::split_contents(tree, s)
            && let Some(parent) = tree.parent(s)
        {
            let other = if lead == cell { trail } else { lead };
            let at = tree
                .children(parent)
                .iter()
                .position(|c| *c == s)
                .unwrap_or(0);
            tree.detach(other);
            tree.remove(s);
            tree.insert_at(parent, at, other);
            self.splits.retain(|&x| x != s);
        } else {
            tree.remove(cell);
        }
        self.groups.remove(g);
        if self.current >= g && self.current > 0 {
            self.current -= 1;
        }
        self.current = self.current.min(self.groups.len() - 1);
        self.show_heads(tree);
        tree.set_needs_layout();
        if let Some(root) = self.ids.get().map(|(_, r)| r) {
            let f = tree.frame(root);
            tree.invalidate(f);
        }
    }

    /// Take tab `i` out of group `g` (its pane detached), selecting a
    /// neighbour; an emptied group goes if there are others.
    fn take_tab(&mut self, tree: &mut WidgetTree, g: usize, i: usize) -> Option<Tab> {
        let several = self.groups.len() > 1;
        let group = self.groups.get_mut(g)?;
        if i >= group.tabs.len() {
            return None;
        }
        let tab = group.tabs.remove(i);
        tree.detach(tab.pane);
        tree.set_hidden(tab.pane, false);
        let next = match group.selected {
            Some(s) if s > i => Some(s - 1),
            Some(s) if s == i => (!group.tabs.is_empty()).then(|| i.min(group.tabs.len() - 1)),
            s => s,
        };
        group.selected = None;
        if group.tabs.is_empty() && several {
            self.remove_group(tree, g);
        } else if group.tabs.is_empty() {
            self.refresh(tree, g);
        } else {
            self.refresh(tree, g);
            if let Some(n) = next {
                let focus = tree.focused();
                self.select(tree, g, n);
                tree.set_focus(focus);
            }
        }
        Some(tab)
    }

    /// Put `tab` in group `g` at `at`, shown and focused.
    fn put_tab(&mut self, tree: &mut WidgetTree, g: usize, tab: Tab, at: usize) {
        let Some(group) = self.groups.get_mut(g) else {
            return;
        };
        tree.append(group.deck, tab.pane);
        let at = at.min(group.tabs.len());
        group.tabs.insert(at, tab);
        group.selected = group.selected.map(|s| if s >= at { s + 1 } else { s });
        self.refresh(tree, g);
        self.select(tree, g, at);
    }

    /// Close the session `view` (its tab in the tool window).
    fn close_tab(&mut self, tree: &mut WidgetTree, view: WidgetId, out: &mut Outcome) {
        let Some(Loc::Group(g, i)) = self.locate(view) else {
            return;
        };
        let had_focus = tree
            .focused()
            .is_some_and(|f| tree.is_descendant_or_self(f, self.groups[g].tabs[i].pane));
        if let Some(tab) = self.take_tab(tree, g, i) {
            self.forget_history(&tab);
            tree.remove(tab.pane);
        }
        if self.empty() {
            out.hide = true;
        } else if had_focus {
            let g = self.current.min(self.groups.len() - 1);
            if let Some(s) = self.groups[g].selected {
                self.select(tree, g, s);
            }
        }
    }

    /// Split the group of session `view` (S12): a new session beside it
    /// (in the same folder), or, with `move_it`, the session itself moved
    /// there (when its group has others).
    fn split(&mut self, tree: &mut WidgetTree, view: WidgetId, axis: Axis, move_it: bool) {
        let Some(Loc::Group(g, i)) = self.locate(view) else {
            return;
        };
        let Some((_, root)) = self.ids.get() else {
            return;
        };
        if move_it && self.groups[g].tabs.len() < 2 {
            return;
        }
        let h = self.add_group(tree, root, Some((g, axis)));
        if move_it {
            // Its group keeps others: no group goes, `h` stays.
            if let Some(tab) = self.take_tab(tree, g, i) {
                self.put_tab(tree, h, tab, 0);
            }
        } else {
            let dir = tree
                .get_mut_quiet::<TerminalView>(view)
                .and_then(|v| v.session.current_dir());
            self.current = h;
            self.starts.push(Start {
                launch: Launch::Default,
                dir,
                name: None,
                group: Some(self.groups[h].cell),
                select: true,
                history: None,
            });
        }
    }

    /// Unsplit (S12): the group with session `view` joins the group beside
    /// it, its tabs after that one's.
    fn unsplit(&mut self, tree: &mut WidgetTree, view: WidgetId) -> bool {
        let Some(Loc::Group(g, _)) = self.locate(view) else {
            return false;
        };
        if self.groups.len() < 2 {
            return false;
        }
        // The group beside it: the first on the other side of its split.
        let order = self.group_order(tree);
        let cell = self.groups[g].cell;
        let mut up = tree.parent(cell);
        let mut target = None;
        while let Some(w) = up {
            if self.splits.contains(&w) {
                if let Some((lead, trail)) = oxide_ui::kit::widgets::split_contents(tree, w) {
                    let other = if tree.is_descendant_or_self(cell, lead) {
                        trail
                    } else {
                        lead
                    };
                    target = order
                        .iter()
                        .copied()
                        .find(|&k| tree.is_descendant_or_self(self.groups[k].cell, other));
                }
                break;
            }
            up = tree.parent(w);
        }
        let Some(t) = target else { return false };
        let target_cell = self.groups[t].cell;
        let selected = self.groups[g].selected.map(|s| self.groups[g].tabs[s].view);
        while !self.groups[g].tabs.is_empty() {
            let Some(tab) = self.take_tab(tree, g, 0) else {
                break;
            };
            let Some(t) = self.groups.iter().position(|x| x.cell == target_cell) else {
                self.forget_history(&tab);
                tree.remove(tab.pane);
                continue;
            };
            let end = self.groups[t].tabs.len();
            self.put_tab(tree, t, tab, end);
            if !self.groups.iter().any(|x| x.cell == cell) {
                break;
            }
        }
        if let Some(Loc::Group(g, i)) = selected.and_then(|v| self.locate(v)) {
            self.select(tree, g, i);
        }
        true
    }

    /// The groups in the order they sit (left to right, top to bottom).
    fn group_order(&self, tree: &WidgetTree) -> Vec<usize> {
        let Some((_, root)) = self.ids.get() else {
            return Vec::new();
        };
        let mut order = Vec::new();
        let mut stack = vec![root];
        while let Some(w) = stack.pop() {
            if let Some(g) = self.groups.iter().position(|g| g.cell == w) {
                order.push(g);
                continue;
            }
            stack.extend(tree.children(w).iter().rev());
        }
        order
    }

    /// Go to Next (or Previous) Splitter (S12): the next group's session.
    fn next_splitter(&mut self, tree: &mut WidgetTree, forward: bool) -> bool {
        let order = self.group_order(tree);
        if order.len() < 2 {
            return false;
        }
        let at = order.iter().position(|&g| g == self.current).unwrap_or(0);
        let n = order.len();
        let next = order[if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        }];
        if let Some(s) = self.groups[next].selected {
            self.select(tree, next, s);
        }
        true
    }

    /// Move the session `view` to an editor tab (S12).
    fn move_to_editor(&mut self, tree: &mut WidgetTree, view: WidgetId, out: &mut Outcome) {
        let Some(Loc::Group(g, i)) = self.locate(view) else {
            return;
        };
        let title = self.groups[g]
            .shown
            .get(i)
            .map_or_else(|| self.groups[g].tabs[i].title(), |(t, _)| t.clone());
        let Some(tab) = self.take_tab(tree, g, i) else {
            return;
        };
        out.to_editor.push((tab.pane, title));
        self.in_editor.push(tab);
        self.editor_shown.clear();
        if self.empty() {
            out.hide = true;
        }
    }

    /// The session `pane`, taken out of its editor tab (detached), back to
    /// the tool window's current group (S12). Returns whether it was one.
    pub fn take_back(&mut self, tree: &mut WidgetTree, pane: WidgetId) -> bool {
        let Some(i) = self.in_editor.iter().position(|t| t.pane == pane) else {
            return false;
        };
        let tab = self.in_editor.remove(i);
        self.editor_shown.clear();
        tree.detach(tab.pane);
        tree.set_hidden(tab.pane, false);
        if self.groups.is_empty()
            && let Some((_, root)) = self.ids.get()
        {
            self.add_group(tree, root, None);
        }
        let g = self.current.min(self.groups.len().saturating_sub(1));
        let end = self.groups.get(g).map_or(0, |gr| gr.tabs.len());
        self.put_tab(tree, g, tab, end);
        true
    }

    /// ⌘F in the session `view` (S12): its find bar, opened or focused.
    pub fn find(&mut self, tree: &mut WidgetTree, view: WidgetId) -> bool {
        let Some(loc) = self.locate(view) else {
            return false;
        };
        // The selection, if one line, is what's looked for.
        let seed = tree
            .get_mut_quiet::<TerminalView>(self.tab(loc).view)
            .and_then(|v| {
                let t = v.selected_text()?;
                (!t.trim().is_empty() && !t.contains('\n')).then_some(t)
            });
        let last = self.last_query.clone();
        let tab = self.tab_mut(loc);
        match &mut tab.find {
            Some(f) => f.focus(tree, seed),
            None => {
                let mut query = last;
                if let Some(s) = seed {
                    query.text = s;
                }
                tab.find = Some(find::FindBar::open(tree, tab.pane, query));
            }
        }
        true
    }

    /// ⌘G / ⇧⌘G in the session `view` with its find bar open.
    pub fn find_step(&mut self, view: WidgetId, up: bool) -> bool {
        let Some(loc) = self.locate(view) else {
            return false;
        };
        match &mut self.tab_mut(loc).find {
            Some(f) => {
                f.step(up);
                true
            }
            None => false,
        }
    }

    /// Whether session `view` has its find bar open.
    pub fn find_open(&self, view: WidgetId) -> bool {
        self.locate(view)
            .is_some_and(|loc| self.tab(loc).find.is_some())
    }

    /// ⌘K in the session `view` (S12).
    pub fn clear(&mut self, tree: &mut WidgetTree, view: WidgetId) -> bool {
        let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
            return false;
        };
        for r in v.clear() {
            tree.invalidate(r);
        }
        true
    }

    /// ⌘↑ / ⌘↓ in the session `view` (S21).
    pub fn jump_command(&mut self, tree: &mut WidgetTree, view: WidgetId, next: bool) -> bool {
        let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
            return false;
        };
        for r in v.jump_command(next) {
            tree.invalidate(r);
        }
        true
    }

    /// ⌃→ / ⌃← in the session `view` (S12): its group's next or previous
    /// tab, wrapping.
    pub fn cycle(&mut self, tree: &mut WidgetTree, view: WidgetId, forward: bool) -> bool {
        let Some(Loc::Group(g, i)) = self.locate(view) else {
            return false;
        };
        let n = self.groups[g].tabs.len();
        if n < 2 {
            return true;
        }
        let next = if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
        self.select(tree, g, next);
        true
    }

    /// ⌃↓ in the session `view` (S12): its group's tabs in a list under
    /// its bar; choosing one shows it.
    pub fn show_tab_list(&mut self, tree: &mut WidgetTree, view: WidgetId) -> bool {
        let Some(Loc::Group(g, i)) = self.locate(view) else {
            return false;
        };
        if let Some((m, ..)) = self.list_menu.take()
            && tree.is_overlay(m)
        {
            tree.close_overlay(m);
        }
        let titles = self.shown_of(tree, &self.groups[g].tabs);
        let entries: Vec<MenuEntry> = titles
            .iter()
            .enumerate()
            .map(|(k, (title, _))| {
                let row = MenuRow::new(title.clone(), k);
                if k == i {
                    row.icon(oxide_ui::icons::actions_checked()).into()
                } else {
                    row.into()
                }
            })
            .collect();
        let at = self
            .bar_of(g)
            .map(|b| tree.frame(b))
            .unwrap_or_else(|| tree.frame(view));
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show_from_list(tree, entries, (at.x, at.y + at.h), chosen.clone());
        let views = self.groups[g].tabs.iter().map(|t| t.view).collect();
        self.list_menu = Some((menu, chosen, views));
        true
    }

    fn list_menu_chosen(&mut self, tree: &mut WidgetTree) {
        let Some((menu, chosen, views)) = self.list_menu.take() else {
            return;
        };
        match chosen.get() {
            Some(k) => {
                tree.close_overlay(menu);
                if let Some(Loc::Group(g, i)) = views.get(k).and_then(|v| self.locate(*v)) {
                    self.select(tree, g, i);
                }
            }
            None if tree.is_overlay(menu) => self.list_menu = Some((menu, chosen, views)),
            None => {}
        }
    }

    /// ⌃Space in the session `view` (S12): completion now.
    pub fn complete(&mut self, tree: &mut WidgetTree, view: WidgetId) -> bool {
        self.completer.request(tree, view);
        true
    }

    /// Rename Session… for the session `view` (S12): asks the workbench
    /// for the name.
    pub fn ask_rename(&self, tree: &mut WidgetTree, view: WidgetId, out: &mut Outcome) {
        let Some(loc) = self.locate(view) else {
            return;
        };
        // Under its tab (D-859), as other renames sit under what they
        // rename.
        let at = match loc {
            Loc::Group(g, i) => self
                .bar_of(g)
                .filter(|&b| tree.frame(b).w > 0.0)
                .and_then(|b| tree.get_mut_quiet::<TabBar>(b).map(|bar| bar.tab_rect(i)))
                .map(|r| Rect::new(r.x, r.y, r.w.max(240.0), r.h)),
            Loc::Editor(_) => None,
        }
        .unwrap_or_else(|| {
            let r = tree.frame(view);
            Rect::new(r.x, r.y, r.w.min(240.0), 24.0)
        });
        out.rename = Some((at, view, self.tab(loc).title()));
    }

    /// The name given to session `view` (S12); empty: back to its own.
    pub fn rename(&mut self, tree: &mut WidgetTree, view: WidgetId, name: &str) {
        let Some(loc) = self.locate(view) else {
            return;
        };
        let name = name.trim();
        self.tab_mut(loc).name = (!name.is_empty()).then(|| name.to_string());
        match loc {
            Loc::Group(g, _) => self.refresh(tree, g),
            Loc::Editor(_) => self.editor_shown.clear(),
        }
        // The editor tab's title follows on the next sync.
        self.busy_checked = None;
    }

    /// A session's menu (S12): its tab's (`on_tab`) or a right-click in
    /// it, at `pos` (window px).
    fn show_session_menu(
        &mut self,
        tree: &mut WidgetTree,
        view: WidgetId,
        pos: (f32, f32),
        on_tab: bool,
    ) {
        let Some(loc) = self.locate(view) else {
            return;
        };
        let view = self.tab(loc).view;
        if let Some((m, ..)) = self.session_menu.take()
            && tree.is_overlay(m)
        {
            tree.close_overlay(m);
        }
        let (in_tool, group_len) = match loc {
            Loc::Group(g, _) => (true, self.groups[g].tabs.len()),
            Loc::Editor(_) => (false, 0),
        };
        let several = self.groups.len() > 1;
        let (selection, alt) = tree
            .get_mut_quiet::<TerminalView>(view)
            .map_or((false, false), |v| {
                (v.has_selection(), v.on_alternate_screen())
            });
        let mut acts: Vec<MenuAct> = Vec::new();
        let mut row = |title: &str, a: MenuAct| {
            acts.push(a);
            MenuRow::new(title, acts.len() - 1)
        };
        let mut entries: Vec<MenuEntry> = Vec::new();
        if !on_tab {
            entries.push(
                row("Copy", MenuAct::Copy)
                    .keys("⌘C")
                    .enabled(selection)
                    .into(),
            );
            entries.push(row("Paste", MenuAct::Paste).keys("⌘V").into());
            entries.push(row("Select All", MenuAct::SelectAll).keys("⌘A").into());
            entries.push(MenuEntry::Separator);
            entries.push(row("Find…", MenuAct::Find).keys("⌘F").into());
            entries.push(
                row("Clear Terminal", MenuAct::Clear)
                    .keys("⌘K")
                    .enabled(!alt)
                    .into(),
            );
            entries.push(MenuEntry::Separator);
        }
        entries.push(row("New Session", MenuAct::NewSession).keys("⌘T").into());
        entries.push(row("Rename Session…", MenuAct::Rename).into());
        entries.push(if in_tool {
            row("Move to Editor", MenuAct::MoveToEditor)
                .keys("⌥⇧↩")
                .into()
        } else {
            row("Move to Terminal Tool Window", MenuAct::MoveToToolWindow).into()
        });
        if in_tool {
            entries.push(MenuEntry::Separator);
            entries.push(
                row("Split Right", MenuAct::SplitRight)
                    .icon(oxide_ui::icons::split_right())
                    .into(),
            );
            entries.push(
                row("Split Down", MenuAct::SplitDown)
                    .icon(oxide_ui::icons::split_down())
                    .into(),
            );
            if on_tab {
                entries.push(
                    row("Split and Move Right", MenuAct::SplitMoveRight)
                        .enabled(group_len > 1)
                        .into(),
                );
                entries.push(
                    row("Split and Move Down", MenuAct::SplitMoveDown)
                        .enabled(group_len > 1)
                        .into(),
                );
            }
            entries.push(row("Unsplit", MenuAct::Unsplit).enabled(several).into());
            entries.push(MenuEntry::Separator);
            if on_tab {
                entries.push(row("Close Tab", MenuAct::Close).keys("⌘W").into());
                entries.push(
                    row("Close Other Tabs", MenuAct::CloseOthers)
                        .enabled(group_len > 1)
                        .into(),
                );
                entries.push(row("Close All Tabs", MenuAct::CloseAll).into());
            } else {
                entries.push(row("Close Session", MenuAct::Close).keys("⌘W").into());
            }
        }
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, pos, chosen.clone());
        self.session_menu = Some((menu, chosen, view, acts));
    }

    fn session_menu_chosen(
        &mut self,
        tree: &mut WidgetTree,
        closing: &mut Vec<WidgetId>,
        out: &mut Outcome,
    ) {
        let Some((menu, chosen, view, acts)) = self.session_menu.take() else {
            return;
        };
        let Some(k) = chosen.get() else {
            if tree.is_overlay(menu) {
                self.session_menu = Some((menu, chosen, view, acts));
            }
            return;
        };
        tree.close_overlay(menu);
        let Some(&act) = acts.get(k) else { return };
        self.run_menu_act(tree, view, act, closing, out);
    }

    fn run_menu_act(
        &mut self,
        tree: &mut WidgetTree,
        view: WidgetId,
        act: MenuAct,
        closing: &mut Vec<WidgetId>,
        out: &mut Outcome,
    ) {
        let perform = |tree: &mut WidgetTree, a: &Action| {
            tree.set_focus(Some(view));
            tree.perform_action(a);
        };
        match act {
            MenuAct::NewSession => {
                if let Some(Loc::Group(g, _)) = self.locate(view) {
                    self.current = g;
                }
                self.request_new();
                if !matches!(self.locate(view), Some(Loc::Group(..))) {
                    out.show = true;
                }
            }
            MenuAct::Rename => self.ask_rename(tree, view, out),
            MenuAct::MoveToEditor => self.move_to_editor(tree, view, out),
            MenuAct::MoveToToolWindow => {
                // The workbench takes it out of its editor tab.
                out.show = true;
                if let Some(pane) = self.editor_pane(view) {
                    self.returning.push(pane);
                }
            }
            MenuAct::SplitRight => self.split(tree, view, Axis::Horizontal, false),
            MenuAct::SplitDown => self.split(tree, view, Axis::Vertical, false),
            MenuAct::SplitMoveRight => self.split(tree, view, Axis::Horizontal, true),
            MenuAct::SplitMoveDown => self.split(tree, view, Axis::Vertical, true),
            MenuAct::Unsplit => {
                self.unsplit(tree, view);
            }
            MenuAct::Close => closing.push(view),
            MenuAct::CloseOthers | MenuAct::CloseAll => {
                if let Some(Loc::Group(g, _)) = self.locate(view) {
                    closing.extend(
                        self.groups[g]
                            .tabs
                            .iter()
                            .map(|t| t.view)
                            .filter(|v| act == MenuAct::CloseAll || *v != view),
                    );
                }
            }
            MenuAct::Copy => perform(tree, &actions::COPY),
            MenuAct::Paste => perform(tree, &actions::PASTE),
            MenuAct::SelectAll => perform(tree, &actions::SELECT_ALL),
            MenuAct::Find => {
                self.find(tree, view);
            }
            MenuAct::Clear => {
                self.clear(tree, view);
            }
        }
    }

    /// Sessions asked to go back to the tool window from their editor tabs
    /// (their panes; S12): the workbench takes them out and calls
    /// [`Terminal::take_back`].
    pub fn take_returning(&mut self) -> Vec<WidgetId> {
        std::mem::take(&mut self.returning)
    }

    /// Ask for session `view` (in an editor tab) to go back.
    pub fn request_return(&mut self, view: WidgetId) -> bool {
        match self.editor_pane(view) {
            Some(pane) => {
                self.returning.push(pane);
                true
            }
            None => false,
        }
    }

    /// Run a session's action from the workbench (⌥⇧↩, splits, Rename…)
    /// for `view`.
    pub fn act(&mut self, tree: &mut WidgetTree, view: WidgetId, action: &Action) -> Outcome {
        let mut out = Outcome::default();
        let mut closing = Vec::new();
        let act = if *action == MOVE_TO_EDITOR {
            MenuAct::MoveToEditor
        } else if *action == RENAME_SESSION {
            MenuAct::Rename
        } else if *action == actions::SPLIT_RIGHT {
            MenuAct::SplitRight
        } else if *action == actions::SPLIT_DOWN {
            MenuAct::SplitDown
        } else if *action == actions::UNSPLIT {
            MenuAct::Unsplit
        } else {
            return out;
        };
        self.run_menu_act(tree, view, act, &mut closing, &mut out);
        out
    }

    /// Whether the session `view` is in the tool window (not an editor
    /// tab), and whether its group is one of several.
    pub fn in_tool_window(&self, view: WidgetId) -> Option<bool> {
        match self.locate(view)? {
            Loc::Group(..) => Some(self.groups.len() > 1),
            Loc::Editor(_) => None,
        }
    }

    /// Go to Next/Previous Splitter with the focus in a session.
    pub fn go_to_splitter(&mut self, tree: &mut WidgetTree, forward: bool) -> bool {
        self.next_splitter(tree, forward)
    }

    /// Tabs dragged (S12): along a bar, onto another group's bar, to a
    /// group's edge (a new split), into a group, or out to the editor
    /// area (an editor tab).
    fn run_drags(&mut self, tree: &mut WidgetTree, editor_area: Rect, out: &mut Outcome) {
        let drags: Vec<(WidgetId, TabDrag)> = self.drags.borrow_mut().drain(..).collect();
        for (bar, drag) in drags {
            let from_group = if self.groups.len() == 1 {
                Some(0)
            } else {
                self.groups.iter().position(|g| g.bar == bar)
            };
            let Some(fg) = from_group else { continue };
            let (from, pos, dropped, shown) = match drag {
                TabDrag::Move { from, pos } => (from, pos, false, None),
                TabDrag::Drop { from, pos, slot } => (from, pos, true, slot),
            };
            let width = tree
                .get_mut_quiet::<TabBar>(bar)
                .map_or(100.0, |b| b.dragged_width());
            // Dropped on its own bar: where the target was shown (the bar
            // has let go of the drag by now, D-1136).
            let target = match shown {
                Some(s) => Some(DropAt::Bar(fg, s)),
                None => self.drop_target(tree, pos, editor_area),
            };
            // Room on the bar it would go to; none elsewhere.
            for g in 0..self.groups.len() {
                let slot = match target {
                    Some(DropAt::Bar(t, s)) if t == g && !dropped => Some((s, width)),
                    _ => None,
                };
                if let Some(b) = self.bar_of(g)
                    && let Some(tb) = tree.get_mut_quiet::<TabBar>(b)
                    && tb.drop_slot() != slot
                {
                    let r = tb.set_drop_slot(slot);
                    tree.invalidate(r);
                }
            }
            if !dropped {
                self.show_drop_hint(tree, target, editor_area);
                continue;
            }
            self.show_drop_hint(tree, None, editor_area);
            let Some(view) = self.groups[fg].tabs.get(from).map(|t| t.view) else {
                continue;
            };
            let Some((_, root)) = self.ids.get() else {
                continue;
            };
            match target {
                Some(DropAt::Bar(t, slot)) if t == fg => {
                    let grp = &mut self.groups[fg];
                    let to = slot.min(grp.tabs.len() - 1);
                    grp.selected = crate::editors::move_tab(&mut grp.tabs, grp.selected, from, to);
                    self.refresh(tree, fg);
                }
                Some(DropAt::Bar(t, slot)) => {
                    let cell = self.groups[t].cell;
                    if let Some(tab) = self.take_tab(tree, fg, from)
                        && let Some(t) = self.groups.iter().position(|g| g.cell == cell)
                    {
                        self.put_tab(tree, t, tab, slot);
                    }
                }
                Some(DropAt::Into(t)) if t != fg => {
                    let cell = self.groups[t].cell;
                    if let Some(tab) = self.take_tab(tree, fg, from)
                        && let Some(t) = self.groups.iter().position(|g| g.cell == cell)
                    {
                        let end = self.groups[t].tabs.len();
                        self.put_tab(tree, t, tab, end);
                    }
                }
                Some(DropAt::Edge(t, axis, after)) => {
                    // Its own group's edge, alone in it: nothing to do.
                    if t == fg && self.groups[fg].tabs.len() < 2 {
                        continue;
                    }
                    let cell = self.groups[t].cell;
                    let Some(tab) = self.take_tab(tree, fg, from) else {
                        continue;
                    };
                    let Some(t) = self.groups.iter().position(|g| g.cell == cell) else {
                        self.forget_history(&tab);
                        tree.remove(tab.pane);
                        continue;
                    };
                    let h = self.add_group(tree, root, Some((t, axis)));
                    if !after {
                        // Before: the new group takes the split's first
                        // side, the old one moves after it.
                        swap_split_sides(tree, self.groups[h].cell);
                    }
                    self.put_tab(tree, h, tab, 0);
                }
                Some(DropAt::Editor) => self.move_to_editor(tree, view, out),
                _ => {}
            }
        }
    }

    /// Where a tab dragged to `pos` would go.
    fn drop_target(&self, tree: &mut WidgetTree, pos: (f32, f32), editor: Rect) -> Option<DropAt> {
        let inside =
            |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        for g in 0..self.groups.len() {
            if let Some(b) = self.bar_of(g)
                && !tree.is_hidden(b)
                && let Some(tb) = tree.get_mut_quiet::<TabBar>(b)
                && tb.over(pos)
            {
                return Some(DropAt::Bar(g, tb.slot_at(pos.0)));
            }
        }
        for (g, group) in self.groups.iter().enumerate() {
            let r = tree.frame(group.deck);
            if r.w <= 0.0 || !inside(r) {
                continue;
            }
            let (fx, fy) = ((pos.0 - r.x) / r.w, (pos.1 - r.y) / r.h);
            return Some(if fx < EDGE {
                DropAt::Edge(g, Axis::Horizontal, false)
            } else if fx > 1.0 - EDGE {
                DropAt::Edge(g, Axis::Horizontal, true)
            } else if fy < EDGE {
                DropAt::Edge(g, Axis::Vertical, false)
            } else if fy > 1.0 - EDGE {
                DropAt::Edge(g, Axis::Vertical, true)
            } else {
                DropAt::Into(g)
            });
        }
        (editor.w > 0.0 && inside(editor)).then_some(DropAt::Editor)
    }

    /// The hint for where a dragged tab would land (`None`: none).
    fn show_drop_hint(&mut self, tree: &mut WidgetTree, at: Option<DropAt>, editor: Rect) {
        let rect = match at {
            Some(DropAt::Into(g)) => Some(tree.frame(self.groups[g].deck)),
            Some(DropAt::Edge(g, axis, after)) => {
                let r = tree.frame(self.groups[g].deck);
                Some(match (axis, after) {
                    (Axis::Horizontal, false) => Rect::new(r.x, r.y, r.w / 2.0, r.h),
                    (Axis::Horizontal, true) => Rect::new(r.x + r.w / 2.0, r.y, r.w / 2.0, r.h),
                    (Axis::Vertical, false) => Rect::new(r.x, r.y, r.w, r.h / 2.0),
                    (Axis::Vertical, true) => Rect::new(r.x, r.y + r.h / 2.0, r.w, r.h / 2.0),
                })
            }
            Some(DropAt::Editor) => Some(editor),
            _ => None,
        }
        .map(|r| {
            Rect::new(
                r.x + 2.0,
                r.y + 2.0,
                (r.w - 4.0).max(1.0),
                (r.h - 4.0).max(1.0),
            )
        });
        if self.drop_hint.map(|(_, r)| r) == rect {
            return;
        }
        if let Some((o, _)) = self.drop_hint.take() {
            tree.close_overlay(o);
        }
        if let Some(r) = rect {
            let o = tree.show_overlay(
                DropHint { size: (r.w, r.h) },
                Rect::new(r.x, r.y, 1.0, 1.0),
                OverlayOptions {
                    placement: Placement::At,
                    dismiss_on_outside_click: false,
                    ..Default::default()
                },
            );
            self.drop_hint = Some((o, r));
        }
        self.drop_at = at;
    }

    /// A file dropped at `pos` (S12): on a session, its path typed there
    /// (quoted for the shell); on a group's tabs, a new session in it (a
    /// folder, or a file's own folder). Returns whether a terminal took
    /// it.
    pub fn drop_path(&mut self, tree: &mut WidgetTree, path: &Path, pos: (f32, f32)) -> bool {
        let inside =
            |r: Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        if self.was_shown {
            for g in 0..self.groups.len() {
                if let Some(b) = self.bar_of(g)
                    && !tree.is_hidden(b)
                    && inside(tree.frame(b))
                {
                    let dir = if path.is_dir() {
                        path.to_path_buf()
                    } else {
                        path.parent().unwrap_or(path).to_path_buf()
                    };
                    self.starts.push(Start {
                        launch: Launch::Default,
                        dir: Some(dir),
                        name: None,
                        group: Some(self.groups[g].cell),
                        select: true,
                        history: None,
                    });
                    return true;
                }
            }
        }
        let shown: Vec<WidgetId> = self
            .groups
            .iter()
            .filter(|_| self.was_shown)
            .filter_map(|g| g.selected.and_then(|s| g.tabs.get(s)).map(|t| t.view))
            .chain(
                self.in_editor
                    .iter()
                    .filter(|t| shown_in_tree(tree, t.pane))
                    .map(|t| t.view),
            )
            .collect();
        for view in shown {
            if !inside(tree.frame(view)) {
                continue;
            }
            let kind = self.locate(view).map_or(completion::ShellKind::Posix, |l| {
                self.shell_kind(&self.tab(l).launch)
            });
            let text = format!("{} ", completion::escape_for(&path.to_string_lossy(), kind));
            if let Some(v) = tree.get_mut_quiet::<TerminalView>(view) {
                v.paste_text(&text);
            }
            tree.set_focus(Some(view));
            return true;
        }
        false
    }

    /// Whether a tab's session gets command completion, and how its
    /// shell escapes (D-854): only a local Unix shell's (or fish's).
    fn completes(&self, launch: &Launch) -> Option<completion::ShellKind> {
        if !matches!(launch, Launch::Default | Launch::Shell(_)) {
            return None;
        }
        let kind = self.shell_kind(launch);
        matches!(
            kind,
            completion::ShellKind::Posix | completion::ShellKind::Fish
        )
        .then_some(kind)
    }

    /// How the shell a tab runs takes special characters (D-850): its
    /// own, the settings', or the user's; a remote one's is taken to be a
    /// Unix shell's.
    fn shell_kind(&self, launch: &Launch) -> completion::ShellKind {
        match launch {
            Launch::Shell(path) => completion::ShellKind::of(path),
            Launch::Default | Launch::Command { .. } => {
                let set = self.settings.shell.trim();
                completion::ShellKind::of(&if set.is_empty() {
                    oxide_terminal::default_shell()
                } else {
                    set.to_string()
                })
            }
            Launch::Ssh(_) | Launch::Program { .. } => completion::ShellKind::Posix,
        }
    }

    /// The sessions to keep for next time (S12): each tab's name if given,
    /// what it runs (a shell from the ⌄ menu) and its folder now; agents'
    /// commands, SSH sessions and ended ones left out. Sessions of last
    /// time not started yet are kept as they were, first (D-852): a run
    /// whose only session was an agent's command loses none.
    pub fn to_json(&self, tree: &mut WidgetTree) -> Value {
        let mut saved = self.saved.clone();
        let mut selected = self.saved_selected.filter(|&i| i < saved.len());
        let current_view = self
            .groups
            .get(self.current)
            .and_then(|g| g.selected.and_then(|s| g.tabs.get(s)))
            .map(|t| t.view);
        for t in self.all_tabs() {
            let shell = match &t.launch {
                Launch::Default => None,
                Launch::Shell(p) => Some(p.clone()),
                _ => continue,
            };
            if t.ended {
                continue;
            }
            let dir = tree.get_mut_quiet::<TerminalView>(t.view).and_then(|v| {
                v.session
                    .current_dir()
                    .or_else(|| Some(v.session.cwd.clone()))
            });
            if Some(t.view) == current_view {
                selected = Some(saved.len());
            }
            saved.push(Saved {
                name: t.name.clone(),
                shell,
                dir,
                history: t.history.clone(),
            });
        }
        saved_json(&saved, selected)
    }

    /// Sessions of last time (S12), started when the tool window shows.
    pub fn restore(&mut self, v: &Value) {
        let Some(tabs) = v["sessions"].as_array() else {
            return;
        };
        self.saved = tabs
            .iter()
            .map(|t| Saved {
                name: t["name"].as_str().map(str::to_string),
                shell: t["shell"].as_str().map(str::to_string),
                dir: t["dir"].as_str().map(PathBuf::from),
                history: t["history"].as_str().map(str::to_string),
            })
            .collect();
        self.saved_selected = v["selected"].as_u64().map(|s| s as usize);
    }
}

/// The JSON of sessions kept.
fn saved_json(saved: &[Saved], selected: Option<usize>) -> Value {
    json!({
        "sessions": saved.iter().map(|s| {
            let mut v = json!({
                "name": s.name,
                "shell": s.shell,
                "dir": s.dir.as_ref().map(|d| d.to_string_lossy()),
            });
            // Its own history file (D-861), when its shell keeps one.
            if let Some(h) = &s.history {
                v["history"] = json!(h);
            }
            v
        }).collect::<Vec<_>>(),
        "selected": selected,
    })
}

/// Whether `id` and every widget above it are shown.
fn shown_in_tree(tree: &WidgetTree, id: WidgetId) -> bool {
    let mut at = Some(id);
    while let Some(w) = at {
        if tree.is_hidden(w) {
            return false;
        }
        at = tree.parent(w);
    }
    true
}

/// Swap a split's sides: the cell `cell` (its trailing side, just made)
/// goes first. The split's sized pane stays the trailing one, its size
/// kept.
fn swap_split_sides(tree: &mut WidgetTree, cell: WidgetId) {
    let mut up = tree.parent(cell);
    while let Some(w) = up {
        if let Some((lead, trail)) = oxide_ui::kit::widgets::split_contents(tree, w) {
            if trail != cell {
                return;
            }
            let (lp, tp) = (tree.parent(lead), tree.parent(trail));
            if let (Some(lp), Some(tp)) = (lp, tp) {
                tree.detach(lead);
                tree.detach(trail);
                tree.append(lp, trail);
                tree.append(tp, lead);
                tree.set_needs_layout();
            }
            return;
        }
        up = tree.parent(w);
    }
}

/// A column or row that fills its parent and may shrink to nothing.
fn fill_style(direction: FlexDirection) -> Style {
    Style {
        flex_direction: direction,
        flex_grow: 1.0,
        flex_shrink: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }
}

/// A row of session tabs: small, inline, grey with the focus in a session
/// (D-146, D-451); their clicks to `requests`, their drags to `drags`.
fn session_bar(
    requests: Rc<RefCell<Vec<TabRequest>>>,
    drags: Rc<RefCell<Vec<(WidgetId, TabDrag)>>>,
) -> TabBar {
    let (sel, close, menu) = (requests.clone(), requests.clone(), requests);
    TabBar::new()
        .inline()
        .small()
        .stays_grey()
        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
        .on_menu(move |_, i, pos| menu.borrow_mut().push(TabRequest::Menu(i, pos)))
        .on_drag(move |cx, d| drags.borrow_mut().push((cx.id(), d)))
}

/// A tool's configuration for a command line (Run Anything's, D-618).
pub type IdeCommand = fn(&str) -> Option<crate::profile::RunRequest>;
type IdeCommands = Rc<RefCell<Vec<(&'static str, IdeCommand)>>>;

/// The run request for `line` from the tool its first word names.
fn ide_request(
    commands: &[(&'static str, IdeCommand)],
    line: &str,
) -> Option<crate::profile::RunRequest> {
    let word = line.split_whitespace().next()?;
    commands
        .iter()
        .filter(|(w, _)| *w == word)
        .find_map(|(_, f)| f(line))
}

/// The IDE's own actions that keep their keys in a session with Override
/// IDE shortcuts on (S21): the Terminal's own, switching tabs and tool
/// windows, hiding the tool window.
pub fn kept_actions(extra: &[String]) -> Vec<Action> {
    let mut v: Vec<Action> = [
        "terminal.*",
        "toolwindow.*",
        "editor.previousSplitter",
        "editor.nextSplitter",
        "editor.previousTab",
        "editor.nextTab",
    ]
    .into_iter()
    .map(Action::new)
    .collect();
    v.extend(extra.iter().map(|id| Action(id.trim().to_string().into())));
    v
}

/// Settings ▸ Tools ▸ Terminal (D-453), as RustRover's page: where
/// sessions start and their environment (per project), the font, then
/// the shell, tabs' names and how the terminal behaves.
pub fn settings() -> Vec<crate::settings::SettingDef> {
    use crate::settings::SettingDef as S;
    const PAGE: &str = "Tools/Terminal";
    const PROJECT: &str = "Project Settings";
    const FONT: &str = "Font Settings";
    const APP: &str = "Application Settings";
    vec![
        S::text("terminal.start_directory", "Start directory", PAGE, "")
            .help("Where new sessions start; relative to the project. Empty: the project's folder.")
            .per_project()
            .section(PROJECT),
        S::text("terminal.environment", "Environment variables", PAGE, "")
            .help("Added to new sessions, as NAME=value; separate them with semicolons.")
            .per_project()
            .section(PROJECT),
        S::text("terminal.font", "Font", PAGE, "")
            .help("Tried first, then JetBrains Mono, Nerd Fonts and Menlo. Empty: those.")
            .section(FONT),
        S::text("terminal.fallback_font", "Fallback font", PAGE, "")
            .help("Tried for characters the font doesn't have, before JetBrains Mono, Nerd Fonts and Menlo.")
            .section(FONT),
        S::int("terminal.font_size", "Size", PAGE, 13, 8, 32).section(FONT),
        S::choice(
            "terminal.line_height",
            "Line height",
            PAGE,
            &[
                ("1.0", "1.0"),
                ("1.1", "1.1"),
                ("1.2", "1.2"),
                ("1.3", "1.3"),
                ("1.4", "1.4"),
                ("1.5", "1.5"),
            ],
            "1.0",
        )
        .section(FONT),
        S::choice(
            "terminal.column_width",
            "Column width",
            PAGE,
            &[
                ("0.8", "0.8"),
                ("0.9", "0.9"),
                ("1.0", "1.0"),
                ("1.1", "1.1"),
                ("1.2", "1.2"),
                ("1.3", "1.3"),
                ("1.4", "1.4"),
                ("1.5", "1.5"),
            ],
            "1.0",
        )
        .help("Each column this many times the font's width.")
        .section(FONT),
        S::text("terminal.shell", "Shell path", PAGE, "")
            .help("The shell new sessions start, as a login shell. Empty: your own ($SHELL).")
            .section(APP),
        S::text("terminal.tab_name", "Default tab name", PAGE, "Local").section(APP),
        S::choice(
            "terminal.title_as_tab_name",
            "Use the program's title as the tab's name",
            PAGE,
            &[
                ("never", "Never"),
                ("running", "When a command is running"),
                ("always", "Always"),
            ],
            "running",
        )
        .section(APP),
        S::choice(
            "terminal.min_contrast",
            "Enforce minimum contrast ratio",
            PAGE,
            &[
                ("off", "Off"),
                ("3", "3"),
                ("4.5", "4.5"),
                ("7", "7"),
            ],
            "4.5",
        )
        .help("Text too close to its background is lightened or darkened to this ratio.")
        .section(APP),
        S::bool("terminal.audible_bell", "Audible bell", PAGE, true).section(APP),
        S::bool(
            "terminal.separators",
            "Show separators between commands",
            PAGE,
            true,
        )
        .help("A line over each prompt after a command, red when the command failed. ⌘↑ and ⌘↓ move between commands. In zsh, bash and fish.")
        .section(APP),
        S::bool(
            "terminal.run_with_ide",
            "Run Commands using IDE",
            PAGE,
            true,
        )
        .help("A command the IDE can run is underlined as you type it; ⌘⏎ runs it as a run configuration, ⏎ in the shell.")
        .section(APP),
        S::bool(
            "terminal.override_shortcuts",
            "Override IDE shortcuts",
            PAGE,
            true,
        )
        .help("Keys without ⌘ go to the shell, not the IDE's actions, but for the Terminal's own, switching tabs and tool windows, and those listed below.")
        .section(APP),
        S::list(
            "terminal.kept_shortcuts",
            "Actions that keep their shortcuts",
            PAGE,
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .help("Action ids (as Find Action shows them; a trailing * takes every one starting so) whose keys stay the IDE's with Override IDE shortcuts on.")
        .section(APP),
        S::bool(
            "terminal.completion",
            "Show the command completion popup as you type",
            PAGE,
            true,
        )
        .help("Commands, options, branches and paths at the shell's prompt. ⌃Space shows it anyway.")
        .section(APP),
        S::bool(
            "terminal.close_on_exit",
            "Close session when it ends",
            PAGE,
            true,
        )
        .section(APP),
        S::bool("terminal.mouse_reporting", "Mouse reporting", PAGE, true)
            .help("Programs may use the mouse. Hold Shift to select text anyway.")
            .section(APP),
        S::bool(
            "terminal.escape_to_editor",
            "Move focus to the editor with Escape",
            PAGE,
            false,
        )
        .section(APP),
        S::bool(
            "terminal.copy_on_select",
            "Copy to clipboard on selection",
            PAGE,
            false,
        )
        .section(APP),
        S::bool(
            "terminal.paste_on_middle_click",
            "Paste on middle mouse button click",
            PAGE,
            true,
        )
        .section(APP),
        S::bool("terminal.links", "Highlight hyperlinks", PAGE, true)
            .help("Web addresses and files underline under ⌘ and open on ⌘-click.")
            .section(APP),
        S::bool("terminal.option_as_meta", "Use Option as Meta key", PAGE, false)
            .help("⌥ with a key sends Esc and the key, for shells' word motions. Off: ⌥ types what it types (# on some layouts).")
            .section(APP),
        S::choice(
            "terminal.cursor_shape",
            "Cursor shape",
            PAGE,
            &[
                ("block", "Block"),
                ("underline", "Underline"),
                ("bar", "Vertical"),
            ],
            "block",
        )
        .section(APP),
    ]
}

/// The Terminal settings as `settings` hold them (D-453).
pub fn from_settings(settings: &crate::settings::Settings) -> TerminalSettings {
    use oxide_terminal::CursorStyle;
    let text = |k: &str| settings.text(k);
    TerminalSettings {
        shell: text("terminal.shell"),
        start_dir: text("terminal.start_directory"),
        env: parse_env(&text("terminal.environment")),
        tab_name: text("terminal.tab_name"),
        title: match text("terminal.title_as_tab_name").as_str() {
            "never" => TitleMode::Never,
            "always" => TitleMode::Always,
            _ => TitleMode::Running,
        },
        close_on_exit: settings.bool("terminal.close_on_exit"),
        bell: settings.bool("terminal.audible_bell"),
        completion: settings.bool("terminal.completion"),
        view: TerminalOptions {
            font: text("terminal.font"),
            font_size: settings.int("terminal.font_size") as f32,
            line_height: text("terminal.line_height").parse().unwrap_or(1.0),
            cursor: match text("terminal.cursor_shape").as_str() {
                "underline" => CursorStyle::Underline,
                "bar" => CursorStyle::Bar,
                _ => CursorStyle::Block,
            },
            min_contrast: text("terminal.min_contrast").parse().ok(),
            mouse_reporting: settings.bool("terminal.mouse_reporting"),
            copy_on_select: settings.bool("terminal.copy_on_select"),
            paste_on_middle_click: settings.bool("terminal.paste_on_middle_click"),
            links: settings.bool("terminal.links"),
            option_as_meta: settings.bool("terminal.option_as_meta"),
            escape_to_editor: settings.bool("terminal.escape_to_editor"),
            fallback_font: text("terminal.fallback_font"),
            column_width: text("terminal.column_width").parse().unwrap_or(1.0),
            separators: settings.bool("terminal.separators"),
            override_shortcuts: settings.bool("terminal.override_shortcuts"),
            ide_actions: kept_actions(&settings.list("terminal.kept_shortcuts")),
            run_with_ide: settings.bool("terminal.run_with_ide"),
        },
    }
}

/// What a row of ⌄'s menu does.
#[derive(Debug, PartialEq)]
enum MenuChoice {
    Shell(String),
    Ssh,
    Settings,
}

/// ⌄'s rows for `shells` (each by its name; ids 0..), New SSH Session…
/// and Settings; and the shells, by row id.
fn menu_entries(shells: Vec<String>) -> (Vec<MenuEntry>, Vec<String>) {
    let n = shells.len();
    let mut entries: Vec<MenuEntry> = shells
        .iter()
        .enumerate()
        .map(|(i, p)| MenuRow::new(oxide_terminal::shell_name(p), i).into())
        .collect();
    entries.push(MenuRow::new("New SSH Session…", n).into());
    entries.push(MenuEntry::Separator);
    entries.push(
        MenuRow::new("Settings", n + 1)
            .icon(oxide_ui::icons::general_settings())
            .into(),
    );
    (entries, shells)
}

/// What row `id` of [`menu_entries`]' menu for `shells` does.
fn menu_choice(id: usize, shells: &[String]) -> MenuChoice {
    match shells.get(id) {
        Some(p) => MenuChoice::Shell(p.clone()),
        None if id == shells.len() => MenuChoice::Ssh,
        None => MenuChoice::Settings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_menu_lists_shells_then_ssh_then_settings() {
        let shells = vec!["/bin/bash".to_string(), "/bin/zsh".to_string()];
        let (entries, shells) = menu_entries(shells);
        let titles: Vec<String> = entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(r) => r.title.clone(),
                MenuEntry::Separator => "-".into(),
            })
            .collect();
        assert_eq!(titles, ["bash", "zsh", "New SSH Session…", "-", "Settings"]);
        assert_eq!(
            menu_choice(1, &shells),
            MenuChoice::Shell("/bin/zsh".into())
        );
        assert_eq!(menu_choice(2, &shells), MenuChoice::Ssh);
        assert_eq!(menu_choice(3, &shells), MenuChoice::Settings);
    }

    /// The settings' defaults are the terminal's (D-453): nothing changes
    /// until the user changes it.
    #[test]
    fn the_settings_defaults_are_the_terminals() {
        let settings = crate::settings::Settings::default();
        assert_eq!(from_settings(&settings), TerminalSettings::default());
    }

    #[test]
    fn environment_variables_parse_as_intellij_writes_them() {
        assert_eq!(
            parse_env("RUST_LOG=debug; PATH_EXTRA = /opt/bin ;\nEMPTY=;=nameless; junk"),
            [
                ("RUST_LOG".to_string(), "debug".to_string()),
                ("PATH_EXTRA".to_string(), "/opt/bin".to_string()),
                ("EMPTY".to_string(), String::new()),
            ]
        );
    }

    /// The Terminal in a tree of its own, its sessions `/bin/sh` with a
    /// home of their own (no rc files, no history of the user's touched),
    /// in a scratch folder.
    fn in_tree(name: &str) -> (WidgetTree, Terminal, PathBuf) {
        let dir = std::env::temp_dir().join(format!("oxide-term-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(fill_style(FlexDirection::Column)));
        tree.set_root(root);
        let mut t = Terminal::default();
        t.set_settings(TerminalSettings {
            shell: "/bin/sh".into(),
            env: vec![
                ("HOME".into(), dir.to_string_lossy().into_owned()),
                (
                    "HISTFILE".into(),
                    dir.join("history").to_string_lossy().into_owned(),
                ),
            ],
            ..Default::default()
        });
        let tw = t.tool_window();
        let handle = crate::WorkbenchHandle::default();
        let header = (tw.title_accessory.unwrap())(&mut tree, &handle);
        // The header's row, as the tool window's (its height fixed).
        let head = tree.add(Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(30.0),
            },
            ..Default::default()
        }));
        tree.append(head, header);
        tree.append(root, head);
        let content = (tw.content)(&mut tree, &handle);
        tree.append(root, content);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 500.0), 2.0, &mut text);
        (tree, t, dir)
    }

    fn sync(t: &mut Terminal, tree: &mut WidgetTree, dir: &Path) -> Outcome {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let out = t.sync_with(
            tree,
            true,
            dir,
            Some(wake),
            Rect::new(0.0, 0.0, 900.0, 200.0),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 500.0), 2.0, &mut text);
        out
    }

    fn tab_counts(t: &Terminal) -> Vec<usize> {
        t.groups.iter().map(|g| g.tabs.len()).collect()
    }

    /// S12: tabs split into groups and back, a session moved to an editor
    /// tab and back, renamed, and kept for next time.
    #[cfg(unix)]
    #[test]
    fn sessions_split_move_rename_and_are_kept() {
        let (mut tree, mut t, dir) = in_tree("groups");
        sync(&mut t, &mut tree, &dir);
        assert_eq!(tab_counts(&t), [1], "showing it starts a session");
        t.request_new();
        sync(&mut t, &mut tree, &dir);
        assert_eq!(tab_counts(&t), [2]);
        let header = t.ids.get().unwrap().0;
        assert!(!tree.is_hidden(header), "one group: its tabs in the header");
        // Split and Move Right: the session in a group of its own.
        let first = t.groups[0].tabs[0].view;
        // The tool window at the bottom: every session's rows on its
        // bottom edge (D-1797855126); at a side, from the top.
        for bottom in [true, false, true] {
            t.at_bottom = bottom;
            sync(&mut t, &mut tree, &dir);
            for tab in &t.groups[0].tabs {
                let v = tree.get_mut_quiet::<TerminalView>(tab.view).unwrap();
                assert_eq!(v.bottom_aligned(), bottom);
            }
        }
        t.split(&mut tree, first, Axis::Horizontal, true);
        assert_eq!(tab_counts(&t), [1, 1]);
        assert!(tree.is_hidden(header), "several: each group its own tabs");
        assert!(!tree.is_hidden(t.groups[1].head));
        assert_eq!(t.locate(first), Some(Loc::Group(1, 0)));
        assert!(tree.focused() == Some(first));
        // Go to Next Splitter, twice: round to where it was.
        assert!(t.next_splitter(&mut tree, true));
        assert_eq!(t.current, 0);
        assert!(t.next_splitter(&mut tree, false));
        assert_eq!(t.current, 1);
        // Unsplit: back into the other group.
        assert!(t.unsplit(&mut tree, first));
        assert_eq!(tab_counts(&t), [2]);
        assert!(!tree.is_hidden(header));
        assert!(t.splits.is_empty());
        // Split Down: a new session beside it.
        t.split(&mut tree, first, Axis::Vertical, false);
        sync(&mut t, &mut tree, &dir);
        assert_eq!(tab_counts(&t), [2, 1]);
        // Its last tab closed: the group goes.
        let lone = t.groups[1].tabs[0].view;
        let mut out = Outcome::default();
        t.close_tab(&mut tree, lone, &mut out);
        assert_eq!(tab_counts(&t), [2]);
        assert!(!out.hide);
        // Move to Editor: the pane handed over, the tab gone from here.
        let mut out = Outcome::default();
        t.move_to_editor(&mut tree, first, &mut out);
        assert_eq!(tab_counts(&t), [1]);
        let (pane, title) = out.to_editor[0].clone();
        sync(&mut t, &mut tree, &dir);
        let v = tree.get_mut_quiet::<TerminalView>(first).unwrap();
        assert!(!v.bottom_aligned(), "in an editor tab: from the top");
        assert_eq!(title, "Local");
        assert!(t.is_pane(pane));
        assert_eq!(t.in_tool_window(first), None);
        // Back: in the tool window again.
        tree.append(tree.root().unwrap(), pane);
        assert!(t.request_return(first));
        assert_eq!(t.take_returning(), [pane]);
        assert!(t.take_back(&mut tree, pane));
        assert_eq!(tab_counts(&t), [2]);
        assert!(!t.is_pane(pane));
        // Renamed: its title, kept for next time with its folder.
        t.rename(&mut tree, first, "Server");
        assert_eq!(t.tab(t.locate(first).unwrap()).title(), "Server");
        let kept = t.to_json(&mut tree);
        let sessions = kept["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 2);
        assert!(sessions.iter().any(|s| s["name"] == "Server"));
        assert!(sessions.iter().all(|s| s["dir"].as_str().is_some()));
        assert!(kept["selected"].as_u64().is_some());
        // Next time: started as they were when it shows.
        let (mut tree2, mut t2, _) = in_tree("groups-again");
        t2.restore(&kept);
        assert_eq!(
            t2.to_json(&mut tree2),
            kept,
            "kept as they were until started"
        );
        sync(&mut t2, &mut tree2, &dir);
        assert_eq!(tab_counts(&t2), [2]);
        let titles: Vec<String> = t2.groups[0].tabs.iter().map(Tab::title).collect();
        assert!(titles.contains(&"Server".to_string()), "{titles:?}");
        // An empty name: its own again.
        t.rename(&mut tree, first, " ");
        assert_eq!(t.tab(t.locate(first).unwrap()).title(), "Local");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// S12: ⌘F finds through the scrollback, newest first; up and down
    /// wrap; Escape closes and the highlights go. ⌘K clears.
    #[cfg(unix)]
    #[test]
    fn find_searches_the_scrollback_and_clear_empties_it() {
        let (mut tree, mut t, dir) = in_tree("find");
        sync(&mut t, &mut tree, &dir);
        let view = t.groups[0].tabs[0].view;
        {
            let v = tree.get_mut_quiet::<TerminalView>(view).unwrap();
            for i in 0..200 {
                let line = if i % 50 == 0 {
                    format!("line {i} NEEDLE here\r\n")
                } else {
                    format!("line {i}\r\n")
                };
                v.session.print(&line);
            }
        }
        assert!(t.find(&mut tree, view));
        let pane = t.groups[0].tabs[0].pane;
        assert_eq!(tree.children(pane).len(), 2, "the bar over the session");
        {
            let f = t.groups[0].tabs[0].find.as_ref().unwrap();
            f.shared.borrow_mut().query.text = "needle".into();
        }
        sync(&mut t, &mut tree, &dir);
        let found = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<TerminalView>(view)
                .unwrap()
                .search()
                .to_vec()
        };
        assert_eq!(found(&mut tree).len(), 4, "any case, in the scrollback too");
        let selected = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<TerminalView>(view)
                .unwrap()
                .selected_text()
                .unwrap_or_default()
        };
        assert_eq!(selected(&mut tree), "NEEDLE", "the newest is current");
        // Up goes to the older ones; Match Case finds none.
        assert!(t.find_step(view, true));
        sync(&mut t, &mut tree, &dir);
        let rows: Vec<i64> = found(&mut tree).iter().map(|f| f.start.line).collect();
        assert!(rows.windows(2).all(|w| w[0] < w[1]), "top to bottom");
        {
            let f = t.groups[0].tabs[0].find.as_ref().unwrap();
            f.shared.borrow_mut().query.case = true;
        }
        sync(&mut t, &mut tree, &dir);
        assert!(found(&mut tree).is_empty());
        // Escape: closed, nothing highlighted.
        {
            let f = t.groups[0].tabs[0].find.as_ref().unwrap();
            f.shared.borrow_mut().requests.push(find::Request::Close);
        }
        sync(&mut t, &mut tree, &dir);
        assert!(t.groups[0].tabs[0].find.is_none());
        assert_eq!(tree.children(pane).len(), 1);
        // ⌘K: the scrollback gone.
        assert!(t.clear(&mut tree, view));
        let v = tree.get_mut_quiet::<TerminalView>(view).unwrap();
        assert_eq!(v.session.history_size(), 0);
        assert!(!v.session.text().contains("line 10"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Polls session `view` until `done` holds of its text (10 s at most).
    fn wait_text(tree: &mut WidgetTree, view: WidgetId, done: impl Fn(&str) -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let v = tree.get_mut_quiet::<TerminalView>(view).unwrap();
            let _ = v.poll();
            if done(&v.session.text()) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        false
    }

    /// S21: the shell marks each prompt after a command with its exit
    /// status (bash here; zsh and fish the same way), ⌘↑ goes back to an
    /// earlier command, and a command line the IDE runs is told apart.
    #[cfg(unix)]
    #[test]
    fn commands_are_marked_with_their_status() {
        let Some(bash) = ["/bin/bash", "/usr/bin/bash"]
            .into_iter()
            .find(|p| Path::new(p).is_file())
        else {
            return;
        };
        let (mut tree, mut t, dir) = in_tree("marks");
        t.set_settings(TerminalSettings {
            shell: bash.into(),
            env: [
                ("HOME", dir.to_path_buf()),
                ("HISTFILE", dir.join("shared_history")),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string_lossy().into_owned()))
            .chain([("PS1".to_string(), "$ ".to_string())])
            .collect(),
            ..Default::default()
        });
        t.set_history_dirs(
            Some(dir.join("terminal-history")),
            Some(dir.join("shell")),
            true,
        );
        fn runs(line: &str) -> Option<crate::profile::RunRequest> {
            line.starts_with("tool ")
                .then(|| crate::profile::RunRequest {
                    kind: "program".into(),
                    name: line.into(),
                    values: Default::default(),
                })
        }
        t.set_ide_commands(vec![("tool", runs)]);
        assert!(t.ide_request("tool build").is_some() && t.ide_request("ls").is_none());
        sync(&mut t, &mut tree, &dir);
        let view = t.groups[0].tabs[0].view;
        let marks = |tree: &mut WidgetTree| {
            let v = tree.get_mut_quiet::<TerminalView>(view).unwrap();
            let _ = v.poll();
            v.session.marks.iter().map(|m| m.exit).collect::<Vec<_>>()
        };
        assert!(wait_text(&mut tree, view, |s| s.contains('$')));
        tree.get_mut_quiet::<TerminalView>(view)
            .unwrap()
            .session
            .write(b"true\r".to_vec());
        assert!(wait_text(&mut tree, view, |s| s.matches('$').count() >= 2));
        tree.get_mut_quiet::<TerminalView>(view)
            .unwrap()
            .session
            .write(b"(exit 3)\r".to_vec());
        assert!(wait_text(&mut tree, view, |s| s.matches('$').count() >= 3));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while marks(&mut tree).len() < 3 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert_eq!(marks(&mut tree), [None, Some(0), Some(3)]);
        let v = tree.get_mut_quiet::<TerminalView>(view).unwrap();
        let rows: Vec<usize> = v.session.mark_rows().iter().map(|m| m.0).collect();
        assert_eq!(rows.len(), 3);
        assert!(rows.windows(2).all(|w| w[0] < w[1]), "{rows:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-861: a local shell's tab keeps its own history file, named in
    /// the saved sessions; a tab closed for good loses it; started again,
    /// the tab gets its file back and ↑ recalls its command; files no
    /// kept session names are pruned. bash, in a scratch home (`HOME`,
    /// `ZDOTDIR`, `HISTFILE`, the XDG folders), the history and scripts in
    /// the test's folder: nothing of the user's is read or written.
    #[cfg(unix)]
    #[test]
    fn each_tab_keeps_its_own_history_file() {
        let Some(bash) = ["/bin/bash", "/usr/bin/bash"]
            .into_iter()
            .find(|p| Path::new(p).is_file())
        else {
            return;
        };
        let settings = |dir: &Path| TerminalSettings {
            shell: bash.into(),
            env: [
                ("HOME", dir.to_path_buf()),
                ("ZDOTDIR", dir.to_path_buf()),
                ("HISTFILE", dir.join("shared_history")),
                ("XDG_DATA_HOME", dir.join("data")),
                ("XDG_CONFIG_HOME", dir.join("config")),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string_lossy().into_owned()))
            .chain([("PS1".to_string(), "$ ".to_string())])
            .collect(),
            ..Default::default()
        };
        let (mut tree, mut t, dir) = in_tree("history");
        let (hist, scripts) = (dir.join("terminal-history"), dir.join("shell"));
        t.set_settings(settings(&dir));
        t.set_history_dirs(Some(hist.clone()), Some(scripts.clone()), true);
        sync(&mut t, &mut tree, &dir);
        t.request_new();
        sync(&mut t, &mut tree, &dir);
        let names: Vec<Option<String>> =
            t.groups[0].tabs.iter().map(|t| t.history.clone()).collect();
        assert_eq!(
            names,
            [Some("history-1-bash".into()), Some("history-2-bash".into())]
        );
        let (first, second) = (t.groups[0].tabs[0].view, t.groups[0].tabs[1].view);
        let file = |n: &str| hist.join(n);
        let holds = |n: &str, text: &str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                if std::fs::read_to_string(file(n)).is_ok_and(|t| t.contains(text)) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            false
        };
        // Each tab's commands in its own file, as they run.
        assert!(wait_text(&mut tree, first, |s| s.contains('$')));
        tree.get_mut_quiet::<TerminalView>(first)
            .unwrap()
            .session
            .write(b"echo oxide-kept\r".to_vec());
        assert!(holds("history-1-bash", "echo oxide-kept"));
        assert!(wait_text(&mut tree, second, |s| s.contains('$')));
        tree.get_mut_quiet::<TerminalView>(second)
            .unwrap()
            .session
            .write(b"echo oxide-closed\r".to_vec());
        assert!(holds("history-2-bash", "echo oxide-closed"));
        // Each shell back at its prompt (its hooks done) before it's hung
        // up on, as after any command: a hang-up mid-hook can skip bash
        // 3.2's save of the shared file.
        let prompts = |n: usize| move |s: &str| s.matches('$').count() >= n;
        assert!(wait_text(&mut tree, first, prompts(2)));
        assert!(wait_text(&mut tree, second, prompts(2)));
        assert!(
            !std::fs::read_to_string(file("history-1-bash"))
                .unwrap()
                .contains("oxide-closed")
        );
        // Kept with the sessions; the second closed for good: its file goes.
        let mut out = Outcome::default();
        t.close_tab(&mut tree, second, &mut out);
        assert!(!file("history-2-bash").exists());
        // Its shell saves to the shared file as it hangs up. Waited for:
        // bash appends there and then truncates the file by rewriting it,
        // so two shells hanging up at the same moment can lose one's line
        // (bash's own race, any terminal's), which a loaded machine makes
        // likely when the other tab goes straight after.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline
            && !std::fs::read_to_string(dir.join("shared_history"))
                .is_ok_and(|t| t.contains("oxide-closed"))
        {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let kept = t.to_json(&mut tree);
        assert_eq!(kept["sessions"][0]["history"], "history-1-bash");
        assert_eq!(kept["sessions"].as_array().unwrap().len(), 1);
        drop(t);
        drop(tree);
        // Next time: a stray file pruned, the tab's own kept and read.
        std::fs::write(file("history-7-bash"), "stray\n").unwrap();
        let (mut tree2, mut t2, _) = in_tree("history-again");
        t2.set_settings(settings(&dir));
        t2.restore(&kept);
        t2.set_history_dirs(Some(hist.clone()), Some(scripts.clone()), true);
        assert!(!file("history-7-bash").exists(), "pruned");
        assert!(file("history-1-bash").exists());
        sync(&mut t2, &mut tree2, &dir);
        assert_eq!(
            t2.groups[0].tabs[0].history.as_deref(),
            Some("history-1-bash")
        );
        let view = t2.groups[0].tabs[0].view;
        assert!(wait_text(&mut tree2, view, |s| s.contains('$')));
        std::thread::sleep(std::time::Duration::from_millis(200));
        // ↑ then Enter: its own last command, not the other tab's (the
        // shared file's last).
        let v = tree2.get_mut_quiet::<TerminalView>(view).unwrap();
        v.session.write(b"\x1b[A".to_vec());
        v.session.write(b"\r".to_vec());
        assert!(
            wait_text(&mut tree2, view, |s| s
                .lines()
                .any(|l| l.trim() == "oxide-kept")),
            "{:?}",
            tree2
                .get_mut_quiet::<TerminalView>(view)
                .unwrap()
                .session
                .text()
        );
        // The shell's own file has every tab's commands (saved as each
        // shell hangs up).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let all = |t: &str| t.contains("oxide-closed") && t.contains("oxide-kept");
        let mut shared = String::new();
        while std::time::Instant::now() < deadline && !all(&shared) {
            std::thread::sleep(std::time::Duration::from_millis(30));
            shared = std::fs::read_to_string(dir.join("shared_history")).unwrap_or_default();
        }
        assert!(all(&shared), "{shared}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-850: a file whose name holds ⌃C and new lines, dropped on a
    /// session, is typed so that it names the file and runs nothing: the
    /// ⌃C would have dropped the line and `touch PWNED` would have run.
    #[cfg(unix)]
    #[test]
    fn a_dropped_name_with_control_characters_runs_nothing() {
        let (mut tree, mut t, dir) = in_tree("drop");
        sync(&mut t, &mut tree, &dir);
        let view = t.groups[0].tabs[0].view;
        let file = dir.join("x\x03\ntouch PWNED\n");
        std::fs::write(&file, "dropped-file-content\n").unwrap();
        assert!(
            wait_text(&mut tree, view, |t| !t.trim().is_empty()),
            "a prompt"
        );
        tree.get_mut_quiet::<TerminalView>(view)
            .unwrap()
            .type_text("cat ");
        let f = tree.frame(view);
        assert!(
            t.drop_path(&mut tree, &file, (f.x + f.w / 2.0, f.y + f.h / 2.0)),
            "{f:?}"
        );
        tree.get_mut_quiet::<TerminalView>(view)
            .unwrap()
            .type_text("\r");
        assert!(
            wait_text(&mut tree, view, |t| t.contains("dropped-file-content")),
            "the name typed names the file: {}",
            tree.get_mut_quiet::<TerminalView>(view)
                .unwrap()
                .session
                .text()
        );
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!dir.join("PWNED").exists(), "nothing in the name ran");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-859: Rename Session… asks under the session's tab, not at the
    /// bar's start. D-858: the hint for a dragged tab tells the screen
    /// reader what it is.
    #[cfg(unix)]
    #[test]
    fn rename_asks_under_the_tab_and_the_drop_hint_is_described() {
        let (mut tree, mut t, dir) = in_tree("rename");
        sync(&mut t, &mut tree, &dir);
        t.request_new();
        sync(&mut t, &mut tree, &dir);
        let views: Vec<WidgetId> = t.groups[0].tabs.iter().map(|t| t.view).collect();
        let at = |t: &Terminal, tree: &mut WidgetTree, v| {
            let mut out = Outcome::default();
            t.ask_rename(tree, v, &mut out);
            out.rename.unwrap().0
        };
        let (first, second) = (at(&t, &mut tree, views[0]), at(&t, &mut tree, views[1]));
        assert!(
            second.x > first.x,
            "under its own tab: {first:?} {second:?}"
        );
        // The drop hint.
        t.show_drop_hint(&mut tree, Some(DropAt::Into(0)), Rect::default());
        let update = tree.accessibility("OxIDE");
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Drop the tab here")),
        );
        t.show_drop_hint(&mut tree, None, Rect::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-852: last time's sessions aren't lost when the first session
    /// of a run is asked for (⌘T, Open in Terminal) rather than shown:
    /// they start first, the one asked for after them and selected; an
    /// agent's command alone keeps them for next time.
    #[cfg(unix)]
    #[test]
    fn saved_sessions_start_ahead_of_one_asked_for() {
        let (_, _, dir) = in_tree("saved-dir");
        let kept = json!({
            "sessions": [
                {"name": "Server", "shell": null, "dir": dir.to_string_lossy()},
                {"name": "Logs", "shell": null, "dir": dir.to_string_lossy()},
            ],
            "selected": 1,
        });
        // ⌘T first.
        let (mut tree, mut t, _) = in_tree("saved-new");
        t.restore(&kept);
        t.request_new();
        sync(&mut t, &mut tree, &dir);
        let titles: Vec<String> = t.groups[0].tabs.iter().map(Tab::title).collect();
        assert_eq!(titles, ["Server", "Logs", "Local (3)"]);
        assert_eq!(t.groups[0].selected, Some(2), "the one asked for shows");
        // An agent's command first, the Terminal not shown: kept, and
        // started when it shows.
        let (mut tree, mut t, _) = in_tree("saved-agent");
        t.restore(&kept);
        t.run_command(3, "true", dir.clone());
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        t.sync_with(
            &mut tree,
            false,
            &dir,
            Some(wake),
            Rect::new(0.0, 0.0, 900.0, 200.0),
        );
        assert_eq!(t.all_tabs().count(), 1, "only the command");
        let again = t.to_json(&mut tree);
        assert_eq!(again["sessions"], kept["sessions"], "kept: {again}");
        assert_eq!(again["selected"], 1);
        sync(&mut t, &mut tree, &dir);
        let titles: Vec<String> = t.all_tabs().map(Tab::title).collect();
        assert!(titles.contains(&"Server".to_string()), "{titles:?}");
        assert!(titles.contains(&"Logs".to_string()), "{titles:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-854: completion only in local shells' sessions: not an SSH
    /// session's (another machine's commands and files) nor an agent's
    /// command's, nor PowerShell's or `cmd`'s.
    #[test]
    fn only_local_shells_complete() {
        let t = Terminal::default();
        use completion::ShellKind;
        assert!(t.completes(&Launch::Default).is_some());
        assert_eq!(
            t.completes(&Launch::Shell("/bin/zsh".into())),
            Some(ShellKind::Posix)
        );
        assert_eq!(
            t.completes(&Launch::Shell("/usr/local/bin/fish".into())),
            Some(ShellKind::Fish)
        );
        assert_eq!(t.completes(&Launch::Shell("pwsh".into())), None);
        assert_eq!(t.completes(&Launch::Ssh("me@host".into())), None);
        let command = Launch::Command {
            tag: 1,
            command: "cat".into(),
        };
        assert_eq!(t.completes(&command), None);
    }

    /// D-854: ⌃Space in an agent's command's session (a program reading
    /// its input, like a remote shell) offers nothing of this machine's.
    #[cfg(unix)]
    #[test]
    fn a_command_session_offers_no_completion() {
        let (mut tree, mut t, dir) = in_tree("no-complete");
        sync(&mut t, &mut tree, &dir);
        t.run_command(7, "cat", dir.clone());
        sync(&mut t, &mut tree, &dir);
        let view = t
            .all_tabs()
            .find(|t| t.tag == Some(7))
            .map(|t| t.view)
            .unwrap();
        tree.set_focus(Some(view));
        {
            let v = tree.get_mut_quiet::<TerminalView>(view).unwrap();
            v.type_text("gi");
            let _ = v.take_input();
        }
        assert!(wait_text(&mut tree, view, |t| t.contains("gi")));
        t.complete(&mut tree, view);
        for _ in 0..4 {
            sync(&mut t, &mut tree, &dir);
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        assert!(!t.completer.is_open(&tree), "no popup");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tabs_are_numbered_by_what_they_run() {
        assert_eq!(tab_title("Local", 1), "Local");
        assert_eq!(tab_title("Local", 2), "Local (2)");
        assert_eq!(tab_title("zsh", 1), "zsh");
    }
}
