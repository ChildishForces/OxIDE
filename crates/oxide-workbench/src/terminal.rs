//! The Terminal tool window (⌥F12, D-129), as IntelliJ's: a session per
//! tab ("Local", "Local (2)", …), each the user's login shell in the
//! project root. Opening the tool window with no session starts one; +
//! (or ⌘T in the terminal) adds a tab; ⌘W in the terminal or a tab's ×
//! closes one; a shell that exits closes its tab. When the last one
//! closes, the tool window hides, and showing it again starts a new one.
//! The ⌄ beside + (D-444) starts another shell installed, an SSH session,
//! or opens the Terminal's settings (the shell new tabs start).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use oxide_render::Rect;
use oxide_terminal::{Session, TerminalOptions, TerminalView};
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{ContextMenu, IconBar, MenuEntry, MenuRow, Panel, TabBar, TabItem};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};

use crate::editors::TabRequest;
use crate::{Anchor, ToolWindow};

/// ⌘T in the terminal: a new session (IntelliJ's Terminal "New Session").
pub const NEW_SESSION: Action = Action::new("terminal.newSession");

/// The header's buttons after the tabs (D-444): + and ⌄.
const NEW_SESSION_BUTTON: usize = 0;
const OPTIONS_BUTTON: usize = 1;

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
}

/// A session's tab: its view, its title's base ("Local", "zsh", a host)
/// and its number among those ("Local (2)"), and whether its session
/// ended with the tab kept open (D-453).
struct Tab {
    view: WidgetId,
    base: String,
    n: usize,
    ended: bool,
    /// An agent's command's tab (D-692): its tag.
    tag: Option<u64>,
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
            view: TerminalOptions::default(),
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

impl Tab {
    fn title(&self) -> String {
        tab_title(&self.base, self.n)
    }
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

/// What `sync` asks of the workbench.
#[derive(Default)]
pub struct Outcome {
    /// Hide the tool window (its last session closed).
    pub hide: bool,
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
}

#[derive(Default)]
pub struct Terminal {
    /// The tab bar and the deck of sessions, once built.
    ids: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    requests: Rc<RefCell<Vec<TabRequest>>>,
    /// The + and ⌄ buttons, once built.
    buttons: Rc<Cell<Option<WidgetId>>>,
    /// The header button clicked since the last `sync`.
    clicked: Rc<Cell<Option<usize>>>,
    /// The ⌄ menu while it's open.
    menu: Option<OpenMenu>,
    /// Each tab's session.
    sessions: Vec<Tab>,
    /// Which tabs show a spinner (a command running in them, D-131).
    shown_busy: Vec<bool>,
    /// When the shells were last asked whether they run a command.
    busy_checked: Option<std::time::Instant>,
    selected: Option<usize>,
    /// The tool window was shown last time (to start a session on showing).
    was_shown: bool,
    /// Asked for (⌘T, a click on +, the ⌄ menu).
    new_requested: Option<Launch>,
    /// The Terminal settings (D-453), and whether open sessions have
    /// their view's options yet.
    settings: TerminalSettings,
    settings_applied: bool,
    /// The tabs' titles as last shown (programs' titles change them).
    shown_titles: Vec<String>,
    /// The next new session's folder (Open in Terminal, D-244).
    new_in: Option<std::path::PathBuf>,
    /// Opens files (the terminal's file links), once the tool window's
    /// content is built.
    handle: Rc<RefCell<Option<crate::WorkbenchHandle>>>,
    /// Agents' commands waiting to start (D-692): tag, command, folder.
    commands: Vec<(u64, String, std::path::PathBuf)>,
    /// The MCP banner (D-693): its row and text once built, its buttons'
    /// clicks, and the client it's about.
    banner: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    banner_clicks: Rc<RefCell<Vec<u8>>>,
    banner_for: Option<usize>,
}

impl Terminal {
    /// The Terminal tool window (bottom, ⌥F12).
    pub fn tool_window(&self) -> ToolWindow {
        let (ids, requests) = (self.ids.clone(), self.requests.clone());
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
                let (sel, close, moved) = (requests.clone(), requests.clone(), requests.clone());
                let bar = tree.add_child(
                    row,
                    TabBar::new()
                        .inline()
                        .small()
                        // Grey with the focus in a session (D-146, D-451).
                        .stays_grey()
                        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                        .on_reorder(move |_, a, b| {
                            moved.borrow_mut().push(TabRequest::Reorder(a, b))
                        }),
                );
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
                        width: oxide_ui::kit::taffy::Dimension::percent(1.0),
                        height: oxide_ui::kit::taffy::Dimension::auto(),
                    },
                    ..Default::default()
                }));
                tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::Dimension::percent(1.0),
                            height: oxide_ui::kit::taffy::Dimension::length(1.0),
                        },
                        ..Default::default()
                    })
                    .background(oxide_ui::theme::SHELL),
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
                    .background(oxide_ui::theme::BANNER),
                );
                let label = tree.add_child(
                    row,
                    oxide_ui::kit::widgets::Label::new("")
                        .elide()
                        .color(oxide_ui::theme::UI_TEXT),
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
                let deck = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        min_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                if let Some(bar) = bar_for_content.get() {
                    ids.set(Some((bar, deck)));
                }
                column
            }),
        }
    }

    /// Is `id` in a session (the focus is in the terminal)?
    pub fn contains(&self, tree: &WidgetTree, id: WidgetId) -> bool {
        self.ids
            .get()
            .is_some_and(|(_, deck)| tree.is_descendant_or_self(id, deck))
    }

    /// A new session in `dir` on the next `sync` (Open in Terminal,
    /// D-244).
    pub fn request_new_in(&mut self, dir: std::path::PathBuf) {
        self.new_requested = Some(Launch::Default);
        self.new_in = Some(dir);
    }

    /// The Terminal settings (D-453): new sessions use them, open ones
    /// take their view's options on the next `sync`.
    pub fn set_settings(&mut self, settings: TerminalSettings) {
        if settings != self.settings {
            self.settings = settings;
            self.settings_applied = false;
        }
    }

    /// Where a new "Local" session starts: Open in Terminal's folder,
    /// else the setting's (in the project if relative; if it's there),
    /// else the project's folder.
    fn start_dir(
        &self,
        root: &std::path::Path,
        asked: Option<std::path::PathBuf>,
    ) -> std::path::PathBuf {
        if let Some(dir) = asked {
            return dir;
        }
        let set = self.settings.start_dir.trim();
        if !set.is_empty() {
            let p = std::path::Path::new(set);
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
    pub fn run_command(&mut self, tag: u64, command: &str, dir: std::path::PathBuf) {
        self.commands.push((tag, command.to_string(), dir));
    }

    /// A command's tab (D-692): whether it has ended, its exit code and
    /// what it printed. `None`: no such tab (closed, or not started yet).
    pub fn command_state(
        &self,
        tree: &mut WidgetTree,
        tag: u64,
    ) -> Option<(bool, Option<i32>, String)> {
        let tab = self.sessions.iter().find(|t| t.tag == Some(tag))?;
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
        self.sessions
            .iter()
            .filter_map(|t| {
                let v = tree.get_mut_quiet::<TerminalView>(t.view)?;
                (!t.ended && v.session.busy()).then(|| v.session.title.trim().to_string())
            })
            .filter(|t| !t.is_empty())
            .collect()
    }

    /// Whether a command is still waiting to start (D-692).
    pub fn command_pending(&self, tag: u64) -> bool {
        self.commands.iter().any(|(t, ..)| *t == tag)
    }

    /// ⌘T: a new session on the next `sync`.
    pub fn request_new(&mut self) {
        self.new_requested = Some(Launch::Default);
    }

    /// New SSH Session…'s host given (`user@host`, D-444): a session
    /// running `ssh` to it on the next `sync`.
    pub fn request_ssh(&mut self, target: &str) {
        let target = target.trim();
        if !target.is_empty() {
            self.new_requested = Some(Launch::Ssh(target.to_string()));
        }
    }

    /// ⌘W in the terminal: close the shown session.
    pub fn close_current(&mut self) {
        if let Some(i) = self.selected {
            self.requests.borrow_mut().push(TabRequest::Close(i));
        }
    }

    /// Each frame and wake: start a session when the tool window opens
    /// empty, handle tab clicks, take the shells' output (repainting only
    /// the rows that changed), and close the tabs of shells that exited.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        shown: bool,
        cwd: &std::path::Path,
        waker: Option<&Waker>,
    ) -> Outcome {
        let mut out = Outcome::default();
        let Some((bar, deck)) = self.ids.get() else {
            return out;
        };
        let opened = shown && !self.was_shown;
        self.was_shown = shown;
        match self.clicked.take() {
            Some(NEW_SESSION_BUTTON) => self.new_requested = Some(Launch::Default),
            Some(OPTIONS_BUTTON) => self.show_menu(tree),
            _ => {}
        }
        self.menu_chosen(tree, &mut out);
        if opened
            && self.sessions.is_empty()
            && self.new_requested.is_none()
            && self.commands.is_empty()
        {
            self.new_requested = Some(Launch::Default);
        }
        let mut launches: Vec<(Launch, Option<std::path::PathBuf>)> = Vec::new();
        if waker.is_some() {
            if let Some(l) = self.new_requested.take() {
                launches.push((l, self.new_in.take()));
            }
            for (tag, command, dir) in self.commands.drain(..) {
                launches.push((Launch::Command { tag, command }, Some(dir)));
            }
        }
        for (launch, asked) in launches {
            let Some(w) = waker else { break };
            let w = w.clone();
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || w.wake());
            let dir = self.start_dir(cwd, asked);
            let dir = dir.as_path();
            let env = &self.settings.env;
            let name = self.settings.tab_name.trim();
            let (base, spawned) = match &launch {
                Launch::Default => (
                    if name.is_empty() { "Local" } else { name }.to_string(),
                    Session::spawn_shell(dir, Some(&self.settings.shell), env, wake),
                ),
                Launch::Shell(path) => (
                    oxide_terminal::shell_name(path),
                    Session::spawn_shell(dir, Some(path), env, wake),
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
            let tag = match &launch {
                Launch::Command { tag, .. } => Some(*tag),
                _ => None,
            };
            match spawned {
                Ok(s) => {
                    // File links open in the editor (1-based positions).
                    let h = self.handle.borrow().clone();
                    let view = TerminalView::new(s).on_open_file(move |path, at| {
                        if let Some(h) = &h {
                            match at {
                                Some((l, c)) => {
                                    h.open_at(path, (l.saturating_sub(1), c.saturating_sub(1)))
                                }
                                None => h.open(path),
                            }
                        }
                    });
                    let mut view = view;
                    view.set_options(&self.settings.view);
                    let view = tree.add_child(deck, view);
                    let n = (1..)
                        .find(|n| self.sessions.iter().all(|t| t.base != base || t.n != *n))
                        .unwrap_or(1);
                    self.sessions.push(Tab {
                        view,
                        base,
                        n,
                        ended: false,
                        tag,
                    });
                    // An agent's command doesn't take the keys from you.
                    let focus = tree.focused();
                    self.select(tree, bar, self.sessions.len() - 1);
                    if tag.is_some() {
                        tree.set_focus(focus);
                    }
                    self.refresh(tree, bar);
                }
                Err(e) => out.notice = Some(format!("Can't start a terminal: {e}")),
            }
        }
        let requests: Vec<TabRequest> = self.requests.borrow_mut().drain(..).collect();
        let mut closing: Vec<usize> = Vec::new();
        for r in requests {
            match r {
                TabRequest::Select(i) => self.select(tree, bar, i),
                TabRequest::Close(i) => closing.push(i),
                TabRequest::Reorder(from, to) => {
                    self.selected =
                        crate::editors::move_tab(&mut self.sessions, self.selected, from, to);
                    self.refresh(tree, bar);
                }
                TabRequest::Menu(..) | TabRequest::CloseAll | TabRequest::Drag(_) => {}
            }
        }
        // Settings changed: every open session's look and behaviour.
        if !self.settings_applied {
            self.settings_applied = true;
            for tab in &self.sessions {
                if let Some(v) = tree.get_mut_quiet::<TerminalView>(tab.view)
                    && v.set_options(&self.settings.view)
                {
                    let f = tree.frame(tab.view);
                    tree.invalidate(f);
                }
            }
        }
        // Output, the bell, Escape to the editor, and shells that exited.
        let mut output = opened;
        let mut ended = false;
        for i in 0..self.sessions.len() {
            let view = self.sessions[i].view;
            let Some(v) = tree.get_mut_quiet::<TerminalView>(view) else {
                continue;
            };
            let rects = v.poll();
            output |= !rects.is_empty() || v.session.exited;
            out.bell |= v.session.take_bell() && self.settings.bell;
            out.focus_editor |= v.take_leave();
            if v.session.exited && !self.sessions[i].ended {
                // An agent's command's tab stays, for its output (D-692).
                if self.settings.close_on_exit && self.sessions[i].tag.is_none() {
                    closing.push(i);
                } else {
                    // Kept open, saying so (⌘W or its × closes it).
                    let code = v
                        .session
                        .exit_code
                        .map_or(String::new(), |c| format!(" with exit code {c}"));
                    v.session
                        .print(&format!("\r\n\r\n[Process completed{code}]\r\n"));
                    self.sessions[i].ended = true;
                    ended = true;
                }
            }
            for r in rects {
                tree.invalidate(r);
            }
        }
        if ended {
            self.refresh(tree, bar);
        }
        // A command started or finished: spinners on or off. Checked when
        // a shell says something, and at most every 250 ms otherwise (a
        // command that prints nothing as it starts), not on every frame:
        // it asks the system about each shell's processes (D-367).
        let now = std::time::Instant::now();
        let due = self
            .busy_checked
            .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_millis(250));
        if (output || due || self.sessions.len() != self.shown_busy.len())
            && !self.sessions.is_empty()
        {
            self.busy_checked = Some(now);
            if self.busy(tree) != self.shown_busy || self.titles(tree) != self.shown_titles {
                self.refresh(tree, bar);
                out.programs_changed = true;
            }
        }
        closing.sort_unstable();
        closing.dedup();
        for i in closing.into_iter().rev() {
            if i >= self.sessions.len() {
                continue;
            }
            let tab = self.sessions.remove(i);
            tree.remove(tab.view);
            let next = match self.selected {
                Some(s) if s > i => Some(s - 1),
                Some(s) if s == i => {
                    (!self.sessions.is_empty()).then(|| i.min(self.sessions.len() - 1))
                }
                s => s,
            };
            self.selected = None;
            self.refresh(tree, bar);
            match next {
                Some(n) => self.select(tree, bar, n),
                None => out.hide = true,
            }
        }
        out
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
            MenuChoice::Shell(path) => self.new_requested = Some(Launch::Shell(path)),
            MenuChoice::Ssh => out.ssh = self.options_rect(tree),
            MenuChoice::Settings => out.settings = true,
        }
    }

    fn select(&mut self, tree: &mut WidgetTree, bar: WidgetId, i: usize) {
        if i >= self.sessions.len() {
            return;
        }
        for (j, t) in self.sessions.iter().enumerate() {
            tree.set_hidden(t.view, j != i);
        }
        self.selected = Some(i);
        if let Some(b) = tree.get_mut_quiet::<TabBar>(bar) {
            for r in b.set_selected(Some(i)) {
                tree.invalidate(r);
            }
        }
        tree.set_focus(Some(self.sessions[i].view));
    }

    /// Which sessions run a command (their tabs' spinners).
    fn busy(&self, tree: &mut WidgetTree) -> Vec<bool> {
        self.sessions
            .iter()
            .map(|t| {
                tree.get_mut_quiet::<TerminalView>(t.view)
                    .is_some_and(|t| t.session.busy())
            })
            .collect()
    }

    /// Each tab's title: the program's while the setting says so (while a
    /// command runs, or always), else its own ("Local (2)").
    fn titles(&self, tree: &mut WidgetTree) -> Vec<String> {
        self.sessions
            .iter()
            .map(|t| {
                let program = tree.get_mut_quiet::<TerminalView>(t.view).and_then(|v| {
                    let title = v.session.title.trim();
                    let shown = match self.settings.title {
                        TitleMode::Never => false,
                        TitleMode::Running => !t.ended && v.session.busy(),
                        TitleMode::Always => true,
                    };
                    (shown && !title.is_empty()).then(|| title.to_string())
                });
                program.unwrap_or_else(|| t.title())
            })
            .collect()
    }

    fn refresh(&mut self, tree: &mut WidgetTree, bar: WidgetId) {
        let busy = self.busy(tree);
        let titles = self.titles(tree);
        let items: Vec<TabItem> = titles
            .iter()
            .zip(&busy)
            .map(|(title, working)| TabItem {
                title: title.clone(),
                working: *working,
                ..Default::default()
            })
            .collect();
        self.shown_busy = busy;
        self.shown_titles = titles;
        // Through `get_mut`: it's re-measured (as wide as its tabs).
        if let Some(b) = tree.get_mut::<TabBar>(bar) {
            b.set_tabs(items, self.selected);
        }
        tree.set_needs_layout();
    }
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

    #[test]
    fn tabs_are_numbered_by_what_they_run() {
        assert_eq!(tab_title("Local", 1), "Local");
        assert_eq!(tab_title("Local", 2), "Local (2)");
        assert_eq!(tab_title("zsh", 1), "zsh");
    }
}
