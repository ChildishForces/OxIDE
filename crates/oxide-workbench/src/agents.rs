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
    Button, DocPopup, Label, Panel, PopUpButton, ScrollView, scroll_view,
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
}

/// New Agent Session: a chat with the first agent that can start.
pub const NEW_SESSION: Action = Action::new("agents.newSession");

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
        "New session".into()
    } else {
        t
    }
}

/// What the workbench does for the agents.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Show a chat's tab (`title`) in the editor area, or select it.
    ShowTab { container: WidgetId, title: String },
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
    /// Show what a file was before the agent changed it against now.
    Review { path: PathBuf, before: String },
    /// Put a file back as it was (`None`: the agent made it; remove it).
    Undo {
        path: PathBuf,
        before: Option<String>,
    },
    /// A line for the status bar.
    Notice(String),
}

/// A click in a chat.
#[derive(Clone, Debug, PartialEq)]
enum ChatClick {
    Send,
    Stop,
    /// A permission request answered: its item, the option and its name.
    Permission(usize, String, String),
    /// A diff's file and what it was (`None`: the agent made it).
    Review(PathBuf, Option<String>),
    Undo(PathBuf, Option<String>),
    Mode(usize),
    Model(usize),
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

/// What a file was before an agent wrote it (the first time in a
/// session), for Review and Undo.
#[derive(Clone, Debug)]
struct Edit {
    path: PathBuf,
    before: Option<String>,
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
    /// Prompts typed before the session was ready.
    queued: Vec<String>,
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
    edits: Vec<Edit>,
    clicks: Rc<RefCell<Vec<ChatClick>>>,
    /// Mode and model shown (to set the pickers only when they change).
    shown: (Vec<String>, usize, Vec<String>, usize),
    /// The tab's title as last given.
    tab_title: String,
}

/// A running agent.
struct Runtime {
    client: AcpClient,
    ready: bool,
    load_session: bool,
    /// Why it stopped, once it has.
    ended: Option<String>,
}

/// Clicks in the Agents window.
#[derive(Clone, Debug, PartialEq)]
enum PanelClick {
    New(usize),
    Open(usize),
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
}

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
        Self {
            root,
            agents,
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
        next
    }

    /// New Session with the first agent that can start, on the next poll.
    pub fn request_new_session(&mut self) {
        if let Some(a) = self.agents.iter().position(|a| a.command.is_ok()) {
            self.panel_clicks.borrow_mut().push(PanelClick::New(a));
        }
    }

    pub fn has_agents(&self) -> bool {
        !self.agents.is_empty()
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

    /// The Agents tool window (right).
    pub fn tool_window(&self) -> ToolWindow {
        let (panel, clicks) = (self.panel.clone(), self.panel_clicks.clone());
        ToolWindow {
            controls: crate::Controls {
                custom: vec![crate::ToolControl {
                    icon: oxide_ui::icons::general_add().clone(),
                    title: "New Session".into(),
                    action: NEW_SESSION,
                }],
                ..crate::Controls::default()
            },
            id: "agents".into(),
            title: "Agents".into(),
            anchor: Anchor::Right,
            icon: Some(oxide_ui::icons::tool_window_agents().clone()),
            stripe_label: "AI".into(),
            keys: None,
            open: false,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let column = tree.add(Panel::new(fill(FlexDirection::Column)));
                hairline(tree, column);
                let pad = LengthPercentage::length(10.0);
                let agents = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: pad,
                            right: pad,
                            top: pad,
                            bottom: pad,
                        },
                        gap: oxide_ui::kit::taffy::Size {
                            width: pad,
                            height: LengthPercentage::length(8.0),
                        },
                        ..Default::default()
                    }),
                );
                hairline(tree, column);
                let c = clicks.clone();
                let mut list = TreeView::new(FileTree {
                    root: Default::default(),
                    nodes: vec![root_node(Vec::new())],
                })
                .on_open_node(move |_, n| {
                    if n > 1 {
                        c.borrow_mut().push(PanelClick::Open(n as usize - 2));
                    }
                });
                list.set_hide_root(true);
                list.set_inset_top(3.0);
                let list = tree.add_child(column, list);
                *panel.borrow_mut() = Some((agents, list));
                column
            }),
        }
    }

    /// Start a session with `agent` (the first that can start, if `None`).
    pub fn new_session(&mut self, tree: &mut WidgetTree, agent: Option<usize>) -> Vec<Effect> {
        let Some(agent) = agent.or_else(|| self.agents.iter().position(|a| a.command.is_ok()))
        else {
            return vec![Effect::Notice(match self.agents.first() {
                Some(a) => format!(
                    "{} can't start: {}",
                    a.name,
                    a.command.as_ref().err().map_or("", |e| e.as_str())
                ),
                None => "No coding agent installed".into(),
            })];
        };
        let record = Record {
            id: String::new(),
            agent: self.agents[agent].id.to_string(),
            title: "New session".into(),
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
        Effect::ShowTab {
            container: c.container,
            title,
        }
    }

    fn tab_title(&self, chat: usize) -> String {
        let c = &self.chats[chat];
        format!("{}: {}", self.agents[c.agent].name, c.record.title)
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
        let w = chat_widgets(tree, &clicks);
        let mut chat = Chat {
            record,
            agent,
            session: None,
            opening: None,
            turn: None,
            queued: Vec::new(),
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
            edits: Vec::new(),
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
                PanelClick::New(a) => out.extend(self.new_session(tree, Some(a))),
                PanelClick::Open(r) => out.extend(self.open_record(tree, r)),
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
            AcpEvent::Initialized { load_session, .. } => {
                if let Some(rt) = self.runtimes[a].as_mut() {
                    rt.ready = true;
                    rt.load_session = load_session;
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
                // Prompts typed while it opened.
                let queued = std::mem::take(&mut self.chats[i].queued);
                for q in queued {
                    self.send(tree, i, q);
                }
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
                if c.loading && c.record.title == "New session" {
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
            SessionUpdate::Title(None)
            | SessionUpdate::Usage { .. }
            | SessionUpdate::Commands(_)
            | SessionUpdate::Other(_) => {}
        }
    }

    /// Send `text` in chat `i` (queued until its session is ready).
    fn send(&mut self, tree: &mut WidgetTree, i: usize, text: String) {
        let c = &mut self.chats[i];
        if c.record.title == "New session" {
            c.record.title = title_of(&text);
        }
        c.record.updated = now();
        user_message(tree, c.doc, &text);
        c.items.push(Item::User);
        let Some(session) = c.session.clone() else {
            c.queued.push(text);
            return;
        };
        let a = c.agent;
        let turn = self.client(a).map(|cl| cl.prompt(&session, &text));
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
            actions.push(if self.chats[i].turn.is_some() {
                // Air queues while it works; one turn at a time here.
                ChatClick::Send
            } else {
                ChatClick::Send
            });
        }
        for click in actions {
            let a = self.chats[i].agent;
            let session = self.chats[i].session.clone();
            match click {
                ChatClick::Send => {
                    if self.chats[i].turn.is_some() {
                        continue;
                    }
                    let composer = self.chats[i].composer;
                    let text = tree
                        .get_mut_quiet::<EditorView>(composer)
                        .map(|e| e.buffer.text())
                        .unwrap_or_default();
                    if text.trim().is_empty() {
                        continue;
                    }
                    if let Some(e) = tree.get_mut::<EditorView>(composer) {
                        let n = e.buffer.len_chars();
                        e.apply_edits_keeping_caret(vec![(0..n, String::new())]);
                        e.buffer.mark_saved();
                    }
                    self.send(tree, i, text.trim_end().to_string());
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
                // file itself), else what OxIDE kept when it wrote it.
                ChatClick::Review(path, before) => {
                    let kept = self.chats[i].edits.iter().find(|e| e.path == path);
                    let before = before.or_else(|| kept.and_then(|e| e.before.clone()));
                    out.push(Effect::Review {
                        path,
                        before: before.unwrap_or_default(),
                    });
                }
                ChatClick::Undo(path, before) => {
                    let kept = self.chats[i].edits.iter().position(|e| e.path == path);
                    let before = match kept {
                        Some(k) => self.chats[i].edits.remove(k).before,
                        None => before,
                    };
                    out.push(Effect::Undo { path, before });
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
        let title = if working { "Stop" } else { "Send" };
        if let Some(b) = tree.get_mut_quiet::<Button>(c.send)
            && b.title() != title
        {
            b.set_title(title);
            let clicks = c.clicks.clone();
            b.set_on_click(move |_| {
                clicks.borrow_mut().push(if working {
                    ChatClick::Stop
                } else {
                    ChatClick::Send
                })
            });
            let f = tree.frame(c.send);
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
                // Kept for Review and Undo: what it was the first time.
                if let (Ok(before), Some(i)) = (result, chat)
                    && let Some(chat) = self.chats.get_mut(*i)
                    && !chat.edits.iter().any(|e| e.path == *path)
                {
                    chat.edits.push(Edit {
                        path: path.clone(),
                        before,
                    });
                }
            }
            _ => {}
        }
    }

    /// The panel: each agent (whether it can start) with New Session, then
    /// the project's sessions, newest first.
    fn sync_panel(&mut self, tree: &mut WidgetTree) {
        let Some((agents, list)) = *self.panel.borrow() else {
            return;
        };
        if !self.panel_dirty {
            return;
        }
        self.panel_dirty = false;
        for c in tree.children(agents).to_vec() {
            tree.remove(c);
        }
        for (i, a) in self.agents.iter().enumerate() {
            let row = tree.add_child(
                agents,
                Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::CENTER,
                    gap: oxide_ui::kit::taffy::Size {
                        width: LengthPercentage::length(8.0),
                        height: LengthPercentage::length(0.0),
                    },
                    ..Default::default()
                }),
            );
            if let Some(icon) = &a.icon {
                tree.add_child(row, IconView(icon.clone()));
            }
            tree.add_child(row, Label::new(a.name.clone()).color(theme::UI_TEXT));
            let state = match (&a.command, &self.runtimes[i]) {
                (Err(e), _) => e.clone(),
                (Ok(_), Some(r)) if r.ready => "Running".into(),
                (Ok(_), Some(_)) => "Starting…".into(),
                (Ok(_), None) => "Ready".into(),
            };
            tree.add_child(row, Label::new(state).color(theme::TEXT_MUTED).size(12.0));
            if a.command.is_ok() {
                let c = self.panel_clicks.clone();
                tree.add_child(
                    agents,
                    Button::new("New Session")
                        .on_click(move |_| c.borrow_mut().push(PanelClick::New(i))),
                );
            }
        }
        // Sessions: a heading row, then one a session.
        let records = self.sorted_records();
        let mut nodes = vec![root_node(std::iter::once(1).collect())];
        nodes.push(Node {
            name: if records.is_empty() {
                "No sessions yet".into()
            } else {
                "Sessions".into()
            },
            parent: 0,
            children: (2..2 + records.len() as u32).collect(),
            is_dir: true,
            depth: 1,
        });
        let mut details = vec![None, None];
        for r in &records {
            nodes.push(Node {
                name: r.title.clone().into(),
                parent: 1,
                children: Vec::new(),
                is_dir: false,
                depth: 2,
            });
            details.push(Some(vec![ago(r.updated)]));
        }
        let mut icons = vec![None, None];
        icons.extend(records.iter().map(|r| {
            self.agents
                .iter()
                .find(|a| a.id == r.agent)
                .and_then(|a| a.icon.clone())
        }));
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.set_tree(FileTree {
                root: Default::default(),
                nodes,
            });
            v.set_node_icons(icons);
            v.set_node_details(details);
            let mut iconless = vec![false; 2 + records.len()];
            iconless[1] = true;
            v.set_iconless(iconless);
            v.expand_all();
        }
        tree.set_needs_layout();
    }
}

/// When, as "5 min ago", "3 h ago", "2 d ago".
fn ago(t: u64) -> String {
    let d = now().saturating_sub(t);
    match d {
        0..60 => "now".into(),
        60..3600 => format!("{} min ago", d / 60),
        3600..86_400 => format!("{} h ago", d / 3600),
        _ => format!("{} d ago", d / 86_400),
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

fn hairline(tree: &mut WidgetTree, parent: WidgetId) {
    tree.add_child(
        parent,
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
    mode: WidgetId,
    model: WidgetId,
    status: WidgetId,
}

/// A chat tab: the transcript (following its end) over the composer.
fn chat_widgets(tree: &mut WidgetTree, clicks: &Rc<RefCell<Vec<ChatClick>>>) -> ChatWidgets {
    let container = tree.add(Panel::new(fill(FlexDirection::Column)).background(theme::BG));
    let pad = |v: f32| LengthPercentage::length(v);
    let scroll = tree.add_child(container, ScrollView::new().follows_end());
    let doc_style = Style {
        flex_direction: FlexDirection::Column,
        padding: oxide_ui::kit::taffy::Rect {
            left: pad(24.0),
            right: pad(24.0),
            top: pad(16.0),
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
    // The composer: a field, then the mode and model, the status, Send.
    let composer_box = tree.add_child(
        container,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(16.0),
                right: LengthPercentageAuto::length(16.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(16.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(8.0),
                bottom: pad(8.0),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(6.0),
            },
            ..Default::default()
        })
        .background(theme::PANEL)
        .border(1.0, theme::BORDER)
        .rounded(8.0),
    );
    let field = tree.add_child(
        composer_box,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(68.0),
            },
            ..Default::default()
        }),
    );
    let mut editor = EditorView::new("", None, Box::new(|_| Vec::new()))
        .plain("Ask the agent… (Enter sends, ⇧Enter for a new line)")
        .no_scroll_past_end()
        .submit_on_enter();
    editor.set_soft_wrap(true);
    let composer = tree.add_child(field, editor);
    let row = tree.add_child(
        composer_box,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(6.0),
                height: pad(0.0),
            },
            ..Default::default()
        }),
    );
    let (mc, oc) = (clicks.clone(), clicks.clone());
    let mode = tree.add_child(
        row,
        PopUpButton::new(Vec::new(), 0)
            .on_change(move |_, i| mc.borrow_mut().push(ChatClick::Mode(i))),
    );
    tree.set_hidden(mode, true);
    let model = tree.add_child(
        row,
        PopUpButton::new(Vec::new(), 0)
            .on_change(move |_, i| oc.borrow_mut().push(ChatClick::Model(i))),
    );
    tree.set_hidden(model, true);
    tree.add_child(row, Panel::new(fill(FlexDirection::Row)));
    let status = tree.add_child(row, Label::new("").color(theme::TEXT_MUTED).size(12.0));
    let c = clicks.clone();
    let send = tree.add_child(
        row,
        Button::new("Send")
            .default_button()
            .on_click(move |_| c.borrow_mut().push(ChatClick::Send)),
    );
    ChatWidgets {
        container,
        doc,
        composer,
        send,
        mode,
        model,
        status,
    }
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
                let (or, ou) = (old.clone(), old.clone());
                tree.add_child(
                    row,
                    Button::new("Review").on_click(move |_| {
                        r.borrow_mut()
                            .push(ChatClick::Review(pr.clone(), or.clone()))
                    }),
                );
                tree.add_child(
                    row,
                    Button::new("Undo").on_click(move |_| {
                        u.borrow_mut().push(ChatClick::Undo(pu.clone(), ou.clone()))
                    }),
                );
            }
            ToolContent::Text(t) if !t.trim().is_empty() => {
                // Its first lines: as they come if already Markdown with
                // a code block, else as code.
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
        assert_eq!(title_of("  "), "New session");
    }
}
