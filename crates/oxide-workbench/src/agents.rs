//! Coding agents (ADR 0014, D-260): an **Agents** tool window on the right
//! listing the agents contributed (whether each can start) and the
//! project's sessions; a session opens as a chat tab in the editor area,
//! JetBrains Air's way: a transcript (the agent's messages as Markdown,
//! its thinking, tool calls with their status and diffs, permission
//! requests to answer, its plan) over a composer (Enter sends, ⇧Enter a
//! new line; the agent's mode and model under it; Stop while it works).
//!
//! The agents speak ACP (`oxide-acp`), one process per agent shared by
//! its sessions, started when first needed. Sessions are remembered per
//! project in OxIDE's data folder (never the project's), and loaded again
//! from the agent (`session/load`) when reopened.
//!
//! Reading and writing files, Review and Undo need the workbench (open
//! editors, Local History): they come out of [`Agents::poll`] as
//! [`Effect`]s, answered with [`Agents::answer`].

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_acp::{
    AcpClient, AcpEvent, AgentCommand, ConfigOption, Modes, PermissionOption, PlanEntry, RequestId,
    SessionUpdate, ToolCall, ToolContent,
};
use oxide_editor::EditorView;
use oxide_render::{Color, Icon, Rect};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Button, DocPopup, IconBar, Label, Panel, PopUpButton, ScrollView, scroll_view,
};
use oxide_ui::kit::{AccessCx, Action, DrawCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};
use serde_json::{Value, json};

use crate::{Anchor, ToolWindow};

/// An agent a crate contributes (Claude Code from `oxide-agent-claude`).
pub struct AgentContribution {
    /// Its id in remembered sessions (`claude`).
    pub id: &'static str,
    pub name: String,
    pub icon: Option<Icon>,
    /// How to start it, or why it can't be (not installed).
    pub command: Result<AgentCommand, String>,
    /// On until turned off in Settings ▸ Tools ▸ AI Agents (D-261).
    pub default_enabled: bool,
}

/// Something attached to a prompt (D-261): a file, or lines of one.
#[derive(Clone, Debug, PartialEq)]
pub enum Attachment {
    File(PathBuf),
    /// `lines` 1-based, inclusive.
    Selection {
        path: PathBuf,
        lines: (usize, usize),
        text: String,
    },
}

impl Attachment {
    /// Its chip's text: `main.rs`, `main.rs:3-9`.
    pub fn label(&self) -> String {
        let name = |p: &Path| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        match self {
            Attachment::File(p) => name(p),
            Attachment::Selection { path, lines, .. } if lines.0 == lines.1 => {
                format!("{}:{}", name(path), lines.0)
            }
            Attachment::Selection { path, lines, .. } => {
                format!("{}:{}-{}", name(path), lines.0, lines.1)
            }
        }
    }

    /// As a prompt's content block: a link to a file; a selection's text
    /// embedded if the agent takes that, else quoted in a text block.
    pub fn block(&self, embedded: bool) -> Value {
        match self {
            Attachment::File(p) => oxide_acp::file_link(p),
            Attachment::Selection { path, lines, text } if embedded => {
                oxide_acp::embedded_text(path, &format!("L{}-L{}", lines.0, lines.1), text)
            }
            Attachment::Selection { path, lines, text } => json!({
                "type": "text",
                "text": format!("From {} lines {}-{}:\n```\n{text}\n```", path.display(), lines.0, lines.1),
            }),
        }
    }
}

/// Searches `PATH`, then Homebrew's and nvm's folders (the newest Node
/// first) for `name`: an app opened from the Finder lacks the shell's
/// `PATH` (D-260).
pub fn find_program(name: &str) -> Option<PathBuf> {
    find_program_in(&program_dirs(), name)
}

/// `name` in the first of `dirs` that has it.
pub fn find_program_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// Where programs are looked for (see [`find_program`]).
pub fn program_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        let home = Path::new(&home);
        dirs.push(home.join(".local/bin"));
        let nvm = home.join(".nvm/versions/node");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(&nvm)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("bin"))
            .collect();
        versions.sort();
        dirs.extend(versions.into_iter().rev());
    }
    dirs
}

/// `program` with `args`, its folder first on the `PATH` it gets (so a
/// Node program finds `node`).
pub fn command_at(program: &Path, args: &[&str]) -> AgentCommand {
    let mut path: Vec<PathBuf> = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    if let Some(rest) = std::env::var_os("PATH") {
        path.extend(std::env::split_paths(&rest));
    }
    let path = std::env::join_paths(path)
        .map_or_else(|_| String::new(), |p| p.to_string_lossy().into_owned());
    AgentCommand {
        program: program.display().to_string(),
        args: args.iter().map(|a| a.to_string()).collect(),
        env: vec![("PATH".to_string(), path)],
    }
}

/// An installed `program` if `dirs` have one, else an ACP agent from npm
/// run with `npx -y` (or why it can't be): how most agents are started.
pub fn installed_or_npx(
    dirs: &[PathBuf],
    program: &str,
    args: &[&str],
    package: &str,
    npx_args: &[&str],
) -> Result<AgentCommand, String> {
    if let Some(bin) = find_program_in(dirs, program) {
        return Ok(command_at(&bin, args));
    }
    let npx = find_program_in(dirs, "npx").ok_or("needs Node.js (npx) to run it")?;
    let mut all = vec!["-y", package];
    all.extend_from_slice(npx_args);
    Ok(command_at(&npx, &all))
}

/// A user's own agent from Settings (D-261): its command split into the
/// program and its arguments (double quotes group words).
pub fn custom_command(command: &str) -> Result<AgentCommand, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for ch in command.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    let Some((program, args)) = words.split_first() else {
        return Err("set its command in Settings ▸ Tools ▸ AI Agents".into());
    };
    let path = if program.contains('/') {
        PathBuf::from(program)
    } else {
        find_program(program).ok_or_else(|| format!("{program} not found"))?
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Ok(command_at(&path, &args))
}

/// New Agent Session: a chat with the first agent that can start.
pub const NEW_SESSION: Action = Action::new("agents.newSession");

/// Add to Agent Chat: the editor's selection (else its file) on the last
/// chat's prompt (D-261).
pub const ADD_TO_CHAT: Action = Action::new("agents.addToChat");

/// `toolwindow.agents`: show or hide the Agents window.
pub fn action() -> Action {
    Action(format!("toolwindow.{}", "agents").into())
}

/// A remembered session.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// The agent's own id for it (empty until the agent gives one).
    pub id: String,
    /// Which agent (its contribution's id).
    pub agent: String,
    /// Its first prompt, as Air names sessions.
    pub title: String,
    /// Seconds since the epoch.
    pub created: u64,
    pub updated: u64,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Sessions to and from JSON (`agents.json` in the project's state
/// folder).
pub fn records_to_json(records: &[Record]) -> Value {
    Value::Array(
        records
            .iter()
            .filter(|r| !r.id.is_empty())
            .map(|r| {
                json!({
                    "id": r.id, "agent": r.agent, "title": r.title,
                    "created": r.created, "updated": r.updated,
                })
            })
            .collect(),
    )
}

pub fn records_from_json(v: &Value) -> Vec<Record> {
    v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|r| {
                Some(Record {
                    id: r["id"].as_str()?.to_string(),
                    agent: r["agent"].as_str()?.to_string(),
                    title: r["title"].as_str().unwrap_or("").to_string(),
                    created: r["created"].as_u64().unwrap_or(0),
                    updated: r["updated"].as_u64().unwrap_or(0),
                })
            })
            .collect()
    })
}

/// A session's title from its first prompt: its first line, cut to 60
/// characters.
pub fn title_of(prompt: &str) -> String {
    let line = prompt
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let mut t: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        t.push('…');
    }
    if t.is_empty() {
        "New Session".into()
    } else {
        t
    }
}

/// What the workbench does for the agents.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Show a chat's tab (`title`) in the editor area, or select it.
    ShowTab {
        container: WidgetId,
        title: String,
        icon: Option<Icon>,
    },
    /// A chat's tab is titled anew (its session's title came).
    Retitle { container: WidgetId, title: String },
    /// Read a file for an agent (an open editor's text first), lines from
    /// `line` (1-based), at most `limit`; answer with its text.
    Read {
        agent: usize,
        id: Value,
        path: PathBuf,
        line: Option<u32>,
        limit: Option<u32>,
    },
    /// Write a file for an agent: into its editor if open, else to disk,
    /// Local History keeping what it was; answer when done. `chat` keeps
    /// the edit for Review and Undo.
    Write {
        agent: usize,
        id: Value,
        chat: Option<usize>,
        path: PathBuf,
        content: String,
    },
    /// Show what a file was before the agent's edits (`steps`, see
    /// [`revert`]) against now.
    Review { path: PathBuf, steps: Vec<Step> },
    /// Undo the agent's edits to a file (a file it made goes).
    Undo { path: PathBuf, steps: Vec<Step> },
    /// The Add menu for a chat's prompt (D-261), at a point (window px).
    AttachMenu { chat: usize, at: (f32, f32) },
    /// The files a session changed, to review together (D-261).
    ReviewAll(Vec<(PathBuf, Vec<Step>)>),
    /// Settings ▸ Tools ▸ AI Agents (the panel's Settings).
    OpenSettings,
    /// New Session's ▾ (D-262): the agents that are on, each with why it
    /// can't start if it can't (index, name, why not), at a point.
    AgentMenu {
        agents: Vec<(usize, String, Option<String>)>,
        at: (f32, f32),
    },
    /// A chat's changes' ▾ (Review Code, Undo All), at a point.
    ChangesMenu { chat: usize, at: (f32, f32) },
    /// Close a chat's tab (its session deleted).
    CloseTab(WidgetId),
    /// A session's menu in the Agents window (D-261): its id and title.
    SessionMenu {
        id: String,
        title: String,
        at: (f32, f32),
    },
    /// A line for the status bar.
    Notice(String),
}

/// An edit an agent made (D-261): the text it replaced (`None`: it made
/// the file) and what it put there. Agents report the whole file or only
/// the part changed (Claude Code's Edit tool sends just the strings it
/// swapped), so both are undone the same way: see [`revert`].
pub type Step = (Option<String>, String);

/// `text` (a file's now; `None`: there's none) with the agent's `steps`
/// undone, the last first: a step whose text is the whole file gives back
/// what it replaced; one that's part of it, found once, is swapped back.
/// `Ok(None)`: the agent made the file (it should go). An error if the
/// file changed since so the edit can't be found.
pub fn revert(text: Option<&str>, steps: &[Step]) -> Result<Option<String>, String> {
    let mut cur = text.map(str::to_string);
    for (old, new) in steps.iter().rev() {
        let Some(t) = cur.as_deref() else {
            return Err("the file is gone".into());
        };
        cur = if t == new {
            old.clone()
        } else if let Some(o) = old
            && !new.is_empty()
            && t.matches(new.as_str()).count() == 1
        {
            Some(t.replacen(new.as_str(), o, 1))
        } else {
            return Err("it has changed since the agent's edit".into());
        };
    }
    Ok(cur)
}

/// A file a session changed (D-261), and its edits in order.
#[derive(Clone, Debug)]
struct Change {
    path: PathBuf,
    steps: Vec<Step>,
}

/// A click in a chat.
#[derive(Clone, Debug, PartialEq)]
enum ChatClick {
    Send,
    Stop,
    /// A permission request answered: its item, the option and its name.
    Permission(usize, String, String),
    /// A diff's file and its edit.
    Review(PathBuf, Step),
    Undo(PathBuf, Step),
    Mode(usize),
    Model(usize),
    /// The Add button.
    Attach,
    RemoveChip(usize),
    RemoveQueued(usize),
    /// A slash command chosen (its name).
    Complete(String),
    ReviewAll,
    UndoAll,
    /// The changes' ▾.
    ChangesMenu,
}

/// What's in a transcript, with the widget showing it.
enum Item {
    User,
    Agent {
        widget: WidgetId,
        text: String,
    },
    Thought {
        widget: WidgetId,
        text: String,
    },
    Tool {
        card: WidgetId,
        call: ToolCall,
    },
    Permission {
        card: WidgetId,
        id: Value,
        answered: Option<String>,
    },
    Plan(WidgetId),
    Note,
}

impl Item {
    /// A note's item (its widget stays in the transcript).
    fn noted(_widget: WidgetId) -> Self {
        Item::Note
    }
}

/// An open session.
struct Chat {
    record: Record,
    agent: usize,
    session: Option<String>,
    /// `session/new` or `session/load` under way.
    opening: Option<RequestId>,
    /// The turn under way.
    turn: Option<RequestId>,
    /// Prompts waiting: typed before the session was ready, or while the
    /// agent works (D-261: Air's queue), with their attachments.
    queued: Vec<(String, Vec<Attachment>)>,
    /// What the next prompt carries.
    attachments: Vec<Attachment>,
    /// The agent's slash commands: (name, description).
    commands: Vec<(String, String)>,
    /// The files this session changed.
    changes: Vec<Change>,
    /// Context used: (tokens used, the context's size).
    usage: Option<(u64, u64)>,
    /// "2 files changed  +14 −3", kept with `changes`.
    changes_text: String,
    queue_box: WidgetId,
    chips: WidgetId,
    hints: WidgetId,
    usage_label: WidgetId,
    add: WidgetId,
    header: WidgetId,
    branch_label: WidgetId,
    review: WidgetId,
    changes_menu: WidgetId,
    scroll: WidgetId,
    /// Above and below the composer while the chat is empty (centring it).
    spaces: [WidgetId; 2],
    context_row: WidgetId,
    dock: WidgetId,
    composer_box: WidgetId,
    agent_row: WidgetId,
    stop: WidgetId,
    /// Shown as empty (the composer centred) and with the field focused.
    shown_layout: Option<(bool, bool)>,
    shown_branch: Option<String>,
    /// What the queue, chips, hints and changes show (each rebuilt when
    /// it changes).
    shown_extra: Extras,
    /// Replaying a loaded session: its messages are history.
    loading: bool,
    container: WidgetId,
    doc: WidgetId,
    composer: WidgetId,
    send: WidgetId,
    mode: WidgetId,
    model: WidgetId,
    status: WidgetId,
    items: Vec<Item>,
    modes: Option<Modes>,
    config: Vec<ConfigOption>,
    clicks: Rc<RefCell<Vec<ChatClick>>>,
    /// Mode and model shown (to set the pickers only when they change).
    shown: (Vec<String>, usize, Vec<String>, usize),
    /// The tab's title as last given.
    tab_title: String,
}

/// What a chat's queue, chips, slash hints and changes bar show.
type Extras = (Vec<String>, Vec<String>, Vec<(String, String)>, String);

/// A running agent.
struct Runtime {
    client: AcpClient,
    ready: bool,
    load_session: bool,
    embedded_context: bool,
    delete_session: bool,
    /// Why it stopped, once it has.
    ended: Option<String>,
}

/// Clicks in the Agents window.
#[derive(Clone, Debug, PartialEq)]
enum PanelClick {
    New(usize),
    Open(usize),
    /// A session row's menu, where.
    Menu((f32, f32)),
    Configure,
    /// New Session's ▾.
    AgentMenu,
}

#[derive(Default)]
pub struct Agents {
    root: PathBuf,
    agents: Vec<AgentContribution>,
    runtimes: Vec<Option<Runtime>>,
    records: Vec<Record>,
    store: Option<PathBuf>,
    chats: Vec<Chat>,
    /// The window's agents column and sessions list, once built.
    panel: Rc<RefCell<Option<(WidgetId, WidgetId)>>>,
    panel_clicks: Rc<RefCell<Vec<PanelClick>>>,
    /// The panel shows what's current.
    panel_dirty: bool,
    /// Which agents are on (Settings ▸ Tools ▸ AI Agents, D-261).
    enabled: Vec<bool>,
    /// The chat last shown or typed in (where Add to Agent Chat goes).
    last_chat: Option<WidgetId>,
    /// The project's Git branch (chats' headers).
    branch: Option<String>,
    /// New Session's button in the panel (its icon follows the default
    /// agent's).
    new_button: Rc<RefCell<Option<WidgetId>>>,
}

/// The settings key turning an agent on (`agents.<id>.enabled`).
pub fn enabled_key(id: &str) -> String {
    format!("agents.{id}.enabled")
}

/// The agents' page in Settings.
pub const SETTINGS_PAGE: &str = "Tools/AI Agents";

/// The custom agent's id (Settings ▸ Tools ▸ AI Agents: its name and
/// command).
pub const CUSTOM: &str = "custom";

/// The ACP client's name for itself.
const CLIENT: (&str, &str) = ("OxIDE", "0.0.0");

impl Agents {
    /// The project's agents and its remembered sessions (`store`: the
    /// sessions' file in the project's state folder; `None` keeps them in
    /// memory only, as in tests).
    pub fn new(root: PathBuf, agents: Vec<AgentContribution>, store: Option<PathBuf>) -> Self {
        let records = store
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| records_from_json(&v))
            .unwrap_or_default();
        let n = agents.len();
        let enabled = agents.iter().map(|a| a.default_enabled).collect();
        Self {
            root,
            agents,
            enabled,
            runtimes: (0..n).map(|_| None).collect(),
            records,
            store,
            panel_dirty: true,
            ..Default::default()
        }
    }

    /// The same window with these agents and that session file (its
    /// panel's widgets kept).
    pub fn with_agents(self, agents: Vec<AgentContribution>, store: Option<PathBuf>) -> Self {
        let mut next = Self::new(self.root.clone(), agents, store);
        next.panel = self.panel;
        next.panel_clicks = self.panel_clicks;
        next.new_button = self.new_button;
        next
    }

    /// New Session with the first agent that can start, on the next poll.
    pub fn request_new_session(&mut self) {
        if let Some(a) = self.default_agent() {
            self.panel_clicks.borrow_mut().push(PanelClick::New(a));
        }
    }

    /// The project's Git branch, for the chats' headers.
    pub fn set_branch(&mut self, branch: Option<String>) {
        self.branch = branch;
    }

    /// Each chat's tab and whether its agent is working (its spinner).
    pub fn tab_states(&self) -> Vec<(WidgetId, bool)> {
        self.chats
            .iter()
            .map(|c| (c.container, c.turn.is_some() || c.opening.is_some()))
            .collect()
    }

    /// A chat's changes reviewed or undone (its ▾ menu's rows).
    pub fn changes_action(&mut self, chat: usize, undo: bool) {
        if let Some(c) = self.chats.get(chat) {
            c.clicks.borrow_mut().push(if undo {
                ChatClick::UndoAll
            } else {
                ChatClick::ReviewAll
            });
        }
    }

    /// New Session's agent: the last session's, if it's on and can start,
    /// else the first that can.
    fn default_agent(&self) -> Option<usize> {
        let last = self.sorted_records().first().and_then(|r| {
            (0..self.agents.len()).find(|&i| {
                self.agents[i].id == r.agent && self.enabled[i] && self.agents[i].command.is_ok()
            })
        });
        last.or_else(|| self.first_ready())
    }

    /// The first agent that's on and can start.
    fn first_ready(&self) -> Option<usize> {
        (0..self.agents.len()).find(|&i| self.enabled[i] && self.agents[i].command.is_ok())
    }

    /// Whether any agent is on (the window shows only then).
    pub fn has_agents(&self) -> bool {
        self.enabled.iter().any(|&e| e)
    }

    /// The agents contributed (for their settings).
    pub fn contributions(&self) -> &[AgentContribution] {
        &self.agents
    }

    /// Which agents are on (`on(id)`, from Settings, D-261).
    pub fn set_enabled(&mut self, on: impl Fn(&str) -> bool) {
        for i in 0..self.agents.len() {
            let e = on(self.agents[i].id);
            if e != self.enabled[i] {
                self.enabled[i] = e;
                self.panel_dirty = true;
            }
        }
    }

    /// An agent's name and command anew (the custom agent's, from
    /// Settings); its process, if running, ends (the next prompt starts it
    /// again).
    pub fn set_command(&mut self, id: &str, name: &str, command: Result<AgentCommand, String>) {
        let Some(i) = self.agents.iter().position(|a| a.id == id) else {
            return;
        };
        let a = &mut self.agents[i];
        if a.name == name && a.command == command {
            return;
        }
        a.name = name.to_string();
        a.command = command;
        if let Some(rt) = self.runtimes[i].take() {
            rt.client.shutdown();
        }
        for c in self.chats.iter_mut().filter(|c| c.agent == i) {
            c.session = None;
            c.opening = None;
            c.turn = None;
            c.loading = !c.record.id.is_empty();
        }
        self.panel_dirty = true;
    }

    /// Attach something to the chat last used (else a new one): Add to
    /// Agent Chat (D-261).
    pub fn add_to_chat(&mut self, tree: &mut WidgetTree, a: Attachment) -> Vec<Effect> {
        let at = self
            .last_chat
            .and_then(|w| self.chats.iter().position(|c| c.container == w))
            .or_else(|| self.chats.len().checked_sub(1));
        let (i, out) = match at {
            Some(i) => (i, vec![self.show_effect(i)]),
            None => {
                let out = self.new_session(tree, None);
                match self.chats.len().checked_sub(1) {
                    Some(i) => (i, out),
                    None => return out,
                }
            }
        };
        self.attach(i, a);
        tree.set_focus(Some(self.chats[i].composer));
        out
    }

    /// Attach to chat `i`'s next prompt (once).
    pub fn attach(&mut self, i: usize, a: Attachment) {
        if let Some(c) = self.chats.get_mut(i)
            && !c.attachments.contains(&a)
        {
            c.attachments.push(a);
        }
    }

    /// A session renamed (its menu's Rename…).
    pub fn rename(&mut self, id: &str, title: &str) {
        let title = title.trim();
        if title.is_empty() {
            return;
        }
        if let Some(r) = self.records.iter_mut().find(|r| r.id == id) {
            r.title = title.to_string();
        }
        for c in self.chats.iter_mut().filter(|c| c.record.id == id) {
            c.record.title = title.to_string();
        }
        self.save();
        self.panel_dirty = true;
    }

    /// A session deleted (its menu's Delete): forgotten, deleted from the
    /// agent too if it can, and its tab (if open) closed.
    pub fn delete(&mut self, id: &str) -> Vec<Effect> {
        let Some(k) = self.records.iter().position(|r| r.id == id) else {
            return Vec::new();
        };
        let r = self.records.remove(k);
        self.save();
        self.panel_dirty = true;
        let agent = self.agents.iter().position(|a| a.id == r.agent);
        if let Some(rt) = agent.and_then(|a| self.runtimes[a].as_ref())
            && rt.ready
            && rt.delete_session
        {
            rt.client.delete_session(id);
        }
        self.chats
            .iter()
            .filter(|c| c.record.id == id)
            .map(|c| Effect::CloseTab(c.container))
            .collect()
    }

    fn save(&self) {
        if let Some(p) = &self.store {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(
                p,
                serde_json::to_string_pretty(&records_to_json(&self.records)).unwrap_or_default(),
            );
        }
    }

    /// The Agent Sessions tool window (right), as Air's: New Session (the
    /// default agent's; ▾ for another), the project with its sessions,
    /// newest first, and Settings at the bottom.
    pub fn tool_window(&self) -> ToolWindow {
        let (panel, clicks, new_button) = (
            self.panel.clone(),
            self.panel_clicks.clone(),
            self.new_button.clone(),
        );
        ToolWindow {
            controls: crate::Controls::default(),
            id: "agents".into(),
            title: "Agent Sessions".into(),
            anchor: Anchor::Right,
            icon: Some(oxide_ui::icons::tool_window_agents().clone()),
            stripe_label: "AI".into(),
            keys: None,
            open: false,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let column = tree.add(Panel::new(fill(FlexDirection::Column)));
                let pad = LengthPercentage::length(8.0);
                let top = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: pad,
                            right: pad,
                            top: LengthPercentage::length(4.0),
                            bottom: pad,
                        },
                        ..row_style(6.0)
                    }),
                );
                // A split button: New Session, then ▾.
                let split = tree.add_child(
                    top,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(2.0),
                            right: LengthPercentage::length(2.0),
                            top: LengthPercentage::length(2.0),
                            bottom: LengthPercentage::length(2.0),
                        },
                        ..row_style(2.0)
                    })
                    .border(1.0, Color::hex(0x4e5157))
                    .rounded(5.0),
                );
                let c = clicks.clone();
                let button = tree.add_child(
                    split,
                    FlatButton::new(
                        Some(oxide_ui::icons::tool_window_agents().clone()),
                        vec![("New Session".into(), theme::UI_TEXT)],
                        move || c.borrow_mut().push(PanelClick::New(usize::MAX)),
                    ),
                );
                tree.add_child(
                    split,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(1.0),
                            height: Dimension::length(16.0),
                        },
                        ..Default::default()
                    })
                    .background(Color::hex(0x4e5157)),
                );
                let c = clicks.clone();
                tree.add_child(
                    split,
                    FlatButton::new(
                        Some(oxide_ui::icons::chevron_down().clone()),
                        Vec::new(),
                        move || c.borrow_mut().push(PanelClick::AgentMenu),
                    )
                    .titled("Choose the agent"),
                );
                *new_button.borrow_mut() = Some(button);
                let c = clicks.clone();
                let mut list = TreeView::new(FileTree {
                    root: Default::default(),
                    nodes: vec![root_node(Vec::new())],
                })
                .on_open_node(move |_, n| {
                    if n > 0 {
                        c.borrow_mut().push(PanelClick::Open(n as usize - 1));
                    }
                });
                let m = clicks.clone();
                list = list.on_menu(move |_, _, at| m.borrow_mut().push(PanelClick::Menu(at)));
                list.set_inset_top(3.0);
                let list = tree.add_child(column, list);
                let bottom = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: LengthPercentage::length(6.0),
                            right: pad,
                            top: LengthPercentage::length(4.0),
                            bottom: LengthPercentage::length(6.0),
                        },
                        ..row_style(0.0)
                    }),
                );
                let c = clicks.clone();
                tree.add_child(
                    bottom,
                    FlatButton::new(
                        Some(oxide_ui::icons::general_settings().clone()),
                        vec![("Settings".into(), theme::UI_TEXT)],
                        move || c.borrow_mut().push(PanelClick::Configure),
                    ),
                );
                *panel.borrow_mut() = Some((top, list));
                column
            }),
        }
    }

    /// Start a session with `agent` (the first that can start, if `None`).
    pub fn new_session(&mut self, tree: &mut WidgetTree, agent: Option<usize>) -> Vec<Effect> {
        let Some(agent) = agent.or_else(|| self.default_agent()) else {
            let on = (0..self.agents.len()).find(|&i| self.enabled[i]);
            return vec![Effect::Notice(match on.map(|i| &self.agents[i]) {
                Some(a) => format!(
                    "{} can't start: {}",
                    a.name,
                    a.command.as_ref().err().map_or("", |e| e.as_str())
                ),
                None => "No coding agent is on (Settings ▸ Tools ▸ AI Agents)".into(),
            })];
        };
        let record = Record {
            id: String::new(),
            agent: self.agents[agent].id.to_string(),
            title: "New Session".into(),
            created: now(),
            updated: now(),
        };
        let i = self.open_chat(tree, agent, record, false);
        vec![self.show_effect(i)]
    }

    fn show_effect(&mut self, chat: usize) -> Effect {
        let title = self.tab_title(chat);
        let c = &mut self.chats[chat];
        c.tab_title = title.clone();
        self.last_chat = Some(c.container);
        let icon = self.agents[c.agent].icon.clone();
        Effect::ShowTab {
            container: c.container,
            title,
            icon,
        }
    }

    /// A chat's tab: its session's title, as Air's (its icon the agent's).
    fn tab_title(&self, chat: usize) -> String {
        self.chats[chat].record.title.clone()
    }

    /// Open a chat's tab (`load`: a remembered session, replayed).
    fn open_chat(
        &mut self,
        tree: &mut WidgetTree,
        agent: usize,
        record: Record,
        load: bool,
    ) -> usize {
        let clicks: Rc<RefCell<Vec<ChatClick>>> = Rc::default();
        let project = self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let w = chat_widgets(tree, &clicks, &project, &self.agents[agent]);
        let mut chat = Chat {
            record,
            agent,
            session: None,
            opening: None,
            turn: None,
            queued: Vec::new(),
            attachments: Vec::new(),
            commands: Vec::new(),
            changes: Vec::new(),
            changes_text: String::new(),
            usage: None,
            queue_box: w.queue_box,
            chips: w.chips,
            hints: w.hints,
            usage_label: w.usage_label,
            add: w.add,
            header: w.header,
            branch_label: w.branch_label,
            review: w.review,
            changes_menu: w.changes_menu,
            scroll: w.scroll,
            spaces: w.spaces,
            context_row: w.context_row,
            dock: w.dock,
            composer_box: w.composer_box,
            agent_row: w.agent_row,
            stop: w.stop,
            shown_layout: None,
            shown_branch: None,
            shown_extra: Default::default(),
            loading: load,
            container: w.container,
            doc: w.doc,
            composer: w.composer,
            send: w.send,
            mode: w.mode,
            model: w.model,
            status: w.status,
            items: Vec::new(),
            modes: None,
            config: Vec::new(),
            clicks,
            shown: Default::default(),
            tab_title: String::new(),
        };
        if let Err(e) = &self.agents[agent].command {
            let e = format!("{} can't start: {e}", self.agents[agent].name);
            chat.items.push(Item::noted(note(tree, chat.doc, &e, true)));
        }
        self.chats.push(chat);
        self.chats.len() - 1
    }

    /// Each frame: start agents and sessions as needed, take their events,
    /// clicks and typing, and keep the panel and the chats current.
    pub fn poll(
        &mut self,
        tree: &mut WidgetTree,
        wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        // Chats whose tab was closed.
        self.chats.retain(|c| tree.contains(c.container));
        // The panel's clicks.
        let clicks: Vec<PanelClick> = self.panel_clicks.borrow_mut().drain(..).collect();
        for c in clicks {
            match c {
                PanelClick::New(a) => {
                    let a = Some(a).filter(|&a| a < self.agents.len());
                    out.extend(self.new_session(tree, a));
                }
                PanelClick::Open(r) => out.extend(self.open_record(tree, r)),
                PanelClick::Configure => out.push(Effect::OpenSettings),
                PanelClick::AgentMenu => {
                    let button = *self.new_button.borrow();
                    let at = button.map_or((0.0, 0.0), |b| {
                        let f = tree.frame(b);
                        (f.x, f.y + f.h + 2.0)
                    });
                    let agents = (0..self.agents.len())
                        .filter(|&i| self.enabled[i])
                        .map(|i| {
                            let a = &self.agents[i];
                            (i, a.name.clone(), a.command.as_ref().err().cloned())
                        })
                        .collect();
                    out.push(Effect::AgentMenu { agents, at });
                }
                // The row right-clicked is the one selected.
                PanelClick::Menu(at) => {
                    let list = self.panel.borrow().map(|p| p.1);
                    let node = list
                        .and_then(|l| tree.get_mut_quiet::<TreeView>(l))
                        .map(|v| v.selected_node());
                    if let Some(n) = node.filter(|&n| n > 0)
                        && let Some(r) = self.sorted_records().get(n as usize - 1)
                    {
                        out.push(Effect::SessionMenu {
                            id: r.id.clone(),
                            title: r.title.clone(),
                            at,
                        });
                    }
                }
            }
        }
        // Agents needed by an open chat: started.
        if let Some(wake) = wake {
            for i in 0..self.agents.len() {
                let wanted = self.chats.iter().any(|c| c.agent == i);
                if wanted
                    && self.runtimes[i].is_none()
                    && let Ok(cmd) = &self.agents[i].command
                {
                    let w = wake.clone();
                    self.runtimes[i] = Some(
                        match AcpClient::spawn(cmd, &self.root, CLIENT, move || w()) {
                            Ok(client) => Runtime {
                                client,
                                ready: false,
                                load_session: false,
                                embedded_context: false,
                                delete_session: false,
                                ended: None,
                            },
                            Err(e) => {
                                let msg = format!("Can't start {}: {e}", self.agents[i].name);
                                for c in self.chats.iter_mut().filter(|c| c.agent == i) {
                                    c.items.push(Item::noted(note(tree, c.doc, &msg, true)));
                                }
                                continue;
                            }
                        },
                    );
                }
            }
        }
        // Their events.
        for a in 0..self.runtimes.len() {
            let events = match &self.runtimes[a] {
                Some(r) => r.client.events(),
                None => continue,
            };
            for e in events {
                out.extend(self.event(tree, a, e));
            }
        }
        // Sessions to open on a ready agent.
        for i in 0..self.chats.len() {
            let a = self.chats[i].agent;
            let Some(rt) = self.runtimes[a].as_ref().filter(|r| r.ready) else {
                continue;
            };
            let c = &mut self.chats[i];
            if c.session.is_none() && c.opening.is_none() {
                c.opening = Some(if c.loading && rt.load_session && !c.record.id.is_empty() {
                    rt.client.load_session(&c.record.id, &self.root)
                } else {
                    c.loading = false;
                    rt.client.new_session(&self.root)
                });
            }
        }
        // Queued prompts: the next, once the session is free (Air's queue).
        for i in 0..self.chats.len() {
            let c = &self.chats[i];
            if c.session.is_some()
                && c.turn.is_none()
                && c.opening.is_none()
                && !c.queued.is_empty()
            {
                let (text, att) = self.chats[i].queued.remove(0);
                self.send_now(tree, i, text, att);
            }
        }
        // Chats' clicks and typing; their tabs' titles.
        for i in 0..self.chats.len() {
            out.extend(self.run_chat(tree, i));
            let title = self.tab_title(i);
            if title != self.chats[i].tab_title {
                self.chats[i].tab_title = title.clone();
                out.push(Effect::Retitle {
                    container: self.chats[i].container,
                    title,
                });
            }
        }
        self.sync_panel(tree);
        out
    }

    fn open_record(&mut self, tree: &mut WidgetTree, r: usize) -> Vec<Effect> {
        let Some(record) = self.sorted_records().get(r).cloned() else {
            return Vec::new();
        };
        if let Some(i) = self.chats.iter().position(|c| c.record.id == record.id) {
            return vec![self.show_effect(i)];
        }
        let Some(agent) = self.agents.iter().position(|a| a.id == record.agent) else {
            return vec![Effect::Notice(format!(
                "No agent \"{}\" installed",
                record.agent
            ))];
        };
        let i = self.open_chat(tree, agent, record, true);
        vec![self.show_effect(i)]
    }

    /// The project's sessions, newest first.
    fn sorted_records(&self) -> Vec<Record> {
        let mut r = self.records.clone();
        r.sort_by_key(|r| std::cmp::Reverse(r.updated));
        r
    }

    /// The chat of an agent's session: its own, or one loading it (whose
    /// history the agent replays before it answers).
    fn chat_of(&self, agent: usize, session: &str) -> Option<usize> {
        self.chats.iter().position(|c| {
            c.agent == agent
                && (c.session.as_deref() == Some(session)
                    || (c.loading && c.opening.is_some() && c.record.id == session))
        })
    }

    fn client(&self, agent: usize) -> Option<&AcpClient> {
        self.runtimes.get(agent)?.as_ref().map(|r| &r.client)
    }

    /// An agent's event.
    fn event(&mut self, tree: &mut WidgetTree, a: usize, e: AcpEvent) -> Vec<Effect> {
        let mut out = Vec::new();
        match e {
            AcpEvent::Initialized {
                load_session,
                embedded_context,
                delete_session,
                ..
            } => {
                if let Some(rt) = self.runtimes[a].as_mut() {
                    rt.ready = true;
                    rt.load_session = load_session;
                    rt.embedded_context = embedded_context;
                    rt.delete_session = delete_session;
                }
                self.panel_dirty = true;
            }
            AcpEvent::Session {
                request,
                session_id,
                modes,
                config,
            } => {
                let Some(i) = self
                    .chats
                    .iter()
                    .position(|c| c.agent == a && c.opening == Some(request))
                else {
                    return out;
                };
                let c = &mut self.chats[i];
                c.opening = None;
                if let Some(id) = session_id {
                    c.session = Some(id);
                } else if c.loading {
                    c.session = Some(c.record.id.clone());
                }
                c.loading = false;
                c.modes = modes;
                c.config = config;
                if c.record.id.is_empty()
                    && let Some(id) = &c.session
                {
                    c.record.id = id.clone();
                }
                // Prompts typed while it opened go on the next poll.
            }
            AcpEvent::Update { session_id, update } => {
                if let Some(i) = self.chat_of(a, &session_id) {
                    self.update(tree, i, update);
                }
            }
            AcpEvent::PromptDone {
                request,
                stop_reason,
            } => {
                if let Some(i) = self.chats.iter().position(|c| c.turn == Some(request)) {
                    self.chats[i].turn = None;
                    let why = match stop_reason.as_str() {
                        "end_turn" => None,
                        "cancelled" => Some("Stopped"),
                        "max_tokens" => Some("Stopped: the reply hit its length limit"),
                        "max_turn_requests" => Some("Stopped: too many steps in one turn"),
                        "refusal" => Some("The agent declined to go on"),
                        _ => None,
                    };
                    if let Some(w) = why {
                        let c = &mut self.chats[i];
                        c.items.push(Item::noted(note(tree, c.doc, w, false)));
                    }
                    // Unanswered permission requests: cancelled.
                    let pending: Vec<Value> = self.chats[i]
                        .items
                        .iter()
                        .filter_map(|it| match it {
                            Item::Permission {
                                id, answered: None, ..
                            } => Some(id.clone()),
                            _ => None,
                        })
                        .collect();
                    if let Some(c) = self.client(a) {
                        for id in pending {
                            c.respond_permission(&id, None);
                        }
                    }
                }
            }
            AcpEvent::Done { request: _, result } => {
                // A setting changed: its new state.
                let config = oxide_acp::config_options(&result["configOptions"]);
                if !config.is_empty() {
                    for c in self.chats.iter_mut().filter(|c| c.agent == a) {
                        c.config = config.clone();
                    }
                }
            }
            AcpEvent::RequestFailed { request, message } => {
                if let Some(i) = self.chats.iter().position(|c| {
                    c.agent == a && (c.turn == Some(request) || c.opening == Some(request))
                }) {
                    let c = &mut self.chats[i];
                    if c.opening == Some(request) {
                        c.opening = None;
                        // A remembered session the agent no longer has:
                        // a new one.
                        if c.loading {
                            c.loading = false;
                            c.items.push(Item::noted(note(
                                tree,
                                c.doc,
                                &format!(
                                    "Couldn't load this session ({message}); a new one starts"
                                ),
                                true,
                            )));
                            return out;
                        }
                    }
                    if c.turn == Some(request) {
                        c.turn = None;
                    }
                    c.items.push(Item::noted(note(tree, c.doc, &message, true)));
                }
            }
            AcpEvent::Permission {
                id,
                session_id,
                tool_call,
                options,
            } => match self.chat_of(a, &session_id) {
                Some(i) => {
                    let title = tool_call
                        .title
                        .clone()
                        .or_else(|| {
                            self.chats[i].items.iter().find_map(|it| match it {
                                Item::Tool { call, .. } if call.id == tool_call.id => {
                                    Some(call.title.clone())
                                }
                                _ => None,
                            })
                        })
                        .unwrap_or_else(|| "a tool".into());
                    let c = &mut self.chats[i];
                    let n = c.items.len();
                    let card = permission_card(tree, c.doc, &title, &options, n, &c.clicks);
                    c.items.push(Item::Permission {
                        card,
                        id,
                        answered: None,
                    });
                }
                None => {
                    if let Some(c) = self.client(a) {
                        c.respond_permission(&id, None);
                    }
                }
            },
            AcpEvent::ReadFile {
                id,
                path,
                line,
                limit,
                ..
            } => {
                if self.inside(&path) {
                    out.push(Effect::Read {
                        agent: a,
                        id,
                        path,
                        line,
                        limit,
                    });
                } else if let Some(c) = self.client(a) {
                    c.respond_error(&id, "outside the project");
                }
            }
            AcpEvent::WriteFile {
                id,
                session_id,
                path,
                content,
            } => {
                if self.inside(&path) {
                    let chat = self.chat_of(a, &session_id);
                    out.push(Effect::Write {
                        agent: a,
                        id,
                        chat,
                        path,
                        content,
                    });
                } else if let Some(c) = self.client(a) {
                    c.respond_error(&id, "outside the project");
                }
            }
            AcpEvent::Exited { stderr } => {
                let name = self.agents[a].name.clone();
                let msg = match stderr.lines().last() {
                    Some(l) if !l.trim().is_empty() => format!("{name} stopped: {l}"),
                    _ => format!("{name} stopped"),
                };
                for c in self.chats.iter_mut().filter(|c| c.agent == a) {
                    c.turn = None;
                    c.session = None;
                    c.opening = None;
                    c.loading = !c.record.id.is_empty();
                    c.items.push(Item::noted(note(tree, c.doc, &msg, true)));
                }
                self.runtimes[a] = None;
                self.panel_dirty = true;
                // Not started again by itself: the next prompt does.
                if let Some(rt) = self.runtimes[a].as_mut() {
                    rt.ended = Some(msg);
                }
            }
        }
        out
    }

    /// Whether the agent may touch `path`: inside the project.
    fn inside(&self, path: &Path) -> bool {
        path.is_absolute() && path.starts_with(&self.root)
    }

    /// A session's update into its transcript.
    fn update(&mut self, tree: &mut WidgetTree, i: usize, u: SessionUpdate) {
        let c = &mut self.chats[i];
        match u {
            SessionUpdate::UserChunk(t) => {
                if c.loading && c.record.title == "New Session" {
                    c.record.title = title_of(&t);
                }
                match c.items.last_mut() {
                    Some(Item::User) => {}
                    _ => {
                        user_message(tree, c.doc, &t);
                        c.items.push(Item::User);
                    }
                }
            }
            SessionUpdate::AgentChunk(t) => match c.items.last_mut() {
                Some(Item::Agent { widget, text }) => {
                    text.push_str(&t);
                    if let Some(d) = tree.get_mut::<DocPopup>(*widget) {
                        d.set_markdown(text, None);
                    }
                    tree.set_needs_layout();
                }
                _ => {
                    let widget = tree.add_child(c.doc, DocPopup::embedded(&t, None));
                    c.items.push(Item::Agent { widget, text: t });
                }
            },
            SessionUpdate::ThoughtChunk(t) => match c.items.last_mut() {
                Some(Item::Thought { widget, text }) => {
                    text.push_str(&t);
                    if let Some(l) = tree.get_mut::<DocPopup>(*widget) {
                        l.set_markdown(&thought_markdown(text), None);
                    }
                    tree.set_needs_layout();
                }
                _ => {
                    let widget =
                        tree.add_child(c.doc, DocPopup::embedded(&thought_markdown(&t), None));
                    c.items.push(Item::Thought { widget, text: t });
                }
            },
            SessionUpdate::ToolCall(call) => {
                let n = c.items.len();
                let card = tool_card(tree, c.doc, &call, n, &c.clicks);
                note_changes(c, &call);
                c.items.push(Item::Tool { card, call });
            }
            SessionUpdate::ToolCallUpdate(p) => {
                let at = c
                    .items
                    .iter()
                    .position(|it| matches!(it, Item::Tool { call, .. } if call.id == p.id));
                if let Some(k) = at
                    && let Item::Tool { card, call } = &mut c.items[k]
                {
                    call.apply(&p);
                    let new = tool_card(tree, c.doc, call, k, &c.clicks);
                    replace_child(tree, c.doc, *card, new);
                    *card = new;
                    let call = call.clone();
                    note_changes(c, &call);
                }
            }
            SessionUpdate::Plan(entries) => {
                let at = c.items.iter().position(|it| matches!(it, Item::Plan(_)));
                let new = plan_card(tree, c.doc, &entries);
                match at {
                    Some(k) => {
                        if let Item::Plan(old) = &mut c.items[k] {
                            replace_child(tree, c.doc, *old, new);
                            *old = new;
                        }
                    }
                    None => c.items.push(Item::Plan(new)),
                }
            }
            SessionUpdate::ModeChanged(m) => {
                if let Some(modes) = &mut c.modes {
                    modes.current = m;
                }
            }
            SessionUpdate::ConfigChanged(cfg) => c.config = cfg,
            SessionUpdate::Title(Some(t)) => {
                c.record.title = t;
                // Remembered with it.
                let rec = c.record.clone();
                if let Some(r) = self.records.iter_mut().find(|r| r.id == rec.id) {
                    *r = rec;
                    self.save();
                }
                self.panel_dirty = true;
            }
            SessionUpdate::Usage { used, size } => c.usage = Some((used, size)),
            SessionUpdate::Commands(list) => c.commands = list,
            SessionUpdate::Title(None) | SessionUpdate::Other(_) => {}
        }
    }

    /// Send `text` with its attachments in chat `i` now (the session is
    /// ready and free).
    fn send_now(&mut self, tree: &mut WidgetTree, i: usize, text: String, att: Vec<Attachment>) {
        let embedded = self.runtimes[self.chats[i].agent]
            .as_ref()
            .is_some_and(|r| r.embedded_context);
        let c = &mut self.chats[i];
        if c.record.title == "New Session" {
            c.record.title = title_of(&text);
        }
        c.record.updated = now();
        let mut shown = text.clone();
        if !att.is_empty() {
            let names: Vec<String> = att.iter().map(|a| format!("`{}`", a.label())).collect();
            shown.push_str(&format!("\n\n📎 {}", names.join(", ")));
        }
        user_message(tree, c.doc, &shown);
        c.items.push(Item::User);
        let Some(session) = c.session.clone() else {
            return;
        };
        let mut blocks = vec![json!({ "type": "text", "text": text })];
        blocks.extend(att.iter().map(|a| a.block(embedded)));
        let a = c.agent;
        let turn = self.client(a).map(|cl| cl.prompt_blocks(&session, blocks));
        self.chats[i].turn = turn;
        // Remembered from its first prompt.
        let rec = self.chats[i].record.clone();
        if !rec.id.is_empty() {
            match self.records.iter_mut().find(|r| r.id == rec.id) {
                Some(r) => *r = rec,
                None => self.records.push(rec),
            }
            self.save();
            self.panel_dirty = true;
        }
    }

    /// A chat's clicks, typing, and its pickers and button kept current.
    fn run_chat(&mut self, tree: &mut WidgetTree, i: usize) -> Vec<Effect> {
        let mut out = Vec::new();
        let clicks: Vec<ChatClick> = self.chats[i].clicks.borrow_mut().drain(..).collect();
        let submitted = tree
            .get_mut_quiet::<EditorView>(self.chats[i].composer)
            .is_some_and(|e| e.take_submit());
        let mut actions = clicks;
        if submitted {
            actions.push(ChatClick::Send);
        }
        if tree.focused() == Some(self.chats[i].composer) {
            self.last_chat = Some(self.chats[i].container);
        }
        for click in actions {
            let a = self.chats[i].agent;
            let session = self.chats[i].session.clone();
            match click {
                // Sent now, or queued while the session starts or the agent
                // works (Air's queue, D-261).
                ChatClick::Send => {
                    let composer = self.chats[i].composer;
                    let text = tree
                        .get_mut_quiet::<EditorView>(composer)
                        .map(|e| e.buffer.text())
                        .unwrap_or_default();
                    if text.trim().is_empty() {
                        continue;
                    }
                    set_composer(tree, composer, "");
                    let text = text.trim_end().to_string();
                    let att = std::mem::take(&mut self.chats[i].attachments);
                    let c = &mut self.chats[i];
                    if c.session.is_some() && c.turn.is_none() && c.queued.is_empty() {
                        self.send_now(tree, i, text, att);
                    } else {
                        c.queued.push((text, att));
                    }
                }
                ChatClick::Attach => {
                    let f = tree.frame(self.chats[i].add);
                    out.push(Effect::AttachMenu {
                        chat: i,
                        at: (f.x, f.y + f.h + 2.0),
                    });
                }
                ChatClick::RemoveChip(k) => {
                    let c = &mut self.chats[i];
                    if k < c.attachments.len() {
                        c.attachments.remove(k);
                    }
                }
                ChatClick::RemoveQueued(k) => {
                    let c = &mut self.chats[i];
                    if k < c.queued.len() {
                        c.queued.remove(k);
                    }
                }
                ChatClick::Complete(name) => {
                    let composer = self.chats[i].composer;
                    set_composer(tree, composer, &format!("/{name} "));
                    tree.set_focus(Some(composer));
                }
                ChatClick::ReviewAll => {
                    let all = self.chats[i]
                        .changes
                        .iter()
                        .map(|ch| (ch.path.clone(), ch.steps.clone()))
                        .collect();
                    out.push(Effect::ReviewAll(all));
                }
                ChatClick::ChangesMenu => {
                    let f = tree.frame(self.chats[i].changes_menu);
                    out.push(Effect::ChangesMenu {
                        chat: i,
                        at: (f.x + f.w - 180.0, f.y + f.h + 2.0),
                    });
                }
                ChatClick::UndoAll => {
                    let c = &mut self.chats[i];
                    for ch in c.changes.drain(..) {
                        out.push(Effect::Undo {
                            path: ch.path,
                            steps: ch.steps,
                        });
                    }
                    c.changes_text = changes_text(&c.changes);
                }
                ChatClick::Stop => {
                    if let (Some(s), Some(c)) = (&session, self.client(a)) {
                        c.cancel(s);
                    }
                }
                ChatClick::Permission(k, option, name) => {
                    if let Some(Item::Permission { card, id, answered }) =
                        self.chats[i].items.get_mut(k)
                        && answered.is_none()
                    {
                        if let Some(c) = self.runtimes[a].as_ref().map(|r| &r.client) {
                            c.respond_permission(id, Some(&option));
                        }
                        *answered = Some(option.clone());
                        let card = *card;
                        let doc = self.chats[i].doc;
                        let new = note(tree, doc, &format!("Answered: {name}"), false);
                        replace_child(tree, doc, card, new);
                        if let Some(Item::Permission { card, .. }) = self.chats[i].items.get_mut(k)
                        {
                            *card = new;
                        }
                    }
                }
                // From the diff the agent reported (it may have written the
                // file itself).
                ChatClick::Review(path, step) => {
                    out.push(Effect::Review {
                        path,
                        steps: vec![step],
                    });
                }
                // That edit no longer among the session's changes.
                ChatClick::Undo(path, step) => {
                    let c = &mut self.chats[i];
                    if let Some(ch) = c.changes.iter_mut().find(|ch| ch.path == path) {
                        ch.steps.retain(|s| *s != step);
                    }
                    c.changes.retain(|ch| !ch.steps.is_empty());
                    c.changes_text = changes_text(&c.changes);
                    out.push(Effect::Undo {
                        path,
                        steps: vec![step],
                    });
                }
                ChatClick::Mode(m) => {
                    let id = self.chats[i]
                        .modes
                        .as_ref()
                        .and_then(|ms| ms.available.get(m))
                        .map(|m| m.id.clone());
                    if let (Some(id), Some(s), Some(c)) = (id, &session, self.client(a)) {
                        c.set_mode(s, &id);
                        if let Some(ms) = self.chats[i].modes.as_mut() {
                            ms.current = id;
                        }
                    }
                }
                ChatClick::Model(m) => {
                    let pick = self.chats[i]
                        .config
                        .iter()
                        .find(|o| o.category.as_deref() == Some("model"))
                        .and_then(|o| Some((o.id.clone(), o.choices.get(m)?.0.clone())));
                    if let (Some((id, value)), Some(s), Some(c)) = (pick, &session, self.client(a))
                    {
                        c.set_config_option(s, &id, &value);
                    }
                }
            }
        }
        self.sync_chat(tree, i);
        out
    }

    /// A chat's pickers, button and status kept current.
    fn sync_chat(&mut self, tree: &mut WidgetTree, i: usize) {
        self.sync_extras(tree, i);
        let c = &mut self.chats[i];
        let (modes, mode) = match &c.modes {
            Some(m) => (
                m.available
                    .iter()
                    .map(|m| m.name.clone())
                    .collect::<Vec<_>>(),
                m.available
                    .iter()
                    .position(|x| x.id == m.current)
                    .unwrap_or(0),
            ),
            None => (Vec::new(), 0),
        };
        let model_opt = c
            .config
            .iter()
            .find(|o| o.category.as_deref() == Some("model"));
        let (models, model) = match model_opt {
            Some(o) => (
                o.choices.iter().map(|ch| ch.1.clone()).collect::<Vec<_>>(),
                o.choices
                    .iter()
                    .position(|ch| ch.0 == o.current)
                    .unwrap_or(0),
            ),
            None => (Vec::new(), 0),
        };
        let shown = (modes.clone(), mode, models.clone(), model);
        if shown != c.shown {
            for (w, opts, sel) in [(c.mode, modes, mode), (c.model, models, model)] {
                tree.set_hidden(w, opts.is_empty());
                if let Some(p) = tree.get_mut::<PopUpButton>(w) {
                    p.set_options(opts);
                    p.set_selected(sel);
                }
            }
            c.shown = shown;
            tree.set_needs_layout();
        }
        let working = c.turn.is_some();
        let status = if c.opening.is_some()
            || (c.session.is_none() && c.items.iter().all(|i| !matches!(i, Item::Note)))
        {
            "Starting…"
        } else if working {
            "Working…"
        } else {
            ""
        };
        if let Some(l) = tree.get_mut_quiet::<Label>(c.status)
            && l.text() != status
        {
            l.set_text(status);
            let f = tree.frame(c.status);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        // ↑ sends; ■ stops while a turn runs.
        if tree.is_hidden(c.send) != working {
            tree.set_hidden(c.send, working);
            tree.set_hidden(c.stop, !working);
            let f = tree.frame(c.composer_box);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        // Empty: the composer centred, Air's new session; else the header
        // over the transcript and the composer at the bottom.
        let empty = c.items.is_empty() && c.queued.is_empty() && !c.loading;
        let focused = tree.focused() == Some(c.composer);
        if c.shown_layout != Some((empty, focused)) {
            if c.shown_layout.is_none_or(|(e, _)| e != empty) {
                for w in [c.header, c.scroll] {
                    tree.set_hidden(w, empty);
                }
                for w in [c.spaces[0], c.spaces[1], c.context_row, c.agent_row] {
                    tree.set_hidden(w, !empty);
                }
                if let Some(p) = tree.get_mut::<Panel>(c.dock) {
                    p.style.max_size.width = if empty {
                        LengthPercentageAuto::length(640.0)
                    } else {
                        LengthPercentageAuto::auto()
                    };
                }
                tree.set_needs_layout();
            }
            if let Some(p) = tree.get_mut::<Panel>(c.composer_box) {
                p.border = Some((
                    1.0,
                    if focused {
                        theme::FOCUS_RING
                    } else {
                        theme::BORDER
                    },
                ));
            }
            let f = tree.frame(c.composer_box);
            tree.invalidate(f);
            c.shown_layout = Some((empty, focused));
        }
        if c.shown_branch != self.branch {
            c.shown_branch = self.branch.clone();
            let b = self.branch.clone().unwrap_or_default();
            if let Some(l) = tree.get_mut::<Label>(c.branch_label) {
                l.set_text(b.clone());
            }
            // Its icon with it.
            if let Some(&row) = tree.children(c.header).get(1) {
                tree.set_hidden(row, b.is_empty());
            }
            tree.set_needs_layout();
        }
    }

    /// The queue, the chips, the slash hints, the changes bar and the
    /// context used: each rebuilt only when what it shows changed.
    fn sync_extras(&mut self, tree: &mut WidgetTree, i: usize) {
        let c = &mut self.chats[i];
        let queue: Vec<String> = c
            .queued
            .iter()
            .map(|(t, a)| match a.len() {
                0 => title_of(t),
                n => format!("{} (+{n})", title_of(t)),
            })
            .collect();
        if queue != c.shown_extra.0 {
            rebuild(tree, c.queue_box, |tree, parent| {
                for (k, q) in queue.iter().enumerate() {
                    let row = tree.add_child(parent, Panel::new(row_style(6.0)));
                    tree.add_child(
                        row,
                        Label::new("Queued").color(theme::TEXT_MUTED).size(12.0),
                    );
                    tree.add_child(row, Label::new(q.clone()).color(theme::UI_TEXT));
                    tree.add_child(row, Panel::new(spacer()));
                    let cl = c.clicks.clone();
                    tree.add_child(
                        row,
                        remove_button("Remove from the queue", move || {
                            cl.borrow_mut().push(ChatClick::RemoveQueued(k))
                        }),
                    );
                }
            });
            c.shown_extra.0 = queue;
        }
        let chips: Vec<String> = c.attachments.iter().map(Attachment::label).collect();
        if chips != c.shown_extra.1 {
            rebuild(tree, c.chips, |tree, parent| {
                // A chip: the name on a rounded tint, then remove.
                for (k, label) in chips.iter().enumerate() {
                    let chip = tree.add_child(
                        parent,
                        Panel::new(Style {
                            padding: oxide_ui::kit::taffy::Rect {
                                left: LengthPercentage::length(8.0),
                                right: LengthPercentage::length(0.0),
                                top: LengthPercentage::length(0.0),
                                bottom: LengthPercentage::length(0.0),
                            },
                            ..row_style(2.0)
                        })
                        .background(Color::hex(0x393b40))
                        .rounded(6.0),
                    );
                    tree.add_child(chip, Label::new(label.clone()).color(theme::UI_TEXT));
                    let cl = c.clicks.clone();
                    tree.add_child(
                        chip,
                        remove_button("Remove", move || {
                            cl.borrow_mut().push(ChatClick::RemoveChip(k))
                        }),
                    );
                }
            });
            c.shown_extra.1 = chips;
        }
        // Slash commands matching what's typed (`/` and no space yet).
        let typed = tree
            .get_mut_quiet::<EditorView>(c.composer)
            .filter(|e| e.buffer.len_chars() <= 64)
            .map(|e| e.buffer.text())
            .unwrap_or_default();
        let hints: Vec<(String, String)> = match typed.strip_prefix('/') {
            Some(p) if !p.contains(char::is_whitespace) => c
                .commands
                .iter()
                .filter(|(n, _)| n.starts_with(p) && n.as_str() != p)
                .take(8)
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        if hints != c.shown_extra.2 {
            rebuild(tree, c.hints, |tree, parent| {
                for (name, about) in &hints {
                    let row = tree.add_child(parent, Panel::new(row_style(8.0)));
                    let (cl, n) = (c.clicks.clone(), name.clone());
                    tree.add_child(
                        row,
                        Button::new(format!("/{name}")).on_click(move |_| {
                            cl.borrow_mut().push(ChatClick::Complete(n.clone()))
                        }),
                    );
                    tree.add_child(
                        row,
                        Label::new(about.clone())
                            .color(theme::TEXT_MUTED)
                            .size(12.0),
                    );
                }
            });
            c.shown_extra.2 = hints;
        }
        if c.changes_text != c.shown_extra.3 {
            let none = c.changes.is_empty();
            tree.set_hidden(c.review, none);
            tree.set_hidden(c.changes_menu, none);
            let (_, added, removed) = changes_counts(&c.changes);
            if let Some(b) = tree.get_mut::<FlatButton>(c.review) {
                b.set_runs(vec![
                    ("Review Code".into(), theme::UI_TEXT),
                    (format!("+{added}"), ADDED),
                    (format!("\u{2212}{removed}"), REMOVED),
                ]);
            }
            c.shown_extra.3 = c.changes_text.clone();
            tree.set_needs_layout();
        }
        let usage = match c.usage {
            Some((used, size)) if size > 0 => {
                format!("{}% of context", (used * 100 / size).min(100))
            }
            _ => String::new(),
        };
        if let Some(l) = tree.get_mut_quiet::<Label>(c.usage_label)
            && l.text() != usage
        {
            l.set_text(usage);
            let f = tree.frame(c.usage_label);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    /// Answer an agent's file request (from the workbench): the text read,
    /// or what it was before a write (`Ok(None)`: a new file), or why not.
    pub fn answer(&mut self, effect: &Effect, result: Result<Option<String>, String>) {
        match effect {
            Effect::Read { agent, id, .. } => {
                if let Some(c) = self.client(*agent) {
                    match result {
                        Ok(text) => c.respond(id, json!({ "content": text.unwrap_or_default() })),
                        Err(e) => c.respond_error(id, &e),
                    }
                }
            }
            Effect::Write {
                agent,
                id,
                chat,
                path,
                ..
            } => {
                if let Some(c) = self.client(*agent) {
                    match &result {
                        Ok(_) => c.respond(id, json!({})),
                        Err(e) => c.respond_error(id, e),
                    }
                }
                // Among the session's changes, for Review and Undo.
                if let (Ok(before), Some(i)) = (result, chat)
                    && let Some(chat) = self.chats.get_mut(*i)
                    && let Effect::Write { content, .. } = effect
                {
                    add_step(chat, path, (before, content.clone()));
                }
            }
            _ => {}
        }
    }

    /// The panel: New Session's icon (the default agent's), then the
    /// project and its sessions, newest first, each with its agent's icon
    /// and how long ago.
    fn sync_panel(&mut self, tree: &mut WidgetTree) {
        let Some((_, list)) = *self.panel.borrow() else {
            return;
        };
        if !self.panel_dirty {
            return;
        }
        self.panel_dirty = false;
        let icon = self
            .default_agent()
            .and_then(|a| self.agents[a].icon.clone())
            .unwrap_or_else(|| oxide_ui::icons::tool_window_agents().clone());
        if let Some(b) = *self.new_button.borrow()
            && let Some(w) = tree.get_mut::<FlatButton>(b)
        {
            w.icon = Some(icon);
        }
        let records = self.sorted_records();
        let project = self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let mut nodes = vec![Node {
            name: project.into(),
            parent: 0,
            children: (1..1 + records.len() as u32).collect(),
            is_dir: true,
            depth: 0,
        }];
        let mut details = vec![None];
        let mut icons = vec![None];
        for r in &records {
            nodes.push(Node {
                name: r.title.clone().into(),
                parent: 0,
                children: Vec::new(),
                is_dir: false,
                depth: 1,
            });
            details.push(Some(vec![ago(r.updated)]));
            icons.push(
                self.agents
                    .iter()
                    .find(|a| a.id == r.agent)
                    .and_then(|a| a.icon.clone()),
            );
        }
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.set_tree(FileTree {
                root: self.root.clone(),
                nodes,
            });
            v.set_root_detail("Opened as project".into());
            v.set_node_icons(icons);
            v.set_node_details(details);
            v.expand_all();
        }
        tree.set_needs_layout();
    }
}

/// How long ago, as Air's list: "now", "5m", "3h", "2d", "4w".
fn ago(t: u64) -> String {
    let d = now().saturating_sub(t);
    match d {
        0..60 => "now".into(),
        60..3600 => format!("{}m", d / 60),
        3600..86_400 => format!("{}h", d / 3600),
        86_400..604_800 => format!("{}d", d / 86_400),
        _ => format!("{}w", d / 604_800),
    }
}

/// A finished tool call's diffs among the chat's changes.
fn note_changes(c: &mut Chat, call: &ToolCall) {
    if call.status != "completed" {
        return;
    }
    for content in &call.content {
        if let ToolContent::Diff { path, old, new } = content {
            add_step(c, path, (old.clone(), new.clone()));
        }
    }
}

/// An edit among the chat's changes (not twice: an update repeating its
/// call, or a write the agent also reports as a diff).
fn add_step(c: &mut Chat, path: &Path, step: Step) {
    match c.changes.iter_mut().find(|ch| ch.path == path) {
        Some(ch) if ch.steps.last().is_some_and(|s| s.1 == step.1) => return,
        Some(ch) => ch.steps.push(step),
        None => c.changes.push(Change {
            path: path.to_path_buf(),
            steps: vec![step],
        }),
    }
    c.changes_text = changes_text(&c.changes);
}

/// "2 files changed  +14 −3" (lines, over each edit).
fn changes_text(changes: &[Change]) -> String {
    if changes.is_empty() {
        return String::new();
    }
    let (n, added, removed) = changes_counts(changes);
    let files = if n == 1 { "file" } else { "files" };
    format!("{n} {files} changed  +{added} −{removed}")
}

/// Files changed, lines added and removed (over each edit).
fn changes_counts(changes: &[Change]) -> (usize, usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for (old, new) in changes.iter().flat_map(|c| &c.steps) {
        let old = old.as_deref().unwrap_or("");
        for ch in oxide_git::line_changes(old, new) {
            removed += ch.old.len();
            added += ch.new.len();
        }
    }
    (changes.len(), added, removed)
}

/// Added and removed counts' colours (Air's green and red).
const ADDED: Color = Color::hex(0x5fb865);
const REMOVED: Color = Color::hex(0xe06c6c);

/// The composer's text set (its caret at the end), not an edit to save.
fn set_composer(tree: &mut WidgetTree, composer: WidgetId, text: &str) {
    if let Some(e) = tree.get_mut::<EditorView>(composer) {
        let n = e.buffer.len_chars();
        e.apply_edits_keeping_caret(vec![(0..n, text.to_string())]);
        let end = e.buffer.len_chars();
        e.select_range(end..end);
        e.buffer.mark_saved();
    }
}

/// `parent`'s children made anew by `build`; hidden when it makes none.
fn rebuild(tree: &mut WidgetTree, parent: WidgetId, build: impl FnOnce(&mut WidgetTree, WidgetId)) {
    for c in tree.children(parent).to_vec() {
        tree.remove(c);
    }
    build(tree, parent);
    let empty = tree.children(parent).is_empty();
    tree.set_hidden(parent, empty);
    tree.set_needs_layout();
}

/// A small ✕ button (`title` its tooltip).
fn remove_button(title: &str, mut f: impl FnMut() + 'static) -> IconBar {
    IconBar::new(vec![(
        oxide_ui::icons::close_small().clone(),
        title.to_string(),
    )])
    .on_click(move |_, _| f())
}

/// Space taking what's left in a row.
fn spacer() -> Style {
    Style {
        flex_grow: 1.0,
        ..Default::default()
    }
}

/// A row, its items `gap` apart and centred.
fn row_style(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: oxide_ui::kit::taffy::Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

fn thought_markdown(t: &str) -> String {
    let t = t.trim();
    if t.is_empty() {
        String::new()
    } else {
        format!("*Thinking:* {t}")
    }
}

fn fill(dir: FlexDirection) -> Style {
    Style {
        flex_direction: dir,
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
    }
}

fn root_node(children: Vec<u32>) -> Node {
    Node {
        name: "".into(),
        parent: 0,
        children,
        is_dir: true,
        depth: 0,
    }
}

/// A 16 px icon.
struct IconView(Icon);

impl Widget for IconView {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(16.0),
                height: Dimension::length(16.0),
            },
            ..Default::default()
        }
    }
    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (16.0, 16.0)
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.text.paint_icon(cx.scene, &self.0, (b.x, b.y), 16.0, 1.0);
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
    }
    oxide_ui::impl_as_any!();
}

/// A chat tab's widgets.
struct ChatWidgets {
    container: WidgetId,
    doc: WidgetId,
    composer: WidgetId,
    send: WidgetId,
    stop: WidgetId,
    mode: WidgetId,
    model: WidgetId,
    status: WidgetId,
    queue_box: WidgetId,
    chips: WidgetId,
    hints: WidgetId,
    usage_label: WidgetId,
    add: WidgetId,
    header: WidgetId,
    branch_label: WidgetId,
    review: WidgetId,
    changes_menu: WidgetId,
    scroll: WidgetId,
    spaces: [WidgetId; 2],
    context_row: WidgetId,
    dock: WidgetId,
    composer_box: WidgetId,
    agent_row: WidgetId,
}

/// A chat tab, as JetBrains Air's (D-262). Empty, the composer is centred
/// with the project above it and the agent, model and mode under it.
/// Then: a header (the project, its branch; Review Code with the changes'
/// counts and ▾), the transcript (following its end), the queued prompts,
/// and the composer at the bottom: chips, slash hints, the field, + to add
/// context and ↑ to send (■ to stop) inside its box; the model, the mode
/// and the context used under it.
fn chat_widgets(
    tree: &mut WidgetTree,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
    project: &str,
    agent: &AgentContribution,
) -> ChatWidgets {
    let container = tree.add(Panel::new(fill(FlexDirection::Column)).background(theme::BG));
    let pad = |v: f32| LengthPercentage::length(v);
    let side = |v: f32| LengthPercentageAuto::length(v);
    // The header.
    let header = tree.add_child(
        container,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(36.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(16.0),
                right: pad(10.0),
                top: pad(0.0),
                bottom: pad(0.0),
            },
            ..row_style(10.0)
        }),
    );
    tree.add_child(
        header,
        Label::new(project.to_string()).color(theme::UI_TEXT),
    );
    let branch_row = tree.add_child(header, Panel::new(row_style(4.0)));
    tree.add_child(branch_row, IconView(oxide_ui::icons::vcs_branch().clone()));
    let branch_label = tree.add_child(branch_row, Label::new("").color(theme::UI_TEXT));
    tree.set_hidden(branch_row, true);
    tree.add_child(header, Panel::new(spacer()));
    let rc = clicks.clone();
    let review = tree.add_child(
        header,
        FlatButton::new(
            Some(oxide_ui::icons::vcs_diff().clone()),
            vec![("Review Code".into(), theme::UI_TEXT)],
            move || rc.borrow_mut().push(ChatClick::ReviewAll),
        ),
    );
    let mc = clicks.clone();
    let changes_menu = tree.add_child(
        header,
        FlatButton::new(
            Some(oxide_ui::icons::chevron_down().clone()),
            Vec::new(),
            move || mc.borrow_mut().push(ChatClick::ChangesMenu),
        )
        .titled("Changes"),
    );
    tree.set_hidden(review, true);
    tree.set_hidden(changes_menu, true);
    // The transcript.
    let scroll = tree.add_child(container, ScrollView::new().follows_end());
    let doc_style = Style {
        flex_direction: FlexDirection::Column,
        padding: oxide_ui::kit::taffy::Rect {
            left: pad(30.0),
            right: pad(30.0),
            top: pad(8.0),
            bottom: pad(16.0),
        },
        gap: oxide_ui::kit::taffy::Size {
            width: pad(0.0),
            height: pad(12.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    };
    let doc = tree.add_child(scroll, Panel::new(doc_style));
    let _ = scroll_view;
    let space = |tree: &mut WidgetTree| {
        tree.add_child(
            container,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        )
    };
    let top_space = space(tree);
    // The dock: the project (empty), the queue, the composer, its pickers.
    let dock = tree.add_child(
        container,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            align_self: Some(AlignItems::CENTER),
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            max_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(640.0),
                height: LengthPercentageAuto::auto(),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(30.0),
                right: pad(30.0),
                top: pad(0.0),
                bottom: pad(6.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(6.0),
            },
            ..Default::default()
        }),
    );
    let context_row = tree.add_child(dock, Panel::new(row_style(4.0)));
    tree.add_child(context_row, IconView(oxide_ui::icons::folder().clone()));
    tree.add_child(
        context_row,
        Label::new(project.to_string()).color(theme::UI_TEXT),
    );
    let queue_box = tree.add_child(
        dock,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::STRETCH,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(4.0),
            },
            ..Default::default()
        }),
    );
    tree.set_hidden(queue_box, true);
    let composer_box = tree.add_child(
        dock,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(8.0),
                bottom: pad(6.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(4.0),
            },
            ..Default::default()
        })
        .background(theme::BG)
        .border(1.0, theme::BORDER)
        .rounded(8.0),
    );
    let chips = tree.add_child(
        composer_box,
        Panel::new(Style {
            flex_wrap: oxide_ui::kit::taffy::FlexWrap::Wrap,
            ..row_style(6.0)
        }),
    );
    tree.set_hidden(chips, true);
    let hints = tree.add_child(
        composer_box,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(2.0),
            },
            ..Default::default()
        }),
    );
    tree.set_hidden(hints, true);
    let field = tree.add_child(
        composer_box,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(60.0),
            },
            ..Default::default()
        }),
    );
    let mut editor = EditorView::new("", None, Box::new(|_| Vec::new()))
        .plain("Describe a task, use / for commands")
        .no_scroll_past_end()
        .submit_on_enter();
    editor.set_soft_wrap(true);
    let composer = tree.add_child(field, editor);
    // Inside the box, under the field: + (add context), the status, ↑/■.
    let inner = tree.add_child(composer_box, Panel::new(row_style(6.0)));
    let ac = clicks.clone();
    let add = tree.add_child(
        inner,
        IconBar::new(vec![(
            oxide_ui::icons::general_add().clone(),
            "Add Context".into(),
        )])
        .on_click(move |_, _| ac.borrow_mut().push(ChatClick::Attach)),
    );
    tree.add_child(inner, Panel::new(spacer()));
    let status = tree.add_child(inner, Label::new("").color(theme::TEXT_MUTED).size(12.0));
    let sc = clicks.clone();
    let send = tree.add_child(
        inner,
        IconBar::new(vec![(
            oxide_ui::icons::arrow_up().clone(),
            "Send (Enter)".into(),
        )])
        .on_click(move |_, _| sc.borrow_mut().push(ChatClick::Send)),
    );
    let tc = clicks.clone();
    let stop = tree.add_child(
        inner,
        IconBar::new(vec![(oxide_ui::icons::run_stop().clone(), "Stop".into())])
            .on_click(move |_, _| tc.borrow_mut().push(ChatClick::Stop)),
    );
    tree.set_hidden(stop, true);
    // Under the box: the agent (empty), the model, the mode; the context
    // used at the right.
    let below = tree.add_child(
        dock,
        Panel::new(Style {
            margin: oxide_ui::kit::taffy::Rect {
                left: side(0.0),
                right: side(0.0),
                top: side(0.0),
                bottom: side(0.0),
            },
            ..row_style(2.0)
        }),
    );
    let agent_row = tree.add_child(
        below,
        Panel::new(Style {
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(4.0),
                right: pad(4.0),
                top: pad(0.0),
                bottom: pad(0.0),
            },
            ..row_style(4.0)
        }),
    );
    if let Some(icon) = &agent.icon {
        tree.add_child(agent_row, IconView(icon.clone()));
    }
    tree.add_child(
        agent_row,
        Label::new(agent.name.clone()).color(theme::UI_TEXT),
    );
    let (mc, oc) = (clicks.clone(), clicks.clone());
    let model = tree.add_child(
        below,
        PopUpButton::new(Vec::new(), 0)
            .flat()
            .on_change(move |_, i| oc.borrow_mut().push(ChatClick::Model(i))),
    );
    tree.set_hidden(model, true);
    let mode = tree.add_child(
        below,
        PopUpButton::new(Vec::new(), 0)
            .flat()
            .on_change(move |_, i| mc.borrow_mut().push(ChatClick::Mode(i))),
    );
    tree.set_hidden(mode, true);
    tree.add_child(below, Panel::new(spacer()));
    let usage_label = tree.add_child(below, Label::new("").color(theme::TEXT_MUTED).size(12.0));
    let bottom_space = space(tree);
    ChatWidgets {
        container,
        doc,
        composer,
        send,
        stop,
        mode,
        model,
        status,
        queue_box,
        chips,
        hints,
        usage_label,
        add,
        header,
        branch_label,
        review,
        changes_menu,
        scroll,
        spaces: [top_space, bottom_space],
        context_row,
        dock,
        composer_box,
        agent_row,
    }
}

/// A flat button (Air's "Review Code +5 −5", New Session, Settings): an
/// optional icon, then text runs in their colours; tinted when hovered.
struct FlatButton {
    pub icon: Option<Icon>,
    runs: Vec<(String, Color)>,
    on_click: Box<dyn FnMut()>,
    /// Its name for accessibility and an icon-only one.
    title: String,
    shaped: Option<(f32, Vec<oxide_render::ShapedLine>)>,
}

const FLAT_H: f32 = 24.0;
const FLAT_PAD: f32 = 6.0;
const FLAT_GAP: f32 = 5.0;

impl FlatButton {
    fn new(icon: Option<Icon>, runs: Vec<(String, Color)>, f: impl FnMut() + 'static) -> Self {
        let title = runs
            .iter()
            .map(|r| r.0.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            icon,
            runs,
            on_click: Box::new(f),
            title,
            shaped: None,
        }
    }

    fn titled(mut self, title: &str) -> Self {
        self.title = title.to_string();
        self
    }

    /// Through `tree.get_mut` (re-measures it).
    fn set_runs(&mut self, runs: Vec<(String, Color)>) {
        self.title = runs
            .iter()
            .map(|r| r.0.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        self.runs = runs;
        self.shaped = None;
    }

    fn lines(
        &mut self,
        text: &mut oxide_render::TextSystem,
        s: f32,
    ) -> &[oxide_render::ShapedLine] {
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let style = oxide_ui::kit::widgets::ui_style(theme::UI_FONT_SIZE);
            let lines = self
                .runs
                .iter()
                .map(|(t, c)| text.shape_line(t, &[], *c, &style, s))
                .collect();
            self.shaped = Some((s, lines));
        }
        &self.shaped.as_ref().unwrap().1
    }

    fn width(&mut self, text: &mut oxide_render::TextSystem, s: f32) -> f32 {
        let icon = if self.icon.is_some() { 16.0 } else { 0.0 };
        let lines = self.lines(text, s);
        let texts: f32 = lines.iter().map(|l| l.width / s).sum();
        let gaps = (lines.len() + usize::from(icon > 0.0)).saturating_sub(1) as f32 * FLAT_GAP;
        icon + texts + gaps + 2.0 * FLAT_PAD
    }
}

impl Widget for FlatButton {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let pad = if self.runs.is_empty() { -2.0 } else { 0.0 };
        (self.width(cx.text, cx.scale) + pad, FLAT_H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if cx.is_hovered() {
            cx.scene
                .quad(oxide_render::Quad::fill(b, Color::hex(0x393b40)).rounded(4.0));
        }
        let mut x = b.x
            + if self.runs.is_empty() {
                (b.w - 16.0) / 2.0
            } else {
                FLAT_PAD
            };
        if let Some(icon) = &self.icon {
            cx.text
                .paint_icon(cx.scene, icon, (x, b.y + (b.h - 16.0) / 2.0), 16.0, 1.0);
            x += 16.0 + FLAT_GAP;
        }
        let lines = self.lines(cx.text, s).to_vec();
        for l in &lines {
            let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, l, (x, y));
            x += l.width / s + FLAT_GAP;
        }
    }

    fn event(&mut self, cx: &mut oxide_ui::kit::EventCx, event: &oxide_ui::kit::Event) -> bool {
        use oxide_ui::kit::Event;
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                false
            }
            Event::MouseDown { .. } => {
                (self.on_click)();
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.title.clone());
        cx.node.add_action(accesskit::Action::Click);
    }

    oxide_ui::impl_as_any!();
}

/// A rounded card in the transcript (a column inside a border).
fn card(tree: &mut WidgetTree, parent: WidgetId, edge: Color) -> WidgetId {
    card_on(tree, parent, edge, None)
}

/// A card, filled with `fill` if given.
fn card_on(tree: &mut WidgetTree, parent: WidgetId, edge: Color, fill: Option<Color>) -> WidgetId {
    let pad = LengthPercentage::length(10.0);
    tree.add_child(
        parent,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad,
                right: pad,
                top: LengthPercentage::length(8.0),
                bottom: LengthPercentage::length(8.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: pad,
                height: LengthPercentage::length(6.0),
            },
            ..Default::default()
        })
        .background(fill.unwrap_or(Color::rgba(0.0, 0.0, 0.0, 0.0)))
        .border(1.0, edge)
        .rounded(8.0)
        .clipping(),
    )
}

/// The user's message: Markdown on a tinted card.
fn user_message(tree: &mut WidgetTree, doc: WidgetId, text: &str) -> WidgetId {
    let c = card_on(tree, doc, Color::hex(0x2b2d30), Some(Color::hex(0x2b2d30)));
    tree.add_child(c, DocPopup::embedded(text, None));
    c
}

/// A line of the agent's own (stopped, failed…), red if an error.
fn note(tree: &mut WidgetTree, doc: WidgetId, text: &str, error: bool) -> WidgetId {
    let color = if error {
        Color::hex(0xdb5c5c)
    } else {
        theme::TEXT_MUTED
    };
    tree.add_child(doc, Label::new(text.to_string()).color(color))
}

/// A row: an icon, then text.
fn icon_row(
    tree: &mut WidgetTree,
    parent: WidgetId,
    icon: &Icon,
    text: &str,
    muted: Option<&str>,
) -> WidgetId {
    let row = tree.add_child(
        parent,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(6.0),
                height: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(row, IconView(icon.clone()));
    tree.add_child(row, Label::new(text.to_string()).color(theme::UI_TEXT));
    if let Some(m) = muted {
        tree.add_child(
            row,
            Label::new(m.to_string())
                .color(theme::TEXT_MUTED)
                .size(12.0),
        );
    }
    row
}

fn status_icon(status: &str) -> &'static Icon {
    match status {
        "completed" => oxide_ui::icons::test_passed(),
        "failed" => oxide_ui::icons::test_error(),
        _ => oxide_ui::icons::test_not_run(),
    }
}

/// A tool call: its status and title (and kind); then its diffs, each
/// compact with Review and Undo, or its text output (a few lines).
fn tool_card(
    tree: &mut WidgetTree,
    doc: WidgetId,
    call: &ToolCall,
    item: usize,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> WidgetId {
    let _ = item;
    let c = card(tree, doc, theme::SHELL);
    let kind = match call.kind.as_str() {
        "other" | "" => None,
        k => Some(k),
    };
    icon_row(tree, c, status_icon(&call.status), &call.title, kind);
    for content in &call.content {
        match content {
            ToolContent::Diff { path, old, new } => {
                tree.add_child(c, DiffView::new(path, old.as_deref().unwrap_or(""), new));
                // Review and Undo once the edit is made.
                if call.status != "completed" {
                    continue;
                }
                let row = tree.add_child(
                    c,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        gap: oxide_ui::kit::taffy::Size {
                            width: LengthPercentage::length(6.0),
                            height: LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                let (r, u) = (clicks.clone(), clicks.clone());
                let (pr, pu) = (path.clone(), path.clone());
                let step: Step = (old.clone(), new.clone());
                let (sr, su) = (step.clone(), step);
                tree.add_child(
                    row,
                    Button::new("Review").on_click(move |_| {
                        r.borrow_mut()
                            .push(ChatClick::Review(pr.clone(), sr.clone()))
                    }),
                );
                tree.add_child(
                    row,
                    Button::new("Undo").on_click(move |_| {
                        u.borrow_mut().push(ChatClick::Undo(pu.clone(), su.clone()))
                    }),
                );
            }
            ToolContent::Text(t) if !t.trim().is_empty() => {
                // Its first lines: as they come if already Markdown with
                // a code block, else as code.
                // Line numbers come with a tab or "→" after them, which
                // the code font doesn't draw.
                let t = t.replace(['\t', '\u{2192}'], "  ");
                let lines: Vec<&str> = t.lines().take(12).collect();
                let more = t.lines().count() > 12;
                let mut md = if t.trim_start().starts_with("```") {
                    let mut m = lines.join("\n");
                    if more {
                        m.push_str("\n```");
                    }
                    m
                } else {
                    format!("```\n{}\n```", lines.join("\n"))
                };
                if more {
                    md.push_str("\n\n…");
                }
                tree.add_child(c, DocPopup::embedded(&md, None));
            }
            _ => {}
        }
    }
    c
}

/// A permission request: what for, and a button per option.
fn permission_card(
    tree: &mut WidgetTree,
    doc: WidgetId,
    title: &str,
    options: &[PermissionOption],
    item: usize,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> WidgetId {
    let c = card(tree, doc, Color::hex(0x3574f0));
    tree.add_child(
        c,
        Label::new(format!("Allow {title}?"))
            .color(theme::UI_TEXT)
            .bold(),
    );
    let row = tree.add_child(
        c,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(6.0),
                height: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    for o in options {
        let cl = clicks.clone();
        let (id, name) = (o.id.clone(), o.name.clone());
        let n = name.clone();
        let mut b = Button::new(name).on_click(move |_| {
            cl.borrow_mut()
                .push(ChatClick::Permission(item, id.clone(), n.clone()))
        });
        if o.kind == "allow_once" {
            b = b.default_button();
        }
        tree.add_child(row, b);
    }
    c
}

/// The agent's plan: each step with its status.
fn plan_card(tree: &mut WidgetTree, doc: WidgetId, entries: &[PlanEntry]) -> WidgetId {
    let c = card(tree, doc, theme::SHELL);
    tree.add_child(c, Label::new("Plan").color(theme::UI_TEXT).bold());
    for e in entries {
        icon_row(tree, c, status_icon(&e.status), &e.content, None);
    }
    c
}

/// Put `new` (just added at the end of `parent`) where `old` is, and
/// remove `old`.
fn replace_child(tree: &mut WidgetTree, parent: WidgetId, old: WidgetId, new: WidgetId) {
    let Some(at) = tree.children(parent).iter().position(|&c| c == old) else {
        return;
    };
    tree.detach(new);
    tree.insert_at(parent, at, new);
    tree.remove(old);
    tree.set_needs_layout();
}

/// A compact diff: the file's name, then its changed lines (removed in
/// red, added in green), at most `MAX_DIFF` of them.
struct DiffView {
    title: String,
    lines: Vec<(char, String)>,
    more: usize,
    bounds: Rect,
}

const MAX_DIFF: usize = 14;
const DIFF_LINE: f32 = 17.0;

impl DiffView {
    fn new(path: &Path, old: &str, new: &str) -> Self {
        let mut lines = Vec::new();
        let (o, n): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        let mut added = 0;
        let mut removed = 0;
        for ch in oxide_git::line_changes(old, new) {
            for l in &o[ch.old.start.min(o.len())..ch.old.end.min(o.len())] {
                lines.push(('-', (*l).to_string()));
                removed += 1;
            }
            for l in &n[ch.new.start.min(n.len())..ch.new.end.min(n.len())] {
                lines.push(('+', (*l).to_string()));
                added += 1;
            }
        }
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let more = lines.len().saturating_sub(MAX_DIFF);
        lines.truncate(MAX_DIFF);
        Self {
            title: format!("{name}  +{added} −{removed}"),
            lines,
            more,
            bounds: Rect::default(),
        }
    }

    fn height(&self) -> f32 {
        let extra = if self.more > 0 { 1 } else { 0 };
        (self.lines.len() + 1 + extra) as f32 * DIFF_LINE + 8.0
    }
}

impl Widget for DiffView {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(self.height()),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        cx.scene
            .quad(oxide_render::Quad::fill(b, Color::hex(0x1e1f22)).rounded(6.0));
        cx.scene.push_clip(b);
        let mono = oxide_render::TextStyle {
            family: theme::MONO_FONT.into(),
            size: theme::UI_FONT_SIZE - 0.5,
            line_height: 1.2,
            cell_grid: false,
            weight: 400.0,
        };
        let ui = oxide_ui::kit::widgets::ui_style(12.0);
        let mut y = b.y + 4.0;
        let head = cx
            .text
            .shape_line(&self.title, &[], theme::TEXT_MUTED, &ui, s);
        cx.text.paint_line(
            cx.scene,
            &head,
            (b.x + 8.0, y + (DIFF_LINE - head.height / s) / 2.0),
        );
        y += DIFF_LINE;
        for (k, text) in &self.lines {
            let (bg, fg) = if *k == '+' {
                (Color::rgba(0.33, 0.57, 0.35, 0.22), Color::hex(0x8fc996))
            } else {
                (Color::rgba(0.74, 0.25, 0.24, 0.22), Color::hex(0xe08b88))
            };
            cx.scene.quad(oxide_render::Quad::fill(
                Rect::new(b.x, y, b.w, DIFF_LINE),
                bg,
            ));
            let line = cx
                .text
                .shape_line(&format!("{k} {text}"), &[], fg, &mono, s);
            cx.text.paint_line(
                cx.scene,
                &line,
                (b.x + 8.0, y + (DIFF_LINE - line.height / s) / 2.0),
            );
            y += DIFF_LINE;
        }
        if self.more > 0 {
            let l = cx.text.shape_line(
                &format!("… {} more lines", self.more),
                &[],
                theme::TEXT_MUTED,
                &ui,
                s,
            );
            cx.text.paint_line(
                cx.scene,
                &l,
                (b.x + 8.0, y + (DIFF_LINE - l.height / s) / 2.0),
            );
        }
        cx.scene.pop_clip();
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(self.title.clone());
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_and_titles_come_from_the_first_line() {
        let r = vec![Record {
            id: "s1".into(),
            agent: "agent".into(),
            title: "Fix the build".into(),
            created: 1,
            updated: 2,
        }];
        assert_eq!(records_from_json(&records_to_json(&r)), r);
        assert_eq!(title_of("\n  Fix the build\nplease"), "Fix the build");
        assert_eq!(title_of(&"x".repeat(80)).chars().count(), 61);
        assert_eq!(title_of("  "), "New Session");
        let t = now();
        assert_eq!(
            [t, t - 120, t - 7200, t - 3 * 86_400, t - 28 * 86_400].map(ago),
            ["now", "2m", "2h", "3d", "4w"]
        );
    }

    /// Undo and Review (D-261): a whole file's edit gives back what it
    /// was; a part (Claude Code's Edit) is swapped back where it's found
    /// once; edits undo last first; a file the agent made goes; a file
    /// changed since can't be.
    #[test]
    fn reverts_whole_files_and_parts() {
        let s = |o: Option<&str>, n: &str| (o.map(str::to_string), n.to_string());
        assert_eq!(
            revert(Some("b\n"), &[s(Some("a\n"), "b\n")]),
            Ok(Some("a\n".into()))
        );
        let steps = [s(Some("one"), "two"), s(Some("x = 1"), "x = 2")];
        assert_eq!(
            revert(Some("fn f() { two; x = 2 }"), &steps),
            Ok(Some("fn f() { one; x = 1 }".into()))
        );
        assert_eq!(revert(Some("new"), &[s(None, "new")]), Ok(None));
        assert!(revert(Some("two two"), &[s(Some("one"), "two")]).is_err());
        assert!(revert(Some("edited"), &[s(None, "new")]).is_err());
        assert!(revert(None, &[s(Some("a"), "b")]).is_err());
    }

    /// A custom agent's command: the program and its arguments, quotes
    /// grouping words; none set says where to set it.
    #[test]
    fn custom_commands_split_into_words() {
        let c = custom_command(r#"/bin/sh -c "echo hi" --acp"#).unwrap();
        assert_eq!(c.program, "/bin/sh");
        assert_eq!(c.args, ["-c", "echo hi", "--acp"]);
        assert!(custom_command("  ").unwrap_err().contains("Settings"));
        assert!(
            custom_command("/no/such/agent").is_ok(),
            "a path is taken as given"
        );
    }

    /// Attachments' chips and blocks: a file is a link; a selection is
    /// embedded where the agent takes that, else quoted.
    #[test]
    fn attachments_as_chips_and_blocks() {
        let f = Attachment::File("/p/src/main.rs".into());
        assert_eq!(f.label(), "main.rs");
        assert_eq!(f.block(true)["type"], "resource_link");
        let sel = Attachment::Selection {
            path: "/p/src/main.rs".into(),
            lines: (3, 9),
            text: "fn main() {}".into(),
        };
        assert_eq!(sel.label(), "main.rs:3-9");
        let b = sel.block(true);
        assert_eq!(b["type"], "resource");
        assert_eq!(b["resource"]["text"], "fn main() {}");
        assert!(b["resource"]["uri"].as_str().unwrap().ends_with("#L3-L9"));
        let t = sel.block(false);
        assert_eq!(t["type"], "text");
        assert!(t["text"].as_str().unwrap().contains("lines 3-9"));
    }

    /// A session end to end with a stand-in agent (a shell script): a
    /// prompt typed while the session starts and one while the agent works
    /// wait in the queue and go in turn; a selection goes with the first
    /// as embedded text; the agent's usage, commands and a finished edit
    /// show (its changes bar); the session can be renamed and deleted.
    #[cfg(unix)]
    #[test]
    fn a_session_queues_prompts_and_keeps_its_changes() {
        let dir = std::env::temp_dir().join(format!("oxide-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("prompts.log");
        let script = format!(
            r#"say() {{ printf '%s\n' "$1"; }}
up() {{ say '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":'"$1"'}}}}'; }}
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{"loadSession":false,"promptCapabilities":{{"embeddedContext":true}},"sessionCapabilities":{{"delete":{{}}}}}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/new"'*) say '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s1"}}}}'
      up '{{"sessionUpdate":"available_commands_update","availableCommands":[{{"name":"review","description":"Review the code"}},{{"name":"init","description":"Start"}}]}}' ;;
    *'"session/prompt"'*) printf '%s\n' "$line" >> '{log}'
      up '{{"sessionUpdate":"usage_update","used":50000,"size":200000}}'
      up '{{"sessionUpdate":"tool_call","toolCallId":"c'$id'","title":"Edit","kind":"edit","status":"completed","content":[{{"type":"diff","path":"{root}/a.rs","oldText":"one","newText":"two\nthree"}}]}}'
      sleep 0.3
      say '{{"jsonrpc":"2.0","id":'$id',"result":{{"stopReason":"end_turn"}}}}' ;;
  esac
done"#,
            log = log.display(),
            root = dir.display(),
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            default_enabled: true,
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.clone(), vec![agent], None);
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        agents.new_session(&mut tree, Some(0));
        let type_and_send = |agents: &mut Agents, tree: &mut WidgetTree, text: &str| {
            set_composer(tree, agents.chats[0].composer, text);
            agents.chats[0].clicks.borrow_mut().push(ChatClick::Send);
        };
        agents.attach(
            0,
            Attachment::Selection {
                path: dir.join("a.rs"),
                lines: (1, 1),
                text: "one".into(),
            },
        );
        // Empty: no header or transcript; the composer centred (D-262).
        agents.poll(&mut tree, Some(wake.clone()));
        assert!(tree.is_hidden(agents.chats[0].header));
        assert!(!tree.is_hidden(agents.chats[0].spaces[0]));
        // Typed while the session starts: queued, the chip with it.
        type_and_send(&mut agents, &mut tree, "first");
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.chats[0].queued.len(), 1);
        assert!(agents.chats[0].attachments.is_empty());
        let until = |agents: &mut Agents, tree: &mut WidgetTree, f: &dyn Fn(&Agents) -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !f(agents) && std::time::Instant::now() < end {
                agents.poll(tree, Some(wake.clone()));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents), "timed out");
        };
        until(&mut agents, &mut tree, &|a| a.chats[0].turn.is_some());
        assert!(agents.chats[0].queued.is_empty());
        // Typed while it works: queued behind it.
        type_and_send(&mut agents, &mut tree, "second");
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.chats[0].queued.len(), 1);
        until(&mut agents, &mut tree, &|a| {
            a.chats[0].queued.is_empty() && a.chats[0].turn.is_none()
        });
        let prompts = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = prompts.lines().collect();
        assert_eq!(lines.len(), 2, "{prompts}");
        assert!(lines[0].contains("\"first\"") && lines[0].contains("\"type\":\"resource\""));
        assert!(lines[1].contains("\"second\"") && !lines[1].contains("resource"));
        let c = &agents.chats[0];
        assert!(!tree.is_hidden(c.header) && tree.is_hidden(c.spaces[0]));
        assert!(
            !tree.is_hidden(c.send) && tree.is_hidden(c.stop),
            "↑, not ■, once done"
        );
        assert_eq!(c.usage, Some((50_000, 200_000)));
        assert_eq!(c.commands.len(), 2);
        // One file: the same edit reported by both turns is kept once.
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes_text, "1 file changed  +2 −1");
        assert!(!tree.is_hidden(c.review), "Review Code in the header");
        // Slash hints for what's typed.
        set_composer(&mut tree, agents.chats[0].composer, "/re");
        agents.poll(&mut tree, Some(wake.clone()));
        assert_eq!(agents.chats[0].shown_extra.2.len(), 1);
        agents.chats[0]
            .clicks
            .borrow_mut()
            .push(ChatClick::Complete("review".into()));
        agents.poll(&mut tree, Some(wake.clone()));
        let typed = tree
            .get_mut_quiet::<EditorView>(agents.chats[0].composer)
            .map(|e| e.buffer.text());
        assert_eq!(typed.as_deref(), Some("/review "));
        // Undo All: an undo of the file's edits.
        agents.chats[0].clicks.borrow_mut().push(ChatClick::UndoAll);
        let out = agents.poll(&mut tree, Some(wake.clone()));
        assert!(matches!(&out[..], [Effect::Undo { steps, .. }] if steps.len() == 1));
        assert!(agents.chats[0].changes.is_empty());
        // Rename and delete: the record follows; the open tab closes.
        agents.rename("s1", "Renamed");
        assert_eq!(agents.records[0].title, "Renamed");
        assert_eq!(agents.chats[0].record.title, "Renamed");
        let out = agents.delete("s1");
        assert!(agents.records.is_empty());
        assert!(matches!(&out[..], [Effect::CloseTab(_)]));
        if let Some(rt) = agents.runtimes[0].take() {
            rt.client.shutdown();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Agents turned off leave the panel and New Session; the custom
    /// agent takes its command from Settings.
    #[test]
    fn agents_turn_on_and_off() {
        let agent = |id: &'static str, on| AgentContribution {
            id,
            name: id.into(),
            icon: None,
            command: custom_command(""),
            default_enabled: on,
        };
        let mut a = Agents::new(
            "/p".into(),
            vec![agent("one", true), agent(CUSTOM, false)],
            None,
        );
        assert!(a.has_agents());
        a.set_enabled(|id| id == CUSTOM);
        assert_eq!(a.enabled, [false, true]);
        assert_eq!(a.first_ready(), None, "no command yet");
        a.set_command(CUSTOM, "Mine", custom_command("/bin/sh -c x"));
        assert_eq!(a.first_ready(), Some(1));
        assert_eq!(a.agents[1].name, "Mine");
        a.set_enabled(|_| false);
        assert!(!a.has_agents());
    }
}
